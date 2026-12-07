// Fixture backend: serves the `status --json` shape from status.json, rewritten per
// `?state=`, plus a fake job stream that follows the real run's shape (213 verification
// transactions in 618 s on devnet, docs/DEVNET_RUN_COMMITTEE_FREE.md). Nothing here talks
// to a chain. Fast-forward with `?speed=50`, start mid-job with `?at=<seconds>`.
import base from "./status.json";
import { VERIFY_TX_PER_TICKET, VERIFY_SECS_PER_TICKET } from "../facts.js";

// The instant the absolute timestamps in status.json were written against. In fixture
// mode every timestamp is shifted by (now - FIXTURE_NOW) so countdowns stay live.
const FIXTURE_NOW = 1796662800;
const HOUR = 3600;

const OPEN_SECS = 4;
const PROVE_SECS = 5;
const SEAL_SECS = 3;

const RESOLVE_SIG =
  "tcSSSS7XhS4D5EVB8Nf471dAb7Qg25xEgRAhHPfQX88wYWXXL6A7pNpHXvmBa2EaQAmb2qaLix6mwHaQBPrFbbrZ";
const CLAIM_SIG =
  "NhFgtsqwDtGuSptFDaYPo22sJXHDmfPVtoPQ6F7FXDNEXgzgv1XiPti6vj8RsnqDXyCUshN6toSWSp6oBB92AezW";

export const STATES = [
  "open",
  "sealing",
  "closed",
  "resolved-winner",
  "resolved-loser",
  "claimable",
  "claimed",
  "public",
  "public-resolved",
];

const clone = (x) => JSON.parse(JSON.stringify(x));

function variant(state) {
  const s = clone(base);
  const mine = s.my_tickets[0];
  const resolved = () => {
    s.phase = "resolved";
    s.close_ts = FIXTURE_NOW - 26 * HOUR;
    s.outcome = "yes";
    s.resolve_sig = RESOLVE_SIG;
    s.reveal_end_ts = FIXTURE_NOW + 20 * HOUR;
    s.winners = 1;
  };
  switch (state) {
    case "closed":
      s.phase = "closed";
      s.close_ts = FIXTURE_NOW - 2 * HOUR;
      break;
    case "resolved-winner":
      resolved();
      break;
    case "resolved-loser":
      resolved();
      mine.side = "no";
      break;
    case "claimable":
      resolved();
      s.reveal_end_ts = FIXTURE_NOW - 1 * HOUR;
      s.winners = 2;
      mine.state = "revealed";
      break;
    case "claimed":
      resolved();
      s.reveal_end_ts = FIXTURE_NOW - 1 * HOUR;
      s.winners = 2;
      s.share = Math.floor(s.pot / s.winners);
      mine.state = "claimed";
      mine.claim_sig = CLAIM_SIG;
      break;
    case "public-resolved":
      resolved();
      s.winners = 2;
      break;
    default:
      break;
  }
  if (state.startsWith("public")) delete s.my_tickets;
  return s;
}

function shiftTimes(s, shift) {
  for (const k of ["close_ts", "resolve_deadline_ts", "reveal_end_ts"]) {
    if (s[k]) s[k] += shift;
  }
  return s;
}

// ---- deterministic landing schedule for the verification transactions ----

function rand(i) {
  const x = Math.sin(i * 12.9898 + 78.233) * 43758.5453;
  return x - Math.floor(x);
}

function landingSchedule(total, secs) {
  const w = Array.from({ length: total }, (_, i) => 0.35 + rand(i + 1) * 1.3);
  const sum = w.reduce((a, b) => a + b, 0);
  let t = 0;
  return w.map((x) => (t += (x / sum) * secs));
}

// ---- in-memory store, mirrored to sessionStorage so a reload resumes the job ----

const KEY = "vsm-fixture-v1";
let cfg = { state: "open", speed: 1, at: 0 };
let store = null;

function load() {
  try {
    const raw = sessionStorage.getItem(KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (parsed.state === cfg.state) return parsed;
    }
  } catch {}
  return null;
}

function save() {
  try {
    sessionStorage.setItem(KEY, JSON.stringify(store));
  } catch {}
}

const HEX = "0123456789abcdef";
const B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
function randomString(alphabet, n) {
  const bytes = new Uint8Array(n);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join("");
}

