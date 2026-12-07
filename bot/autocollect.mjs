#!/usr/bin/env node
// Auto-collect: pays winners who never come back.
//
// The browser timelock-encrypts a payout bundle (side, salt, key_hash, vk, destination and a
// Falcon payout signature) to the drand quicknet round at the market's close, and the node
// stores it in ~/.vineland/devnet/sealed/autocollect/<commitment>.json. This loop opens each
// bundle once its market is resolved and its round is out, then for a winning ticket reveals
// before reveal_end and claims after it, through the node's relay endpoints.
//
// The decrypted bundle lives only in memory: no side, salt or signature is written to disk or
// logged. Only <commitment>.status.json is written. One JSON line per state change.
//
//   node bot/autocollect.mjs [--node http://127.0.0.1:8799] [--once]
import { readFileSync, writeFileSync, readdirSync, renameSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { timelockDecrypt, mainnetClient } from "tlock-js";

const argv = process.argv.slice(2);
const arg = (f, d) => (argv.includes(f) ? argv[argv.indexOf(f) + 1] : d);
const NODE = arg("--node", "http://127.0.0.1:8799");
const ONCE = argv.includes("--once");
const DIR = join(homedir(), ".vineland/devnet/sealed/autocollect");
const POLL_MS = 5000;
const TRIES = 3;
const drand = mainnetClient(); // tlock-js 0.9.0: quicknet, chain 52db9ba7..., verified beacons

const log = (o) => console.log(JSON.stringify({ ts: Math.floor(Date.now() / 1000), ...o }));
const now = () => Math.floor(Date.now() / 1000);

function readJson(p) {
  try {
    return JSON.parse(readFileSync(p, "utf8"));
  } catch {
    return null;
  }
}

function setStatus(c, st) {
  const p = join(DIR, `${c}.status.json`);
  writeFileSync(`${p}.tmp`, JSON.stringify(st));
  renameSync(`${p}.tmp`, p);
  log({ commitment: c, state: st.state, ...(st.error ? { error: st.error } : {}), ...(st.reveal_tx ? { reveal_tx: st.reveal_tx } : {}), ...(st.claim_tx ? { claim_tx: st.claim_tx } : {}) });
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

// tlock-js prints each fetched beacon to stdout; keep stdout to our JSON lines.
async function open(ciphertext) {
  const keep = console.log;
  console.log = () => {};
  try {
    return await timelockDecrypt(ciphertext, drand);
  } finally {
    console.log = keep;
  }
}

// Per-commitment memory: decrypted bundles of winners waiting for reveal_end, and retry counts.
const held = new Map();
const tries = new Map();

async function attempt(c, what, f) {
  try {
    return await f();
  } catch (e) {
    const n = (tries.get(`${c}:${what}`) || 0) + 1;
    tries.set(`${c}:${what}`, n);
    if (n >= TRIES) {
      held.delete(c);
      setStatus(c, { state: "failed", error: `${what}: ${e.message}`.slice(0, 300) });
    }
    return null;
  }
}

async function step(c, entry) {
  const st = readJson(join(DIR, `${c}.status.json`)) || { state: "waiting" };
  if (!["waiting", "revealed"].includes(st.state)) return;

  const m = await api("GET", `/api/market/${entry.market}`).catch(() => null);
  if (m?.phase === "swept") {
    held.delete(c);
    return setStatus(c, { state: "failed", error: "the market was swept before this ticket was collected" });
  }
  if (!m || m.phase !== "resolved" || !m.outcome) return; // open or closed, not resolved yet: wait

  let b = held.get(c);
  if (!b) {
    let pt;
    try {
      pt = await open(entry.ciphertext);
    } catch (e) {
      const msg = String(e.message || e);
      if (/too early/i.test(msg)) return; // round not out yet: wait
      const n = (tries.get(`${c}:open`) || 0) + 1;
      tries.set(`${c}:open`, n);
      if (n >= TRIES) setStatus(c, { state: "failed", error: `decrypt: ${msg}`.slice(0, 300) });
      return;
    }
    try {
      b = JSON.parse(pt.toString("utf8"));
    } catch {
      return setStatus(c, { state: "failed", error: "bundle is not JSON" });
    }
    if (b.v !== 1 || b.commitment !== c || b.market !== entry.market) {
      return setStatus(c, { state: "failed", error: "bundle does not match its ticket" });
    }
    const side = b.side === 1 || b.side === "yes" ? "yes" : b.side === 0 || b.side === "no" ? "no" : null;
    if (!side) return setStatus(c, { state: "failed", error: "bundle has no side" });
    if (side !== m.outcome) return setStatus(c, { state: "lost" }); // the bundle is dropped here
    b = { ...b, side };
    held.set(c, b);
  }

  if (st.state === "waiting") {
    if (now() >= m.reveal_end_ts) return setStatus(c, { state: "failed", error: "reveal window closed before the bundle opened" });
    const r = await attempt(c, "reveal", () =>
      api("POST", `/api/tickets/${c}/reveal`, { market: b.market, side: b.side, salt: b.salt, key_hash: b.key_hash }),
    );
    if (r) setStatus(c, { state: "revealed", reveal_tx: r.tx || r.signature });
    return;
  }

  // revealed: claim only after reveal_end
  if (now() <= m.reveal_end_ts) return;
  const r = await attempt(c, "claim", () =>
    api("POST", `/api/tickets/${c}/claim`, { market: b.market, destination: b.destination, vk: b.vk, sig: b.sig }),
  );
  if (r) {
    held.delete(c);
    setStatus(c, { state: "paid", reveal_tx: st.reveal_tx, claim_tx: r.tx || r.signature });
  }
}

async function tick() {
  let names = [];
  try {
    names = readdirSync(DIR).filter((n) => /^[0-9a-f]{64}\.json$/.test(n));
  } catch {
    return;
  }
  for (const n of names) {
    const c = n.slice(0, 64);
    const entry = readJson(join(DIR, n));
    if (!entry || !entry.ciphertext || !entry.market) continue;
    await step(c, entry).catch((e) => log({ commitment: c, note: `tick error: ${e.message}` }));
  }
}

// A revealed ticket whose bundle was held by a previous run is re-opened from its ciphertext
// on the next tick (the round is long out by then), so a restart never strands a winner.
log({ event: "start", node: NODE, dir: DIR, once: ONCE });
if (ONCE) {
  await tick();
} else {
  for (;;) {
    await tick();
    await new Promise((r) => setTimeout(r, POLL_MS));
  }
}
