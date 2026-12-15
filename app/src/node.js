// The Vineland node relays calls and pays their fees. It only ever sees a call's
// commitment: the side, the salt and the Falcon key stay in this browser, and the payout
// instructions it holds are locked in time until the round ends.
//
// Where the node lives: ?node=<url>, else VITE_NODE_URL, else /node.json on the site (so a
// new tunnel URL needs no rebuild). When it does not answer, when it runs no rounds yet,
// or with ?practice=1, the page plays practice rounds against a stand-in: same screens,
// a simulated price, nothing on Solana.
import { syncClock } from "./clock.js";
import { b58encode, b58decode } from "./chain.js";
import { isActive } from "./active.js";

const params = new URLSearchParams(location.search);
const FORCED = params.get("practice") === "1" || params.get("mock") === "1" || import.meta.env.VITE_MOCK === "1";
// A node named in the address is honoured only where a developer runs the page. On the public
// site such a link would hand a visitor's wallet to whatever server the link names.
const LOCAL = import.meta.env.DEV || /^(localhost|127\.0\.0\.1|\[::1\])$/.test(location.hostname);
let base = ((LOCAL && params.get("node")) || import.meta.env.VITE_NODE_URL || "").replace(/\/$/, "");
let impl = null;
let mode = "loading"; // loading | live | practice
let why = null; // forced | offline | engine

export const practice = () => mode === "practice";
export const practiceReason = () => why;

async function nodeUrl() {
  if (base) return base;
  try {
    const r = await fetch("/node.json", { cache: "no-store" });
    if (r.ok) base = ((await r.json()).url || "").replace(/\/$/, "");
  } catch {}
  return base;
}

async function call(method, path, body, ms = 20000) {
  if (!base) throw new Error("No node is configured.");
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), ms);
  try {
    let res;
    try {
      res = await fetch(base + path, {
        method,
        signal: ctl.signal,
        headers: body ? { "content-type": "application/json" } : {},
        body: body ? JSON.stringify(body) : undefined,
      });
    } catch {
      // No answer at all (offline, a timeout, the tunnel): whether it arrived is not known.
      throw Object.assign(new Error("Could not reach fastflow."), { code: null, unanswered: true });
    }
    const data = await res.json().catch(() => ({}));
    if (!res.ok) {
      // The node answered, so it did not do what was asked. `status` says that much.
      const e = new Error(data.error || `The node answered ${res.status}.`);
      e.code = data.code || null;
      e.status = res.status;
      throw e;
    }
    return data;
  } finally {
    clearTimeout(timer);
  }
}

const real = {
  health: async () => {
    const t0 = performance.now();
    const h = await call("GET", "/api/health", null, 6000);
    syncClock(h.now, performance.now() - t0);
    return h;
  },
  // `active=1` is what asks the engine to keep opening rounds: only while somebody is here.
  // With an asset and a round length, it asks for that market alone.
  // `ask` false reads the rounds without asking for any.
  markets: (asset, secs, ask = true) =>
    call("GET", `/api/markets${ask && isActive() ? `?active=1${asset ? `&asset=${asset}` : ""}${secs ? `&secs=${secs}` : ""}` : ""}`),
  tickets: (market) => call("GET", `/api/market/${market}/tickets`),
  price: (asset = "SOL") => call("GET", `/api/price?asset=${asset}`),
  history: (asset, from, to) => call("GET", `/api/price/history?asset=${asset}&from=${from}&to=${to}`),
  bet: (market, commitment, mode = "fast", owner) => call("POST", `/api/market/${market}/bet`, { commitment, mode, owner }),
  job: (id) => call("GET", `/api/jobs/${id}`),
  ticket: (market, c) => call("GET", `/api/tickets/${c}?market=${market}`),
  destination: (owner) => call("POST", "/api/destination", { owner }),
  reveal: (c, body) => call("POST", `/api/tickets/${c}/reveal`, body, 60000),
  claim: (c, body) => call("POST", `/api/tickets/${c}/claim`, body, 60000),
  autocollect: (c, body) => call("POST", `/api/tickets/${c}/autocollect`, body),
  autoStatus: (c) => call("GET", `/api/tickets/${c}/autocollect`),
  playStart: (owner) => call("POST", "/api/play/start", { owner }, 40000),
  playSubmit: (tx) => call("POST", "/api/play/submit", { tx }, 60000),
  playBalance: (owner) => call("GET", `/api/play/balance?owner=${owner}`),
};

