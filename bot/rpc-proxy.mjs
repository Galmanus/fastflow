// One keep-alive door to the Solana RPC for every short-lived `vsm` process.
//
// Measured on 8 Dec 2026: the public devnet RPC locks an address out for the rest of a
// ten-second window once about 40 requests have come from it (its headers advertise 250).
// Every answer in that window is 429 with Retry-After 10, on every method, and the Solana
// client sleeps through it: a pick that takes 2 s took 13 to 35. The node starts a `vsm`
// per request, and each asked the same things again, so two players arriving together were
// enough. This door keeps the whole stack under that budget:
//   - a few connections, kept open and shared;
//   - what cannot change (the genesis hash) is answered from memory, and the same read
//     asked again within a moment gets the answer already here; anything sent to the chain
//     through this door empties that memory, so a read after our own write is fresh;
//   - requests leave at a steady pace: a short burst, then about three a second;
//   - a 429 that still comes back holds everything for a moment and is tried again a few
//     times before the caller sees it. Each is logged with the budgets the RPC reports and
//     how much had been sent in the last second and the last ten.
//
//   node rpc-proxy.mjs                      # listens on 127.0.0.1:8898, forwards to devnet
//   VINELAND_RPC=http://127.0.0.1:8898 ./target/debug/vsm-node ...
//   UPSTREAM=https://... BURST=40 PER_SEC=20 node rpc-proxy.mjs   # an RPC with a real budget
//
// Devnet by default; `vsm` still asks the cluster for its genesis hash through this door
// (the first answer is the upstream's own) and refuses mainnet.
import http from "node:http";
import https from "node:https";

const UP = new URL(process.env.UPSTREAM || "https://api.devnet.solana.com");
const PORT = Number(process.env.PORT || 8898);
const lib = UP.protocol === "http:" ? http : https; // http only for the test's stand-in RPC
const agent = new lib.Agent({ keepAlive: true, keepAliveMsecs: 15000, maxSockets: 6 });
const log = (o) => console.log(JSON.stringify({ ts: Math.floor(Date.now() / 1000), ...o }));
const stats = { requests: 0, sent: 0, from_memory: 0, limited: 0, errors: 0 };
const by = {}; // method -> [asked of this door, sent to the RPC]
const count = (method, i) => ((by[method] ??= [0, 0])[i]++);

// A token bucket: BURST requests may leave at once, then PER_SEC a second. With the
// defaults at most 8 + 3 x 10 = 38 leave in any ten seconds.
const BURST = Number(process.env.BURST || 8);
const PER_SEC = Number(process.env.PER_SEC || 3);
const HOLD_MS = Number(process.env.HOLD_MS || 2500); // how long everything waits after a 429
let tokens = BURST;
let filledAt = Date.now();
const sentAt = []; // when each of the latest requests left, ms
const first = []; // what a player is waiting on: sends, confirmations
const waiting = []; // reads that could also have come from memory
let holdUntil = 0; // after a 429 nothing leaves before this
const recent = (ms) => {
  const from = Date.now() - ms;
  return sentAt.filter((t) => t >= from).length;
};
let pumping = null;
function pump() {
  clearTimeout(pumping);
  while (first.length || waiting.length) {
    const now = Date.now();
    if (now < holdUntil) return void (pumping = setTimeout(pump, holdUntil - now + 5));
    tokens = Math.min(BURST, tokens + ((now - filledAt) / 1000) * PER_SEC);
    filledAt = now;
    if (tokens < 1) return void (pumping = setTimeout(pump, Math.ceil(((1 - tokens) / PER_SEC) * 1000) + 2));
    tokens -= 1;
    sentAt.push(now);
    if (sentAt.length > 600) sentAt.splice(0, sentAt.length - 600);
    stats.sent++;
    (first.length ? first : waiting).shift()();
  }
}
const paced = (go, ahead) => {
  (ahead ? first : waiting).push(go);
  pump();
};

// Reads that may be answered from an answer this many ms old. Zero: for good.
const KEEP = {
  getGenesisHash: 0,
  getMinimumBalanceForRentExemption: 0,
  getLatestBlockhash: 2000,
  getMultipleAccounts: 1500,
  getAccountInfo: 1500,
  getTokenAccountBalance: 1500,
  getProgramAccounts: 3000,
  getSignaturesForAddress: 3000,
  getBalance: 5000,
};
const kept = new Map(); // method + params -> { at, raw }: the result as the RPC wrote it
const asking = new Map(); // the same read already on its way -> the callers waiting for it
const keyOf = (ask) => `${ask.method} ${JSON.stringify(ask.params ?? null)}`;
const methodOf = (key) => key.slice(0, key.indexOf(" "));
const fresh = (ask) => {
  const hit = kept.get(keyOf(ask));
  const ttl = KEEP[ask.method];
  return hit && (ttl === 0 || Date.now() - hit.at < ttl) ? hit : null;
};
// Whatever was sent to the chain may have changed what was read: forget all of it but
// the answers that never change.
const forget = () => {
  for (const k of [...kept.keys()]) if (KEEP[methodOf(k)] !== 0) kept.delete(k);
};

