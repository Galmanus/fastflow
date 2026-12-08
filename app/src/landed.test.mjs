// node --test src/landed.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { landed, untilLanded } from "./landed.js";

test("a ticket the node does not find has not landed", () => {
  // what GET /api/tickets/:c answers, with 200, for a commitment that is not on chain
  assert.equal(landed({ key_hash: null, state: "none" }), false);
  assert.equal(landed(null), false);
  assert.equal(landed({}), false);
});

test("a ticket in any state the chain knows has landed", () => {
  for (const state of ["sealed", "revealed", "claimed", "refunded"]) assert.equal(landed({ state }), true, state);
});

test("a pick that shows up on a later ask has landed", async () => {
  const answers = [{ state: "none" }, new Error("offline"), { state: "sealed" }];
  const waits = [];
  const ask = async () => {
    const a = answers.shift();
    if (a instanceof Error) throw a;
    return a;
  };
  assert.equal(await untilLanded(ask, { tries: 6, gap: 2000, sleep: async (ms) => waits.push(ms) }), "yes");
  assert.deepEqual(waits, [2000, 2000]);
  assert.equal(answers.length, 0);
});

test("a pick that never shows up has not landed, after every ask was made", async () => {
  let asked = 0;
  const ask = async () => (asked++, { state: "none" });
  assert.equal(await untilLanded(ask, { tries: 4, gap: 10, sleep: async () => {} }), "no");
  assert.equal(asked, 4);
});

test("when the node never answers, what became of the pick is not known", async () => {
  let asked = 0;
  const ask = async () => {
    asked++;
    throw new Error("offline");
  };
  assert.equal(await untilLanded(ask, { tries: 3, gap: 10, sleep: async () => {} }), "unknown");
  assert.equal(asked, 3);
});

test("one answer of none among failed asks is a no", async () => {
  const answers = [new Error("offline"), { state: "none" }, new Error("offline")];
  const ask = async () => {
    const a = answers.shift();
    if (a instanceof Error) throw a;
    return a;
  };
  assert.equal(await untilLanded(ask, { tries: 3, gap: 10, sleep: async () => {} }), "no");
});
