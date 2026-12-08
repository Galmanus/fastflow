// node --test rpc-proxy.test.mjs
//
// The door is started as it runs in production (its own process), in front of a stand-in
// RPC on this machine that remembers what reached it and when.
import { test } from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const PROXY = fileURLToPath(new URL("./rpc-proxy.mjs", import.meta.url));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// `refuse(ask, n)` true: the n-th request is answered 429, as the public RPC does.
// `raw(ask)`: the result as JSON text, for digits JavaScript itself cannot hold.
async function standIn({ refuse = () => false, delay = 0, raw = null } = {}) {
  const seen = [];
  const server = http.createServer((req, res) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", async () => {
      const ask = JSON.parse(Buffer.concat(chunks).toString("utf8"));
      seen.push({ at: Date.now(), method: ask.method, params: ask.params });
      const n = seen.length;
      if (delay) await sleep(delay);
      if (refuse(ask, n)) {
        res.writeHead(429, { "content-type": "application/json", "retry-after": "10" });
        return res.end(JSON.stringify({ jsonrpc: "2.0", error: { code: 429, message: "Too many requests" }, id: ask.id }));
      }
      res.writeHead(200, { "content-type": "application/json" });
      if (api.reshape) return res.end(api.reshape(ask, n));
      if (raw) return res.end(`{"jsonrpc":"2.0","result":${raw(ask, n)},"id":${JSON.stringify(ask.id)}}\n`);
      res.end(JSON.stringify({ jsonrpc: "2.0", result: `${ask.method} #${n}`, id: ask.id }));
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const api = {
    seen,
    reshape: null,
    port: server.address().port,
    close: () => {
      server.closeAllConnections();
      return new Promise((r) => server.close(r));
    },
  };
  return api;
}

async function freePort() {
  const s = http.createServer();
  await new Promise((r) => s.listen(0, "127.0.0.1", r));
  const { port } = s.address();
  await new Promise((r) => s.close(r));
  return port;
}

async function door(t, rpc, env = {}) {
  const port = await freePort();
  const child = spawn(process.execPath, [PROXY], {
    env: { ...process.env, UPSTREAM: `http://127.0.0.1:${rpc.port}`, PORT: String(port), ...env },
    stdio: ["ignore", "pipe", "inherit"],
  });
  t.after(async () => {
    child.kill();
    await rpc.close();
  });
  await new Promise((resolve, reject) => {
    child.stdout.once("data", resolve); // its "start" line
    child.once("exit", () => reject(new Error("the door did not start")));
  });
  const url = `http://127.0.0.1:${port}/`;
  let ids = 100;
  return {
    url,
    ask: async (method, params = [], id = ids++) => {
      const r = await fetch(url, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ jsonrpc: "2.0", id, method, params }),
      });
      return { status: r.status, body: await r.json() };
    },
    stats: async () => (await fetch(url)).json(),
  };
}

test("what can never change is asked of the RPC once", async (t) => {
  const rpc = await standIn();
  const d = await door(t, rpc);
  const a = await d.ask("getGenesisHash", [], 7);
  const b = await d.ask("getGenesisHash", [], 8);
  assert.equal(rpc.seen.length, 1);
  assert.equal(a.body.result, "getGenesisHash #1");
  assert.deepEqual(b.body, { jsonrpc: "2.0", result: "getGenesisHash #1", id: 8 });
  const s = await d.stats();
  assert.equal(s.from_memory, 1);
  assert.deepEqual(s.by.getGenesisHash, [2, 1]);
});

test("the same read asked again within a moment comes from memory, another read does not", async (t) => {
  const rpc = await standIn();
  const d = await door(t, rpc);
  await d.ask("getAccountInfo", ["A", { commitment: "confirmed" }]);
  const again = await d.ask("getAccountInfo", ["A", { commitment: "confirmed" }], 2);
  assert.equal(rpc.seen.length, 1);
  assert.deepEqual(again.body, { jsonrpc: "2.0", result: "getAccountInfo #1", id: 2 });
  await d.ask("getAccountInfo", ["A", { commitment: "finalized" }]);
  await d.ask("getAccountInfo", ["B", { commitment: "confirmed" }]);
  assert.equal(rpc.seen.length, 3);
});

