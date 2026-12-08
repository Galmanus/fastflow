import test from "node:test";
import assert from "node:assert/strict";
import { payRange, view, tierName, span, lots, quick, ifClosedNow, pnl, whole, book, settled } from "./market.js";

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

test("an amount in dollars fills whole positions, never more than the cap", () => {
  assert.equal(lots("5", T, 20), 5);
  assert.equal(lots("0.98", T, 20), 1);
  assert.equal(lots("0.5", T, 20), 0);
  assert.equal(lots("5,50", T, 20), 5);
  assert.equal(lots("$10", T, 20), 10);
  assert.equal(lots("100", T, 20), 20);
  assert.equal(lots("", T, 20), 0);
  assert.equal(lots("abc", T, 20), 0);
  assert.equal(lots("-3", T, 20), 0);
});

test("what a held position is worth if the round closed now, net of its cost", () => {
  // two longs of mine and the maker's one long and one short: 4 positions, pool 4T
  const m = { pot: 4 * T, sealed_count: 4, seed_per_side: 1, ticket_amount: T };
  assert.deepEqual(ifClosedNow(m, { yes: 2, no: 0 }, "yes"), [Math.floor((2 * 4 * T) / 3) - 2 * T, Math.floor((2 * 4 * T) / 3) - 2 * T]);
  assert.deepEqual(ifClosedNow(m, { yes: 2, no: 0 }, "no"), [-2 * T, -2 * T]);
  // one more trader in the round, side unknown: a range
  const [lo, hi] = ifClosedNow({ ...m, pot: 5 * T, sealed_count: 5 }, { yes: 2, no: 0 }, "yes");
  assert.equal(lo, Math.floor((2 * 5 * T) / 4) - 2 * T);
  assert.equal(hi, Math.floor((2 * 5 * T) / 3) - 2 * T);
});

test("profit and loss over this device's settled positions", () => {
  const ms = [
    { market: "a", outcome: "yes", winners: 2, share: 2 * T, pot: 4 * T, ticket_amount: T, reveal_end_ts: 0 },
    { market: "b", outcome: "no", winners: 1, share: 3 * T, pot: 3 * T, ticket_amount: T, reveal_end_ts: 0 },
    { market: "c", ticket_amount: T },
  ];
  const mine = [
    { market: "a", side: "yes", state: "sealed" },
    { market: "b", side: "yes", state: "sealed" },
    { market: "c", side: "yes", state: "sealed" },
    { market: "a", side: "no", state: "sending" },
    { market: "gone", side: "yes", state: "sealed" },
  ];
  assert.deepEqual(pnl(mine, ms, 10), { net: 2 * T - T - T, settled: 2, paid: 1 });
});

test("a result is not shown before its closing price", () => {
  const m = { market: "a", round_secs: 10, end_ts: 1000, outcome: "no", price_close: null };
  assert.equal(whole(m, 1003).outcome, null);
  assert.equal(whole(m, 1030).outcome, "no"); // a price that never comes does not hide the result for good
  assert.equal(whole({ ...m, price_close: 46585.38 }, 1003).outcome, "no");
  assert.equal(whole({ ...m, round_secs: null }, 1003).outcome, "no");
});

test("a position of a hundred dollars: thousands typed with a comma, and quick amounts in whole lots", () => {
  const H = 100_000_000;
  assert.equal(lots("100", H, 10), 1);
  assert.equal(lots("250", H, 10), 2);
  assert.equal(lots("1000", H, 10), 10);
  assert.equal(lots("1,000", H, 10), 10);
  assert.equal(lots("$1,000.00", H, 10), 10);
  assert.equal(lots("99", H, 10), 0);
  assert.equal(lots("5,50", 980300, 20), 5); // a decimal comma still reads as one
  assert.deepEqual(quick(H), [100, 500, 1000]);
  assert.deepEqual(quick(980300), [1, 5, 10]);
});

test("a position on the correct side is not counted as a loss while the pool is still settling", () => {
  const H = 100_000_000;
  // closed higher, the winners are still opening: no share yet, the reveal window is open
  const settling = { market: "a", outcome: "yes", ticket_amount: H, pot: 12 * H, winners: 0, share: 0, reveal_end_ts: 100 };
  const mine = Array.from({ length: 10 }, () => ({ market: "a", side: "yes", state: "sealed" }));
  assert.deepEqual(pnl(mine, [settling], 50), { net: 0, settled: 0, paid: 0 });
  // once the share is known it counts, cost and all
  const done = { ...settling, winners: 11, share: Math.floor((12 * H) / 11) };
  assert.equal(pnl(mine, [done], 50).net, 10 * Math.floor((12 * H) / 11) - 10 * H);
  // the other side is a loss the moment the round closes
  assert.equal(pnl([{ market: "a", side: "no", state: "sealed" }], [settling], 50).net, -H);
});

test("an order just sealed is in the pool before the next reading of the market says so", () => {
  // read before five positions of $100 landed: the two house seeds only
  const stale = { pot: "200000000", sealed_count: 2, ticket_amount: "100000000", seed_per_side: 1 };
  const b = book(stale, 5);
  assert.deepEqual(b, { pool: 700_000_000, count: 7, seed: 1 });
  const [lo, hi] = payRange(b.pool, b.count, b.seed, 5, 0);
  // five on the correct side with the house seed: never less than what went in
  assert.equal(lo, 583_333_333);
  assert.equal(hi, 583_333_333);
  assert.ok(lo >= 500_000_000);
  // once the market is read again and a stranger's position shows, the reading is used as it is
  assert.deepEqual(book({ ...stale, pot: "800000000", sealed_count: 8 }, 5), { pool: 800_000_000, count: 8, seed: 1 });
});

test("a settled order adds up: what arrived so far, what is still to come, and the net", () => {
  const m = { market: "M", outcome: "yes", winners: 6, pot: "800000000", share: "133333333", ticket_amount: "100000000", reveal_end_ts: 100 };
  const five = (paid) => [0, 1, 2, 3, 4].map((i) => ({ market: "M", side: "yes", state: i < paid ? "paid" : "sealed" }));
  const first = settled(m, five(1), 200);
  assert.equal(first.won, 5);
  assert.equal(first.paid, 1);
  assert.equal(first.arrived, 133_333_333);
  assert.equal(first.back, 666_666_665);
  assert.equal(first.cost, 500_000_000);
  assert.equal(first.net, 166_666_665);
  assert.equal(settled(m, five(5), 200).arrived, 666_666_665);
  // both sides held: the other side's cost counts against the net
  const mixed = settled(m, [...five(5), { market: "M", side: "no", state: "sealed" }], 200);
  assert.equal(mixed.won, 5);
  assert.equal(mixed.net, 66_666_665);
  // nothing to add up before the pool has a share
  assert.equal(settled({ ...m, share: null, winners: 0 }, five(0), 50), null);
});
