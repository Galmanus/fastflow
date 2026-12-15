// Reading rounds for people.
import { b58decode } from "./chain.js";

export const hex = (bytes) => [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
export const pubkeyHex = (pk) => hex(b58decode(pk));

// dp: the decimals that still mean something over a five-minute round.
export const ASSETS = {
  SOL: { name: "Solana", dp: 4 },
  BTC: { name: "Bitcoin", dp: 2 },
  ETH: { name: "Ethereum", dp: 2 },
  // The long tail: Solana tokens only CoinGecko prices to every digit, so they run the
  // rounds CoinGecko settles (five minutes and longer), never the one-second candles.
  BONK: { name: "Bonk", dp: 10, longTail: true },
  WIF: { name: "dogwifhat", dp: 5, longTail: true },
  JUP: { name: "Jupiter", dp: 5, longTail: true },
};

/** The round lengths an asset runs: a long-tail token only those CoinGecko settles. */
export const tiersFor = (asset, tiers) => (ASSETS[asset]?.longTail ? tiers.filter((s) => s >= 300) : tiers);

export const assetOf = (m) => m.asset || (m.question?.match(/Will (\w+)\/USD/) || [])[1] || "SOL";

export const usd = (v, asset = "SOL") => {
  const dp = ASSETS[asset]?.dp ?? 2;
  return v.toLocaleString("en-US", { minimumFractionDigits: dp, maximumFractionDigits: dp });
};

/** Play dollars from the token's base units (6 decimals). */
export const money = (units) =>
  (Number(units) / 1e6).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });

export const times = (x) => `${x >= 10 ? x.toFixed(1) : x.toFixed(2)}x`;

export const hhmm = (ts) => new Date(ts * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });

/** A countdown: it reads 0:00 exactly when the time is up. */
export function clock(secs) {
  const s = Math.max(0, Math.ceil(secs));
  const m = Math.floor(s / 60);
  return `${m}:${String(s % 60).padStart(2, "0")}`;
}

export const short = (s, n = 4) => (s && s.length > n * 2 + 1 ? `${s.slice(0, n)}…${s.slice(-n)}` : s || "");
export const sideName = (side) => (side === "yes" ? "Long" : "Short");
/** How a round ended, in words: the result is a fact about the price, not a winner. */
export const closed = (side) => (side === "yes" ? "Closed higher" : "Closed lower");

// Practice rounds have no transactions to show.
export const onChain = (sig) => !!sig && sig !== "practice";
export const tx = (sig) => `https://explorer.solana.com/tx/${sig}?cluster=devnet`;
export const addr = (a) => `https://explorer.solana.com/address/${a}?cluster=devnet`;

// The node refuses a call this close to the start (client/src/bin/vsm-node.rs).
export const GUARD = 5;

export const isRound = (m) => Number(m.round_secs) > 0;

/**
 * A result is shown together with its closing price, never before it: the chain says which
 * side was paid a moment before the node has the price that decided it, and a line that ends
 * above the start under "Closed lower" reads as a wrong result. Such a round is still
 * finishing, for 20 s at most.
 */
export const whole = (m, t) => (isRound(m) && m.outcome && m.price_close == null && t - m.end_ts < 20 ? { ...m, outcome: null } : m);

/** A round length as a market tab reads it. */
export const tierName = (secs) => (secs < 60 ? `${secs} s` : secs < 3600 ? `${secs / 60} min` : `${secs / 3600} h`);
/** A round length inside a sentence. */
export const span = (secs) =>
  secs < 60 || secs % 60 ? `${secs} seconds` : secs === 60 ? "one minute" : secs === 3600 ? "one hour" : `${secs / 60} minutes`;

// The oracle settles a round only on a price dated within 90 s of the moment it is for,
// and gives up on that moment 30 s later (client/src/bin/vsm.rs). Past that, with a margin
// for the answer to reach the page, the round can no longer be settled: it is called off
// and its picks are refunded once its deadline passes.
const OFF_SECS = 150;
export const calledOff = (m, t) =>
  !!m &&
  !m.outcome &&
  t - (m.seen ?? t) < 20 && // only from an answer the node gave just now
  (m.stage === "void" || (m.price_open == null && t > m.lock_ts + OFF_SECS) || t > m.end_ts + OFF_SECS);

/**
 * The rounds of one asset, of one length when `secs` is given, at time `t` (node clock):
 *   next       takes calls now
 *   playing    started, not finished
 *   finishing  time is up, the final price is not signed yet
 *   past       has a result, newest first
 */