export function configure({ state, speed, at, fresh }) {
  cfg = {
    state: STATES.includes(state) ? state : "open",
    speed: speed > 0 ? speed : 1,
    at: at > 0 ? at : 0,
  };
  store = fresh ? null : load();
  if (!store) {
    store = { state: cfg.state, market: variant(cfg.state), jobs: {} };
    if (cfg.state === "sealing") startJob({ side: "no", tickets: 1 }, cfg.at);
    save();
  }
  return cfg;
}

export const fixtureState = () => cfg.state;

function startJob({ side, tickets }, at = 0) {
  const id = randomString(HEX, 16);
  const job = {
    id,
    side,
    tickets,
    commitment: randomString(HEX, 64),
    payout: randomString(B58, 44),
    started: Date.now() - (at * 1000) / cfg.speed,
    applied: false,
  };
  store.jobs[id] = job;
  store.market.my_tickets = store.market.my_tickets || [];
  store.market.my_tickets.push({
    commitment: job.commitment,
    side,
    state: "pending",
    payout: job.payout,
    claim_sig: null,
  });
  store.lastJob = id;
  save();
  return job;
}

function jobStatus(job) {
  const total = VERIFY_TX_PER_TICKET * job.tickets;
  const verifySecs = VERIFY_SECS_PER_TICKET * job.tickets;
  const t = ((Date.now() - job.started) / 1000) * cfg.speed;
  const t1 = OPEN_SECS;
  const t2 = t1 + PROVE_SECS;
  const t3 = t2 + verifySecs;
  const t4 = t3 + SEAL_SECS;
  if (t < t1) return { stage: "opening", landed: 0, total };
  if (t < t2) return { stage: "proving", landed: 0, total };
  if (t < t3) {
    const sched = (job.sched ||= landingSchedule(total, verifySecs));
    const dt = t - t2;
    let landed = 0;
    while (landed < total && sched[landed] <= dt) landed++;
    return { stage: "verifying", landed, total };
  }
  if (t < t4) return { stage: "sealing", landed: total, total };
  if (!job.applied) {
    job.applied = true;
    const m = store.market;
    m.sealed_count += job.tickets;
    m.pot += m.ticket_amount * job.tickets;
    const tk = m.my_tickets.find((x) => x.commitment === job.commitment);
    if (tk) tk.state = "sealed";
    save();
  }
  return { stage: "done", landed: total, total };
}

const nowSec = () => Math.floor(Date.now() / 1000);
const delay = (v) => new Promise((r) => setTimeout(() => r(clone(v)), 120));

// ---- the endpoint surface, same names as api.js ----

export function getMarket() {
  // advance any running job so the market reflects landed tickets
  for (const j of Object.values(store.jobs)) jobStatus(j);
  const m = shiftTimes(clone(store.market), nowSec() - FIXTURE_NOW);
  if (m.phase === "open" && nowSec() >= m.close_ts) m.phase = "closed";
  return delay(m);
}

export function placeBet(_pk, { side, tickets }) {
  if (store.market.phase !== "open") return Promise.reject(new Error("Betting is closed."));
  const job = startJob({ side, tickets });
  return delay({ job: job.id });
}

export function getJob(id) {
  const job = store.jobs[id];
  if (!job) return Promise.reject(new Error("Unknown job."));
  return delay(jobStatus(job));
}

export function lastJob() {
  return store.lastJob || null;
}

export function jobForCommitment(c) {
  return Object.values(store.jobs).find((j) => j.commitment === c)?.id || null;
}

export function reveal(c) {
  const m = store.market;
  const tk = m.my_tickets?.find((x) => x.commitment === c);
  if (!tk || tk.state !== "sealed") return Promise.reject(new Error("This ticket is not sealed."));
  if (m.outcome !== tk.side) return Promise.reject(new Error("Only winning tickets reveal."));
  tk.state = "revealed";
  m.winners += 1;
  save();
  return delay(tk);
}

export function claim(c) {
  const m = store.market;
  const tk = m.my_tickets?.find((x) => x.commitment === c);
  if (!tk || tk.state !== "revealed") return Promise.reject(new Error("Reveal this ticket first."));
  if (m.reveal_end_ts > FIXTURE_NOW)
    return Promise.reject(new Error("Claims open when the reveal window ends."));
  if (!m.share) m.share = Math.floor(m.pot / m.winners);
  tk.state = "claimed";
  tk.claim_sig = CLAIM_SIG;
  save();
  return delay(tk);
}