// An answer from memory is the RPC's own text with the caller's id on it. The text is never
// read into JavaScript numbers and written out again: a u64 does not survive that (every
// rent-exempt account carries rentEpoch 18446744073709551615, which comes back out as
// 18446744073709552000, and the Solana client refuses it).
const HEAD = '{"jsonrpc":"2.0","result":';
const tail = (id) => `,"id":${JSON.stringify(id ?? null)}}`;
/** The result's text cut out of a 200 answer to request `id`; null for an error or another shape. */
const resultText = (text, id) => {
  const t = text.trim();
  return t.startsWith(HEAD) && t.endsWith(tail(id)) ? t.slice(HEAD.length, t.length - tail(id).length) : null;
};

const rpcMethod = (body) => {
  try {
    const j = JSON.parse(body);
    return Array.isArray(j) ? `batch(${j.length})` : j.method;
  } catch {
    return "?";
  }
};

// Reads that memory can answer wait behind everything else: a player is waiting on the rest.
function forward(body, tries, done) {
  const method = rpcMethod(body);
  paced(() => {
    count(method, 1);
    send(body, tries, done);
  }, !(method in KEEP) || method === "getLatestBlockhash");
}

function send(body, tries, done) {
  const req = lib.request(
    {
      host: UP.hostname,
      port: UP.port || (lib === http ? 80 : 443),
      path: UP.pathname + UP.search,
      method: "POST",
      agent,
      headers: { "content-type": "application/json", "content-length": Buffer.byteLength(body) },
    },
    (res) => {
      const chunks = [];
      res.on("data", (c) => chunks.push(c));
      res.on("end", () => {
        if (res.statusCode === 429) {
          stats.limited++;
          const h = res.headers;
          log({
            status: 429,
            rpc: rpcMethod(body),
            retry_after: h["retry-after"],
            method_left: h["x-ratelimit-method-remaining"],
            rps_left: h["x-ratelimit-rps-remaining"],
            conn_left: h["x-ratelimit-conn-remaining"],
            connrate_left: h["x-ratelimit-connrate-remaining"],
            tries_left: tries,
            sent_1s: recent(1000),
            sent_10s: recent(10000),
          });
          if (tries > 0) {
            // The window is spent: everything waits, then this is tried again, four times at most.
            holdUntil = Math.max(holdUntil, Date.now() + HOLD_MS);
            tokens = 0;
            return setTimeout(() => forward(body, tries - 1, done), HOLD_MS);
          }
        }
        done(res.statusCode, res.headers, Buffer.concat(chunks));
      });
    },
  );
  req.setTimeout(30000, () => req.destroy(new Error("upstream timed out")));
  req.on("error", (e) => {
    stats.errors++;
    if (tries > 0) return setTimeout(() => forward(body, tries - 1, done), 300);
    done(502, {}, Buffer.from(JSON.stringify({ jsonrpc: "2.0", error: { code: -32000, message: `rpc proxy: ${e.message}` }, id: null })));
  });
  req.end(body);
}

const server = http
  .createServer((req, res) => {
    if (req.method === "GET") {
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: true, upstream: UP.origin, ...stats, queued: first.length + waiting.length, sent_10s: recent(10000), by }));
    }
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      stats.requests++;
      const body = Buffer.concat(chunks).toString("utf8");
      let ask = null;
      try {
        ask = JSON.parse(body);
      } catch {}
      const one = ask && !Array.isArray(ask) && typeof ask.method === "string" ? ask : null;
      count(one ? one.method : rpcMethod(body), 0);
      const reply = (status, type, text) => {
        res.writeHead(status, { "content-type": type || "application/json" });
        res.end(text);
      };
      const answer = (raw) => reply(200, null, HEAD + raw + tail(one.id));
      const pass = (status, headers, buf) => reply(status, headers["content-type"], buf);
      if (one && one.method in KEEP) {
        const hit = fresh(one);
        if (hit) {
          stats.from_memory++;
          return answer(hit.raw);
        }
        // The same read already on its way: wait for that one. If its answer cannot be put
        // under another id, a refusal is shared as it is and anything else is asked again.
        const k = keyOf(one);
        if (asking.has(k)) {
          stats.from_memory++;
          return void asking.get(k).push((raw, status, type, text) =>
            raw != null ? answer(raw) : status !== 200 ? reply(status, type, text) : forward(body, 4, pass),
          );
        }
        asking.set(k, []);
        return forward(body, 4, (status, headers, buf) => {
          const text = buf.toString("utf8");
          const raw = status === 200 ? resultText(text, one.id) : null;
          if (raw != null) kept.set(k, { at: Date.now(), raw });
          if (kept.size > 2000) for (const [old, v] of [...kept]) if (KEEP[methodOf(old)] !== 0 && Date.now() - v.at > 10000) kept.delete(old);
          const others = asking.get(k) || [];
          asking.delete(k);
          reply(status, headers["content-type"], buf);
          for (const f of others) f(raw, status, headers["content-type"], text);
        });
      }
      const write = !one || one.method === "sendTransaction" || one.method === "requestAirdrop";
      if (write) forget();
      forward(body, 4, (status, headers, buf) => {
        if (write) forget();
        pass(status, headers, buf);
      });
    });
  })
  .listen(PORT, "127.0.0.1", () => log({ event: "start", port: PORT, upstream: UP.origin }));
// A caller's idle connection is kept longer than the caller keeps it (the Solana client: 90 s).
// Node's default is 5 s, and a client that reuses a connection the door has just closed fails
// with "connection closed before message completed".
server.keepAliveTimeout = 120_000;
server.headersTimeout = 125_000;