// ---- practice: the same shapes on a simulated price, at one-minute rounds ---------------
function practiceNode() {
  const R = Math.min(600, Math.max(20, Number(params.get("round")) || 60));
  const REVEAL = Math.max(8, Math.round(R / 5));
  const OBS = R >= 120 ? 10 : 3; // seconds between price readings
  const TICKET = 980300;
  const BASE = { SOL: 59.2, BTC: 47699.6, ETH: 1453.9, BONK: 0.0000018, WIF: 0.1013, JUP: 0.1843 };
  const LIST = (params.get("assets") || "SOL").split(",").filter((a) => BASE[a]);
  const T = () => Date.now() / 1000;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const wave = (t) => 0.0011 * Math.sin(t / 41) + 0.0007 * Math.sin(t / 13.7 + 1) + 0.0004 * Math.sin(t / 4.3 + 2);
  const at = (a, t) => BASE[a] * (1 + wave(t));
  const after = (t) => Math.ceil(t / OBS) * OBS; // the first reading at or after t
  const rnd = (n) => {
    let x = (n ^ 0x9e3779b9) >>> 0;
    x = Math.imul(x ^ (x >>> 16), 0x85ebca6b) >>> 0;
    x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35) >>> 0;
    return ((x ^ (x >>> 16)) >>> 0) / 4294967296;
  };
  const key32 = (label, n) => {
    const b = new Uint8Array(32);
    b.set(new TextEncoder().encode(label).slice(0, 24));
    new DataView(b.buffer).setUint32(28, n >>> 0);
    return b58encode(b);
  };
  const cOf = (L, i) => {
    let s = "";
    for (let k = 0; k < 8; k++) s += Math.floor(rnd(L * 131 + i * 17 + k) * 4294967296).toString(16).padStart(8, "0");
    return s;
  };
  // A legacy transaction with one empty signature slot, so signing works as it does live.
  const dummyTx = (owner) => {
    const b = new Uint8Array(1 + 64 + 3 + 1 + 32 + 32 + 1);
    b[0] = 1;
    b[65] = 1;
    b[68] = 1;
    b.set(b58decode(owner), 69);
    return btoa(String.fromCharCode(...b));
  };

  const mine = new Map(); // commitment -> { market, ts, side, paid }
  const purse = { exists: false, balance: 0, allowance: 0 };
  const jobs = new Map();
  const byId = new Map(); // market -> [asset, lock]
  let pending = { mint: 0, approve: 0 };

  function round(a, L) {
    const t = T();
    const E = L + R;
    const id = key32(`practice-${a}-`, L);
    byId.set(id, [a, L]);
    const oT = after(L);
    const cT = after(E);
    const openV = at(a, oT);
    const closeV = at(a, cT);
    const opened = t >= oT + 1;
    const resolved = t >= cT + 2;
    const outcome = resolved ? (closeV > openV ? "yes" : "no") : null;
    const resolvedTs = cT + 2;
    const revealEnd = resolvedTs + REVEAL;
    const others = 1 + Math.floor(rnd(L) * 6);
    const all = [
      { c: cOf(L, 90), side: "yes", ts: L - 2 * R + 2, house: true },
      { c: cOf(L, 91), side: "no", ts: L - 2 * R + 3, house: true },
      ...Array.from({ length: others }, (_, i) => ({
        c: cOf(L, i),
        side: rnd(L * 31 + i) < 0.5 ? "yes" : "no",
        ts: L - 4 - rnd(L * 7 + i) * (2 * R - 12),
        house: false,
      })),
      ...[...mine].filter(([, v]) => v.market === id).map(([c, v]) => ({ c, side: v.side, ts: v.ts, house: false })),
    ]
      .filter((x) => x.ts <= t)
      .sort((x, y) => x.ts - y.ts);
    const win = outcome ? all.filter((x) => x.side === outcome) : [];
    const shown = win.filter((_, i) => t >= resolvedTs + 1.5 + i * 1.3); // winners open one by one
    const settled = resolved && t >= revealEnd;
    const pot = all.length * TICKET;
    return {
      all,
      win,
      shown,
      settled,
      revealEnd,
      pub: {
        market: id,
        asset: a,
        question: `Will ${a}/USD be higher at the finish than at the start? (practice)`,
        phase: resolved ? "resolved" : "open",
        close_ts: L,
        lock_ts: L,
        end_ts: E,
        round_secs: R,
        stage: t < L ? "open" : !resolved ? "live" : settled ? "settled" : "opening",
        reveal_end_ts: resolved ? revealEnd : null,
        resolve_sig: resolved ? "practice" : null,
        ticket_amount: TICKET,
        pot,
        sealed_count: all.length,
        seed_per_side: 1,
        winners: settled ? win.length : shown.length,
        share: settled && win.length ? Math.floor(pot / win.length) : 0,
        outcome,
        price_open: opened ? openV : null,
        price_close: resolved ? closeV : null,
        open_obs_ts: opened ? oT : null,
        close_obs_ts: resolved ? cT : null,
      },
    };
  }
  const roundOf = (id) => {
    const at = byId.get(id);
    return at ? round(at[0], at[1]) : null;
  };
  const fail = (code, error) => {
    const e = new Error(error);
    e.code = code;
    throw e;
  };
  const account = key32("practice-purse-", 1);

  return {
    health: async () => ({ ok: true, now: T(), queue: 0 }),
    markets: async () => {
      const cur = Math.floor(T() / R) * R;
      const out = [];
      for (const a of LIST) for (let k = -10; k <= 2; k++) out.push(round(a, cur + k * R).pub);
      return out;
    },
    tickets: async (id) => {
      const r = roundOf(id);
      if (!r) return [];
      return r.all.map((x) => ({
        commitment: x.c,
        state: r.win.includes(x) && r.settled ? "claimed" : r.shown.includes(x) ? "revealed" : "sealed",
        side: null,
        ts: Math.floor(x.ts),
        signature: "practice",
        house: x.house,
      }));
    },
    price: async (a = "SOL") => {
      const ts = Math.floor(T() / OBS) * OBS;
      return { usd: at(a, ts), ts, source: "practice" };
    },
    history: async (a, from, to) => {
      const points = [];
      for (let ts = after(from); ts <= to; ts += OBS) points.push([ts, at(a, ts)]);
      return { points, source: "practice" };
    },
    bet: async (id, c, _mode, owner) => {
      const where = byId.get(id);
      if (!owner) fail("wallet", "Connect a wallet first");
      if (!where) fail("market", "No such round");
      if (where[1] - T() < 4) fail("locked", "This round just locked");
      if (purse.allowance < TICKET) fail("approve", "Approve test dollars first");
      if (purse.balance < TICKET) fail("funds", "Not enough test dollars");
      const job = Math.random().toString(16).slice(2);
      jobs.set(job, { t0: Date.now(), c, id });
      return { job, position: 0, mode: "fast" };
    },
    job: async (j) => {
      const x = jobs.get(j);
      if (!x) return { error: "unknown job" };
      if (Date.now() - x.t0 < 900) return { stage: "sealing", landed: 0, total: 1 };
      if (!x.done) {
        x.done = true;
        purse.balance -= TICKET;
        mine.set(x.c, { market: x.id, ts: T() });
      }
      return { stage: "done", landed: 1, total: 1, signature: "practice" };
    },
    ticket: async () => ({ state: "sealed" }),
    destination: async () => ({ token_account: account }),
    reveal: async () => ({ signature: "practice" }),
    claim: async () => ({ signature: "practice" }),
    autocollect: async (c, body) => {
      const m = mine.get(c);
      if (m) m.side = body.practice_side;
      return { ok: true };
    },
    autoStatus: async (c) => {
      const m = mine.get(c);
      const r = m && roundOf(m.market);
      if (!r) return { state: "none" };
      if (!r.pub.outcome) return { state: "waiting" };
      if (m.side !== r.pub.outcome) return { state: "lost" };
      if (T() < r.revealEnd + 1.5) return { state: "revealed", reveal_tx: "practice" };
      if (!m.paid) {
        m.paid = true;
        purse.balance += r.pub.share;
      }
      return { state: "paid", reveal_tx: "practice", claim_tx: "practice" };
    },
    playStart: async (owner) => {
      const mint = purse.balance < 2 * TICKET ? 20_000_000 - purse.balance : 0;
      const approve = purse.allowance < 100_000_000 ? 1_000_000_000 : 0;
      const ready = !mint && !approve;
      pending = { mint, approve };
      return { ready, tx: ready ? undefined : dummyTx(owner), token_account: account, balance: purse.balance, allowance: purse.allowance, grant: { mint, approve } };
    },
    playSubmit: async () => {
      await sleep(600);
      purse.exists = true;
      purse.balance += pending.mint;
      if (pending.approve) purse.allowance = pending.approve;
      pending = { mint: 0, approve: 0 };
      return { signature: "practice", balance: purse.balance, allowance: purse.allowance };
    },
    playBalance: async () => ({
      token_account: account,
      exists: purse.exists,
      balance: purse.balance,
      allowance: purse.allowance,
      ready: purse.balance >= TICKET && purse.allowance >= TICKET,
    }),
  };
}

let booting;
/** Decides once whether this page plays live or practice. Resolves to "live" or "practice". */
export function boot() {
  booting ||= (async () => {
    if (FORCED) why = "forced";
    else {
      try {
        await nodeUrl();
        const h = await real.health();
        const ms = await real.markets();
        if (h.rounds || ms.some((m) => Number(m.round_secs) > 0)) {
          impl = real;
          mode = "live";
          return mode;
        }
        why = "engine";
      } catch {
        why = "offline";
      }
    }
    impl = practiceNode();
    mode = "practice";
    return mode;
  })();
  return booting;
}

/** The page is in practice because the node was off or ran no rounds: has that changed? */
export async function probe() {
  if (mode !== "practice" || why === "forced") return false;
  try {
    if (!params.get("node") && !import.meta.env.VITE_NODE_URL) base = ""; // the address may have moved
    await nodeUrl();
    await real.health();
    return (await real.markets()).some((m) => Number(m.round_secs) > 0);
  } catch {
    return false;
  }
}

export const node = new Proxy(
  {},
  {
    get:
      (_, name) =>
      async (...args) => {
        await boot();
        return impl[name](...args);
      },
  },
);