// Every rent-exempt account carries rentEpoch 18446744073709551615. Read into a JavaScript
// number it becomes 18446744073709552000, which the Solana client refuses as a u64.
test("an answer from memory is the RPC's own text, digit for digit", async (t) => {
  const account = '{"context":{"slot":530783780},"value":{"data":["","base64"],"lamports":2039280,"rentEpoch":18446744073709551615,"space":165}}';
  const rpc = await standIn({ raw: () => account, delay: 60 });
  const d = await door(t, rpc);
  const url = d.url;
  const text = async (id) =>
    (await fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id, method: "getAccountInfo", params: ["A"] }) })).text();
  const [first, waiting] = await Promise.all([text(1), text(2)]); // the second waits on the first
  const later = await text("three"); // from memory
  assert.equal(rpc.seen.length, 1);
  assert.equal(first.trim(), `{"jsonrpc":"2.0","result":${account},"id":1}`);
  assert.equal(waiting.trim(), `{"jsonrpc":"2.0","result":${account},"id":2}`);
  assert.equal(later.trim(), `{"jsonrpc":"2.0","result":${account},"id":"three"}`);
});

test("an answer in a shape this door does not know is passed on and never kept", async (t) => {
  // id before result: valid JSON-RPC, but not the text this door knows how to re-address
  const rpc = await standIn();
  rpc.reshape = (ask, n) => `{"id":${JSON.stringify(ask.id)},"jsonrpc":"2.0","result":"odd #${n}"}`;
  const d = await door(t, rpc);
  const a = await d.ask("getAccountInfo", ["A"], 1);
  const b = await d.ask("getAccountInfo", ["A"], 2);
  assert.deepEqual([a.body, b.body], [{ id: 1, jsonrpc: "2.0", result: "odd #1" }, { id: 2, jsonrpc: "2.0", result: "odd #2" }]);
  assert.equal(rpc.seen.length, 2);
});

test("a read kept for a moment is asked again once the moment has passed", async (t) => {
  const rpc = await standIn();
  const d = await door(t, rpc);
  await d.ask("getAccountInfo", ["A"]);
  await sleep(1700); // getAccountInfo is kept 1.5 s
  const later = await d.ask("getAccountInfo", ["A"]);
  assert.equal(rpc.seen.length, 2);
  assert.equal(later.body.result, "getAccountInfo #2");
});

test("the same read asked five times at once goes to the RPC once", async (t) => {
  const rpc = await standIn({ delay: 150 });
  const d = await door(t, rpc);
  const all = await Promise.all([1, 2, 3, 4, 5].map((id) => d.ask("getProgramAccounts", ["P"], id)));
  assert.equal(rpc.seen.length, 1);
  assert.deepEqual(all.map((r) => r.body.id), [1, 2, 3, 4, 5]);
  assert.ok(all.every((r) => r.status === 200 && r.body.result === "getProgramAccounts #1"));
});

test("anything sent to the chain empties the memory, except what never changes", async (t) => {
  const rpc = await standIn();
  const d = await door(t, rpc);
  await d.ask("getGenesisHash");
  await d.ask("getAccountInfo", ["A"]);
  await d.ask("sendTransaction", ["signed bytes"]);
  const after = await d.ask("getAccountInfo", ["A"]);
  await d.ask("getGenesisHash");
  assert.deepEqual(rpc.seen.map((m) => m.method), ["getGenesisHash", "getAccountInfo", "sendTransaction", "getAccountInfo"]);
  assert.equal(after.body.result, "getAccountInfo #4");
});

