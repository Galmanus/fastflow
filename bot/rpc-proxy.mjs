// One keep-alive door to the Solana RPC for every short-lived `vsm` process.
//
// The node starts a `vsm` per request, and each one opened its own connection to the public
// RPC, which allows 40 new connections per window (x-ratelimit-connrate-limit: 40). Past that
// it answers 429 with a Retry-After of about ten seconds, and the Solana client sleeps through
// it: a pick that takes 2.5 s took 13 s. Here a few connections are kept open and shared, so
// the connection count stops growing with the request count.
//
//   node rpc-proxy.mjs                      # listens on 127.0.0.1:8898, forwards to devnet
//   VINELAND_RPC=http://127.0.0.1:8898 ./target/debug/vsm-node ...
//
// Devnet only by default; `vsm` still asks the cluster for its genesis hash through this
// door and refuses mainnet. A 429 that still comes back is logged with the budgets the RPC
// reports, and tried again a few times before the caller sees it.
import http from "node:http";
import https from "node:https";

const UP = new URL(process.env.UPSTREAM || "https://api.devnet.solana.com");
const PORT = Number(process.env.PORT || 8898);
const agent = new https.Agent({ keepAlive: true, keepAliveMsecs: 15000, maxSockets: 6 });
const log = (o) => console.log(JSON.stringify({ ts: Math.floor(Date.now() / 1000), ...o }));
const stats = { requests: 0, limited: 0, errors: 0 };

const rpcMethod = (body) => {
  try {
    const j = JSON.parse(body);
    return Array.isArray(j) ? `batch(${j.length})` : j.method;
  } catch {
    return "?";
  }
};

function forward(body, tries, done) {
  const req = https.request(
    {
      host: UP.hostname,
      port: UP.port || 443,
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
          });
          if (tries > 0) return setTimeout(() => forward(body, tries - 1, done), 600);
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

http
  .createServer((req, res) => {
    if (req.method === "GET") {
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: true, upstream: UP.origin, ...stats }));
    }
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      stats.requests++;
      forward(Buffer.concat(chunks).toString("utf8"), 4, (status, headers, buf) => {
        const out = { "content-type": headers["content-type"] || "application/json" };
        if (headers["retry-after"]) out["retry-after"] = headers["retry-after"];
        res.writeHead(status, out);
        res.end(buf);
      });
    });
  })
  .listen(PORT, "127.0.0.1", () => log({ event: "start", port: PORT, upstream: UP.origin }));
