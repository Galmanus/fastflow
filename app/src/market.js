// Reading a market for people: the oracle writes questions like
// "Will SOL/USD (CoinGecko) be above $59.63 at 21:00 BRT on Dec 7, 2026?".
// The headline shows the same question in the viewer's own clock.
import { b58decode } from "./chain.js";

export const hex = (bytes) => [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
export const pubkeyHex = (pk) => hex(b58decode(pk));

export function resolvesAt(m) {
  // The oracle closes each market at the top of the hour and reads the price
  // right then (client/src/bin/vsm.rs next_close, oracle_tick).
  return m.close_ts;
}

export const ASSETS = { SOL: "Solana", BTC: "Bitcoin", ETH: "Ethereum" };

export function assetOf(m) {
  return m.asset || (m.question.match(/Will (\w+)\/USD/) || [])[1] || "SOL";
}

export const usd = (v) => v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });

export function headline(m) {
  const price = m.price_open ?? Number((m.question.match(/\$([\d.]+)/) || [])[1]);
  if (!price) return m.question;
  const at = new Date(resolvesAt(m) * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return `Will ${assetOf(m)} be above $${usd(price)} at ${at}?`;
}

export function clock(secs) {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

export const dollars = (units) =>
  (Number(units) / 1e6).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });

export const short = (s, n = 4) => (s && s.length > n * 2 + 1 ? `${s.slice(0, n)}…${s.slice(-n)}` : s || "");

export const tx = (sig) => `https://explorer.solana.com/tx/${sig}?cluster=devnet`;
export const addr = (a) => `https://explorer.solana.com/address/${a}?cluster=devnet`;