test("a refused read is not kept, and the callers waiting on it get the refusal", async (t) => {
  const rpc = await standIn({ refuse: (_, n) => n <= 5, delay: 30 });
  const d = await door(t, rpc, { HOLD_MS: "40" });
  const both = await Promise.all([d.ask("getBalance", ["W"]), d.ask("getBalance", ["W"])]);
  assert.deepEqual(both.map((r) => r.status), [429, 429]);
  assert.equal(rpc.seen.length, 5); // one caller's request, tried five times
  const next = await d.ask("getBalance", ["W"]);
  assert.equal(next.status, 200);
  assert.equal(next.body.result, "getBalance #6");
});

test("a burst leaves at the set pace", async (t) => {
  const rpc = await standIn();
  const d = await door(t, rpc, { BURST: "4", PER_SEC: "10" });
  const all = await Promise.all(Array.from({ length: 14 }, () => d.ask("getSlot")));
  assert.ok(all.every((r) => r.status === 200));
  assert.equal(rpc.seen.length, 14);
  const t0 = rpc.seen[0].at;
  // The i-th request may not leave before (i - 4) tenths of a second have passed.
  rpc.seen.forEach((m, i) => {
    if (i >= 4) assert.ok(m.at - t0 >= (i - 4) * 100 - 60, `request ${i} left after ${m.at - t0} ms`);
  });
  assert.ok(rpc.seen[13].at - t0 >= 900, `the last one left after ${rpc.seen[13].at - t0} ms`);
});

test("a 429 holds everything for a moment and the caller never sees it", async (t) => {
  const rpc = await standIn({ refuse: (_, n) => n === 1 });
  const d = await door(t, rpc, { HOLD_MS: "300", PER_SEC: "50" }); // a pace that alone would not explain the wait
  const refused = d.ask("getSlot");
  await sleep(60);
  const other = d.ask("getSignatureStatuses", [["sig"]]);
  const [a, b] = await Promise.all([refused, other]);
  assert.equal(a.status, 200);
  assert.equal(b.status, 200);
  assert.equal(rpc.seen.length, 3);
  assert.ok(rpc.seen[1].at - rpc.seen[0].at >= 280, `the next request left ${rpc.seen[1].at - rpc.seen[0].at} ms after the 429`);
  assert.equal((await d.stats()).limited, 1);
});

test("after four more refusals the answer goes back to the caller as it is", async (t) => {
  const rpc = await standIn({ refuse: () => true });
  const d = await door(t, rpc, { HOLD_MS: "50" });
  const r = await d.ask("sendTransaction", ["signed bytes"]);
  assert.equal(r.status, 429);
  assert.equal(rpc.seen.length, 5);
});

test("a send goes ahead of reads that are waiting their turn", async (t) => {
  const rpc = await standIn();
  const d = await door(t, rpc, { BURST: "1", PER_SEC: "5" });
  const reads = ["a", "b", "c", "d", "e", "f"].map((k) => d.ask("getAccountInfo", [k]));
  await sleep(40); // one read has left, five wait
  const send = d.ask("sendTransaction", ["signed bytes"]);
  await Promise.all([...reads, send]);
  assert.equal(rpc.seen.map((m) => m.method).indexOf("sendTransaction"), 1);
});

test("a caller's connection left idle for six seconds is still open", async (t) => {
  // The Solana client keeps its connections for 90 s. A door that drops an idle one sooner
  // makes the client's next request fail with "connection closed before message completed".
  const rpc = await standIn();
  const d = await door(t, rpc);
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  t.after(() => agent.destroy());
  const ask = () =>
    new Promise((resolve, reject) => {
      const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getSlot", params: [] });
      const req = http.request(d.url, { method: "POST", agent, headers: { "content-type": "application/json", "content-length": Buffer.byteLength(body) } }, (res) => {
        res.resume();
        res.on("end", () => resolve(req.reusedSocket));
      });
      req.on("error", reject);
      req.end(body);
    });
  assert.equal(await ask(), false); // the first request opens the connection
  await sleep(6000);
  assert.equal(await ask(), true, "the door dropped the idle connection");
});