export function view(markets, asset, t, secs = null) {
  const mine = (markets || []).filter((m) => isRound(m) && assetOf(m) === asset && (!secs || Number(m.round_secs) === secs));
  const live = mine.filter((m) => !m.outcome && m.stage !== "void");
  const first = (list, key) => list.sort((a, b) => key(a) - key(b))[0] || null;
  return {
    next: first(live.filter((m) => m.lock_ts - t > GUARD), (m) => m.lock_ts),
    // Positions are closed and the round has not started: the last seconds before the lock.
    closing: first(live.filter((m) => m.lock_ts > t && m.lock_ts - t <= GUARD), (m) => m.lock_ts),
    playing: first(live.filter((m) => m.lock_ts <= t && t < m.end_ts), (m) => -m.lock_ts),
    finishing: first(live.filter((m) => m.end_ts <= t && t - m.end_ts < 100), (m) => -m.end_ts),
    past: mine.filter((m) => m.outcome || m.stage === "void").sort((a, b) => b.end_ts - a.end_ts),
  };
}

/**
 * What one winning call is paid: `share` in base units and `x` as a multiple of its cost.
 * Null until the winners are counted (the program fixes the share at the first payout).
 */
export function paid(m, t) {
  if (!m?.outcome || !m.winners) return null;
  if (!Number(m.share) && t < m.reveal_end_ts) return null;
  const share = Number(m.share) || Math.floor(Number(m.pot) / m.winners);
  return { share, x: share / Number(m.ticket_amount) };
}

/**
 * What `own` positions on one side are paid back in all if that side wins, as the book
 * stands: the pool is split evenly between the winning positions, and nobody can see how
 * many of the others are on that side. The house seeds `seed` on each side, so the winners
 * number at least own + seed and at most everything but the other side's seed and the
 * `other` positions this trader holds against it. Base units: [low, high].
 */
export function payRange(pool, count, seed, own, other) {
  const few = own + seed;
  const many = Math.max(few, count - seed - other);
  return [Math.floor((own * pool) / many), Math.floor((own * pool) / few)];
}

/**
 * The pool and the position count of a round as this device knows them. An order lands on
 * Solana before the next reading of the market does, so a reading is never taken for less
 * than the two house seeds plus the `own` positions this device has already sealed.
 */
export function book(m, own) {
  const seed = Number(m.seed_per_side ?? 1);
  const count = Math.max(Number(m.sealed_count), 2 * seed + own);
  const pool = Math.max(Number(m.pot), count * Number(m.ticket_amount));
  return { pool, count, seed };
}

/**
 * What this device's positions in one settled round add up to: how many were on the correct
 * side, how many of those have been paid, what has arrived, what all of them bring back and
 * what the order nets against everything it cost. Null until the pool has a share to pay.
 */
export function settled(m, mine, t) {
  const p = paid(m, t);
  if (!p) return null;
  const won = mine.filter((x) => x.side === m.outcome);
  const here = won.filter((x) => x.state === "paid").length;
  const cost = Number(m.ticket_amount) * mine.length;
  return { won: won.length, paid: here, arrived: here * p.share, back: won.length * p.share, cost, net: won.length * p.share - cost, x: p.x };
}

/** How many whole positions an amount typed in dollars fills, `cap` at most. */
export function lots(text, cost, cap) {
  const typed = String(text).replace(/[$\s]/g, "");
  // "1,000" is a thousand; "5,50" is five and a half
  const dollars = Number(/^\d{1,3}(,\d{3})+(\.\d+)?$/.test(typed) ? typed.replace(/,/g, "") : typed.replace(",", "."));
  if (!Number.isFinite(dollars) || dollars <= 0) return 0;
  // counted in cents, as the page shows money: a position shown as $0.98 is filled by typing 0.98
  return Math.max(0, Math.min(cap, Math.floor(Math.round(dollars * 100) / Math.round(cost / 1e4))));
}

/** The amounts offered at a tap: one, five and ten positions, in whole dollars. */
export const quick = (cost) => [1, 5, 10].map((n) => Math.ceil((n * Math.round(cost / 1e4)) / 100));

/**
 * What the positions held in a locked round are worth, net of what they cost, if the round
 * closed on `lead` now: [least, most]. The pool and the count are final once the book is
 * locked; how many of the others are on the paid side is not known, hence the range.
 */
export function ifClosedNow(m, held, lead) {
  const cost = Number(m.ticket_amount) * (held.yes + held.no);
  const other = lead === "yes" ? "no" : "yes";
  if (!held[lead]) return [-cost, -cost];
  const b = book(m, held.yes + held.no);
  const [lo, hi] = payRange(b.pool, b.count, b.seed, held[lead], held[other]);
  return [lo - cost, hi - cost];
}

/** Profit and loss of this device's positions over the settled rounds still on the list. */
export function pnl(tickets, markets, t) {
  const by = new Map((markets || []).map((m) => [m.market, m]));
  let net = 0;
  let settled = 0;
  let paidCount = 0;
  for (const x of tickets) {
    const m = by.get(x.market);
    if (x.state === "sending" || !m?.outcome) continue;
    const p = x.side === m.outcome ? paid(m, t) : null;
    // on the correct side and the pool still settling: neither a gain nor a loss yet
    if (x.side === m.outcome && !p) continue;
    settled++;
    net -= Number(m.ticket_amount);
    if (p) {
      net += p.share;
      paidCount++;
    }
  }
  return { net, settled, paid: paidCount };
}
