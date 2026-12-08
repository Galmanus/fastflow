#!/usr/bin/env node
// Auto-collect: pays winners who never come back.
//
// The browser timelock-encrypts a payout bundle (side, salt, key_hash, vk, destination and a
// Falcon payout signature) to a drand quicknet round at or after the moment its market is
// decided, and the node stores it in ~/.vineland/devnet/sealed/autocollect/<commitment>.json.
// This loop opens each bundle once its market is resolved and its round is out (whichever
// round the browser chose: the ciphertext says), reveals the winners one after another
// while the reveal window is open, and claims as soon as it has closed, through the node's
// relay endpoints. The window can be as short as a minute, so nothing here waits on a timer
// between two reveals.
//
// The decrypted bundle lives only in memory: no side, salt or signature is written to disk or
// logged. Only <commitment>.status.json is written. One JSON line per state change.
//
//   node bot/autocollect.mjs [--node http://127.0.0.1:8799] [--dir <bundles>] [--once]
import { readFileSync, writeFileSync, readdirSync, renameSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { timelockDecrypt, mainnetClient } from "tlock-js";

const argv = process.argv.slice(2);
const arg = (f, d) => (argv.includes(f) ? argv[argv.indexOf(f) + 1] : d);
const NODE = arg("--node", "http://127.0.0.1:8799");
const ONCE = argv.includes("--once");
const DIR = arg("--dir", join(homedir(), ".vineland/devnet/sealed/autocollect"));
const POLL_MS = 2000;
const TRIES = 3;

// tlock-js 0.9.0: quicknet, chain 52db9ba7..., verified beacons. It asks drand for the
// round's beacon on every decrypt; the bets of one round share it, so keep the last few.
const drand = mainnetClient();
const beacons = new Map();
const fetchRound = drand.get.bind(drand);
drand.get = (round) => {
  if (!beacons.has(round)) {
    if (beacons.size >= 64) beacons.delete(beacons.keys().next().value);
    const got = fetchRound(round);
    got.catch(() => beacons.delete(round));
    beacons.set(round, got);
  }
  return beacons.get(round);
};

const log = (o) => console.log(JSON.stringify({ ts: Math.floor(Date.now() / 1000), ...o }));
const now = () => Math.floor(Date.now() / 1000);

function readJson(p) {
  try {
    return JSON.parse(readFileSync(p, "utf8"));
  } catch {
    return null;
  }
}

// Per-commitment memory: opened bundles of winners waiting for the window to close, retry
// counts, and the tickets that are finished (paid, lost or failed) and need no second look.
const held = new Map();
const tries = new Map();
const finished = new Set();

function setStatus(c, st) {
  const p = join(DIR, `${c}.status.json`);
  writeFileSync(`${p}.tmp`, JSON.stringify(st));
  renameSync(`${p}.tmp`, p);
  if (st.state !== "revealed") {
    held.delete(c);
    finished.add(c);
  }
  log({ commitment: c, state: st.state, ...(st.error ? { error: st.error } : {}), ...(st.reveal_tx ? { reveal_tx: st.reveal_tx } : {}), ...(st.claim_tx ? { claim_tx: st.claim_tx } : {}), ...(st.refund_tx ? { refund_tx: st.refund_tx } : {}) });
}

async function api(method, path, body) {
  const r = await fetch(NODE + path, {
    method,
    headers: body ? { "content-type": "application/json" } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || `HTTP ${r.status}`);
  return j;
}

// A failed step is tried again on the next pass; after TRIES the ticket is given up, and its
// owner collects by hand (the secrets never left the browser).
function failed(c, what, e) {
  const n = (tries.get(`${c}:${what}`) || 0) + 1;
  tries.set(`${c}:${what}`, n);
  if (n >= TRIES) setStatus(c, { state: "failed", error: `${what}: ${e.message || e}`.slice(0, 300) });
}

// tlock-js prints each fetched beacon to stdout; keep stdout to our JSON lines.
async function decrypt(ciphertext) {
  const keep = console.log;
  console.log = () => {};
  try {
    return await timelockDecrypt(ciphertext, drand);
  } finally {
    console.log = keep;
  }
}

// The opened bundle of a ticket: { b }, or { wait } while its round is not out (or drand did
// not answer), or { fail } when it can never be used.
async function opened(c, entry) {
  if (held.has(c)) return { b: held.get(c) };
  let pt;
  try {
    pt = await decrypt(entry.ciphertext);
  } catch (e) {
    const msg = String(e.message || e);
    if (/too early/i.test(msg)) return { wait: true };
    const n = (tries.get(`${c}:open`) || 0) + 1;
    tries.set(`${c}:open`, n);
    return n >= TRIES ? { fail: `decrypt: ${msg}`.slice(0, 300) } : { wait: true };
  }
  let b;
  try {
    b = JSON.parse(pt.toString("utf8"));
  } catch {
    return { fail: "bundle is not JSON" };
  }
  if (b.v !== 1 || b.commitment !== c || b.market !== entry.market) return { fail: "bundle does not match its ticket" };
  const side = b.side === 1 || b.side === "yes" ? "yes" : b.side === 0 || b.side === "no" ? "no" : null;
  if (!side) return { fail: "bundle has no side" };
  b = { ...b, side };
  held.set(c, b);
  return { b };
}

// A sealed ticket on a market that was never resolved and is past its deadline (void): the
// stake goes back to the wallet it came from. The payout signature in the bundle covers it:
// the program checks the same message for a refund as for a claim.
async function refund({ c, entry }) {
  const o = await opened(c, entry);
  if (o.fail) return setStatus(c, { state: "failed", error: o.fail });
  if (o.wait) return;
  const b = o.b;
  try {
    const r = await api("POST", `/api/tickets/${c}/refund`, { market: b.market, side: b.side, salt: b.salt, key_hash: b.key_hash, destination: b.destination, vk: b.vk, sig: b.sig });
    setStatus(c, { state: "refunded", refund_tx: r.tx || r.signature });
  } catch (e) {
    if (/already refunded/i.test(e.message)) return setStatus(c, { state: "refunded" });
    failed(c, "refund", e);
  }
}

// A sealed ticket on a resolved market: open its bundle; a loser stops here (its bundle is
// dropped), a winner is revealed at once.
async function reveal({ c, entry, m }) {
  if (m.stage === "void") return refund({ c, entry });
  if (m.phase === "swept") return setStatus(c, { state: "failed", error: "the market was swept before this ticket was collected" });
  if (m.phase !== "resolved" || !m.outcome) return; // open or locked, not resolved yet: wait
  const late = () => setStatus(c, { state: "failed", error: "reveal window closed before the bundle opened" });
  const o = await opened(c, entry);
  if (o.fail) return setStatus(c, { state: "failed", error: o.fail });
  if (o.wait) return now() >= m.reveal_end_ts ? late() : undefined;
  const b = o.b;
  if (b.side !== m.outcome) return setStatus(c, { state: "lost" });
  if (now() >= m.reveal_end_ts) return late();
  try {
    const r = await api("POST", `/api/tickets/${c}/reveal`, { market: b.market, side: b.side, salt: b.salt, key_hash: b.key_hash });
    setStatus(c, { state: "revealed", reveal_tx: r.tx || r.signature });
  } catch (e) {
    // An earlier try landed but its answer was lost.
    if (/already revealed/i.test(e.message)) return setStatus(c, { state: "revealed" });
    failed(c, "reveal", e);
  }
}

// A revealed winner: claim as soon as the reveal window has closed.
async function claim({ c, entry, st, m }) {
  if (m.phase !== "resolved" || now() <= m.reveal_end_ts) return;
  const o = await opened(c, entry); // opened again from its ciphertext after a restart
  if (o.fail) return setStatus(c, { state: "failed", error: o.fail });
  if (o.wait) return;
  const b = o.b;
  try {
    const r = await api("POST", `/api/tickets/${c}/claim`, { market: b.market, destination: b.destination, vk: b.vk, sig: b.sig });
    setStatus(c, { state: "paid", reveal_tx: st.reveal_tx, claim_tx: r.tx || r.signature });
  } catch (e) {
    // The chain's clock says when the window ends, and ours can be a moment ahead of it
    // (0x1780 is the program's RevealWindowOpen): not a failure, ask again on the next pass.
    if (/reveal window is still open|0x1780/i.test(e.message)) return;
    if (/already claimed/i.test(e.message)) return setStatus(c, { state: "paid", reveal_tx: st.reveal_tx });
    failed(c, "claim", e);
  }
}

// Every ticket still to be collected: sealed and waiting for its market, or revealed.
function pendingTickets() {
  let names = [];
  try {
    names = readdirSync(DIR).filter((n) => /^[0-9a-f]{64}\.json$/.test(n));
  } catch {
    return [];
  }
  const out = [];
  for (const n of names) {
    const c = n.slice(0, 64);
    if (finished.has(c)) continue;
    const st = readJson(join(DIR, `${c}.status.json`)) || { state: "waiting" };
    if (!["waiting", "revealed"].includes(st.state)) {
      finished.add(c);
      continue;
    }
    const entry = readJson(join(DIR, n));
    if (!entry || !entry.ciphertext || !entry.market) continue;
    out.push({ c, entry, st });
  }
  return out;
}

// The markets those tickets are on, in one request. A market the list no longer carries
// (finished long ago) is asked for by itself.
async function marketsOf(pending) {
  const views = new Map();
  const list = await api("GET", "/api/markets").catch(() => null);
  if (Array.isArray(list)) for (const m of list) views.set(m.market, m);
  for (const { entry } of pending) {
    if (!views.has(entry.market)) views.set(entry.market, await api("GET", `/api/market/${entry.market}`).catch(() => null));
  }
  return views;
}

async function tick() {
  const pending = pendingTickets();
  if (!pending.length) return;
  const views = await marketsOf(pending);
  const known = pending.map((p) => ({ ...p, m: views.get(p.entry.market) })).filter((p) => p.m);
  const guard = (f) => (p) => f(p).catch((e) => log({ commitment: p.c, note: `tick error: ${e.message}` }));
  // Reveals first, the nearest deadline first, one after another with no pause: the window is short.
  const sealed = known.filter((p) => p.st.state === "waiting");
  sealed.sort((a, b) => (a.m.reveal_end_ts ?? Infinity) - (b.m.reveal_end_ts ?? Infinity));
  for (const p of sealed) await guard(reveal)(p);
  for (const p of known.filter((p) => p.st.state === "revealed")) await guard(claim)(p);
}

// A revealed ticket whose bundle was held by a previous run is opened again from its
// ciphertext (its round is long out by then), so a restart never strands a winner.
log({ event: "start", node: NODE, dir: DIR, once: ONCE });
if (ONCE) {
  await tick();
} else {
  for (;;) {
    await tick().catch((e) => log({ note: `tick error: ${e.message}` }));
    await new Promise((r) => setTimeout(r, POLL_MS));
  }
}
