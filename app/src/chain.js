// Public read-only mode: the market straight from devnet, no node. Decodes the
// `Market` account (programs/vineland-market/src/state.rs) into the same shape
// as `vsm status --json --public`, so the screens cannot tell the two apart.

export const RPC = import.meta.env?.VITE_RPC || "https://api.devnet.solana.com";
export const MARKET_PROGRAM = "6kwvkZuQFu1sfurAxku5xQhXPitm65PYKe3ZoTF54YGD";

const B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

export function b58encode(bytes) {
  let n = 0n;
  for (const b of bytes) n = n * 256n + BigInt(b);
  let s = "";
  while (n > 0n) {
    s = B58[Number(n % 58n)] + s;
    n /= 58n;
  }
  for (const b of bytes) {
    if (b !== 0) break;
    s = "1" + s;
  }
  return s;
}

export function b58decode(s) {
  let n = 0n;
  for (const c of s) {
    const i = B58.indexOf(c);
    if (i < 0) throw new Error("not base58");
    n = n * 58n + BigInt(i);
  }
  const out = [];
  while (n > 0n) {
    out.unshift(Number(n % 256n));
    n /= 256n;
  }
  for (const c of s) {
    if (c !== "1") break;
    out.unshift(0);
  }
  return Uint8Array.from(out);
}

async function sha256(bytes) {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
}
const enc = (s) => new TextEncoder().encode(s);
const eq = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);

async function rpc(method, params) {
  const res = await fetch(RPC, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });
  const j = await res.json();
  if (j.error) throw new Error(`${method}: ${j.error.message}`);
  return j.result;
}

/** Field offsets of `Market` after the 8-byte discriminator (borsh, little endian). */
export function parseMarket(d) {
  const v = new DataView(d.buffer, d.byteOffset, d.byteLength);
  const u64 = (o) => Number(v.getBigUint64(o, true));
  const i64 = (o) => Number(v.getBigInt64(o, true));
  return {
    question_hash: d.slice(176, 208),
    close_ts: i64(208),
    resolve_deadline_ts: i64(216),
    reveal_window_secs: i64(224),
    ticket_amount: u64(232),
    phase: d[240],
    outcome: d[241],
    sealed_count: v.getUint32(242, true),
    winners: v.getUint32(246, true),
    pot: u64(250),
    share: u64(258),
    resolved_ts: i64(266),
  };
}

let resolveSigCache = {};

/** The transaction that carried `resolve` for this market, found by its discriminator. */
async function findResolveSig(market) {
  if (resolveSigCache[market]) return resolveSigCache[market];
  const disc = (await sha256(enc("global:resolve"))).slice(0, 8);
  const sigs = await rpc("getSignaturesForAddress", [market, { limit: 100 }]);
  for (const { signature, err } of sigs) {
    if (err) continue;
    const tx = await rpc("getTransaction", [signature, { encoding: "json", maxSupportedTransactionVersion: 0 }]);
    const keys = tx?.transaction?.message?.accountKeys || [];
    for (const ix of tx?.transaction?.message?.instructions || []) {
      if (keys[ix.programIdIndex] !== MARKET_PROGRAM) continue;
      if (eq(b58decode(ix.data).slice(0, 8), disc)) {
        resolveSigCache[market] = signature;
        return signature;
      }
    }
  }
  return null;
}

/**
 * The public view of `market` at `now` (unix seconds). `question` is the text the
 * deployment was built with; it is shown only if it hashes to the on-chain
 * `question_hash`, otherwise the hash itself is shown.
 */
export async function getMarket(market, question, now = Math.floor(Date.now() / 1000)) {
  const info = await rpc("getAccountInfo", [market, { encoding: "base64" }]);
  if (!info?.value) throw new Error(`no account at ${market}`);
  if (info.value.owner !== MARKET_PROGRAM) throw new Error(`${market} is not a sealed market`);
  const d = Uint8Array.from(atob(info.value.data[0]), (c) => c.charCodeAt(0));
  const want = (await sha256(enc("account:Market"))).slice(0, 8);
  if (d.length < 280 || !eq(d.slice(0, 8), want)) throw new Error(`${market} is not a sealed market`);
  const m = parseMarket(d);

  const qOk = question && eq(await sha256(enc(question)), m.question_hash);
  const hex = [...m.question_hash].map((b) => b.toString(16).padStart(2, "0")).join("");
  const resolved = m.phase !== 0;
  const phase = m.phase === 0 ? (now >= m.close_ts ? "closed" : "open") : m.phase === 1 ? "resolved" : "swept";
  return {
    market,
    question: qOk ? question : `Question sha256 ${hex}`,
    phase,
    close_ts: m.close_ts,
    resolve_deadline_ts: m.resolve_deadline_ts,
    reveal_end_ts: resolved ? m.resolved_ts + m.reveal_window_secs : null,
    ticket_amount: m.ticket_amount,
    pot: m.pot,
    sealed_count: m.sealed_count,
    outcome: resolved ? (m.outcome === 1 ? "yes" : "no") : null,
    resolve_sig: resolved ? await findResolveSig(market) : null,
    winners: m.winners,
    share: m.share,
  };
}
