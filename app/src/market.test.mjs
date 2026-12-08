import test from "node:test";
import assert from "node:assert/strict";
import { payRange, view, tierName, span } from "./market.js";

const T = 980300;

test("alone with the house, one position is paid exactly: three in the pool, two winners", () => {
  // 2 house seeds + mine = 3 positions; if my side wins, the winners are me and the house seed.
  assert.deepEqual(payRange(3 * T, 3, 1, 1, 0), [Math.floor((3 * T) / 2), Math.floor((3 * T) / 2)]);
});

test("with strangers in the book the payout is a range: all of them with me, or none", () => {
  // 2 seeds + 3 strangers + mine = 6. Worst: 3 strangers + seed + me = 5 winners. Best: seed + me.
  assert.deepEqual(payRange(6 * T, 6, 1, 1, 0), [Math.floor((6 * T) / 5), Math.floor((6 * T) / 2)]);
});

test("a position I hold on the other side cannot be a winner with me", () => {
  // 2 seeds + mine Up + mine Down = 4. If Up wins: me + seed, never my own Down.
  assert.deepEqual(payRange(4 * T, 4, 1, 1, 1), [2 * T, 2 * T]);
});

test("five positions alone with the house get back less per position than one does", () => {
  const [lo5] = payRange(7 * T, 7, 1, 5, 0);
  const [lo1] = payRange(3 * T, 3, 1, 1, 0);
  assert.ok(lo5 / 5 < lo1);
  assert.equal(lo5, Math.floor((5 * 7 * T) / 6));
});

test("the view keeps to one round length when asked", () => {
  const m = (secs, lock) => ({ market: `${secs}-${lock}`, asset: "BTC", round_secs: secs, lock_ts: lock, end_ts: lock + secs });
  const all = [m(10, 1030), m(60, 1040), m(60, 990)];
  assert.equal(view(all, "BTC", 1000, 10).next.market, "10-1030");
  assert.equal(view(all, "BTC", 1000, 60).next.market, "60-1040");
  assert.equal(view(all, "BTC", 1000, 60).playing.market, "60-990");
  assert.equal(view(all, "BTC", 1000).next.market, "10-1030");
  assert.equal(view(all, "SOL", 1000, 60).next, null);
});

test("round lengths read as people say them", () => {
  assert.deepEqual([10, 60, 120, 300, 3600].map(tierName), ["10 s", "1 min", "2 min", "5 min", "1 h"]);
  assert.deepEqual([10, 60, 120, 3600].map(span), ["10 seconds", "one minute", "2 minutes", "one hour"]);
});

test("a round that closed its positions and has not started yet is the closing one", () => {
  const m = (lock) => ({ market: `m-${lock}`, asset: "BTC", round_secs: 10, lock_ts: lock, end_ts: lock + 10 });
  const one = [m(1003)];
  assert.equal(view(one, "BTC", 1000, 10).next, null);
  assert.equal(view(one, "BTC", 1000, 10).closing.market, "m-1003");
  assert.equal(view(one, "BTC", 1003, 10).closing, null);
  assert.equal(view([m(1030)], "BTC", 1000, 10).closing, null);
});
