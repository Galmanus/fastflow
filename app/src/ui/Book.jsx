import { useEffect, useState } from "react";
import { node } from "../node.js";
import { money, short, sideName, onChain, tx } from "../market.js";
import { Arrow, Seal } from "./icons.jsx";

const ROWS = 4;

// The book of the round taking positions. An open market's book shows a side and a price
// on every line; this one shows what Solana holds: that a position exists, what it cost,
// and a seal. A side appears only on the trader's own lines, read from this device.
export default function Book({ round, mine, cost }) {
  const [list, setList] = useState(null);
  const landed = mine.filter((x) => x.state !== "sending").length;
  useEffect(() => {
    let alive = true;
    // Each read costs the node a scan on Solana: not while the tab is hidden, and not too often.
    const pull = () =>
      document.hidden ||
      node
        .tickets(round.market)
        .then((l) => alive && setList(l))
        .catch(() => {});
    pull();
    const iv = setInterval(pull, 5000);
    return () => {
      alive = false;
      clearInterval(iv);
    };
  }, [round.market, landed]);
  useEffect(() => setList(null), [round.market]);

  const own = Object.fromEntries(mine.map((t) => [t.commitment, t]));
  // The trader's own positions are on this device before the node's list has caught up
  // with them, and they lead the book: they are the lines with something to read.
  const seen = new Set((list || []).map((c) => c.commitment));
  const fresh = mine.filter((t) => t.state !== "sending" && !seen.has(t.commitment)).map((t) => ({ commitment: t.commitment, ts: t.created || 0, signature: t.bet_tx, house: false }));
  const all = [...(list || []), ...fresh].sort((a, b) => !!own[b.commitment] - !!own[a.commitment] || b.ts - a.ts);
  const n = Math.max(all.length, round.sealed_count || 0);
  return (
    <div className="book">
      <p className="book__head">
        <strong>Sealed book</strong>
        <span>
          {n} {n === 1 ? "position" : "positions"}, no side on any
        </span>
      </p>
      {all.length > 0 && (
        <ol>
          {all.slice(0, ROWS).map((c) => {
            const me = own[c.commitment];
            const Hash = onChain(c.signature) ? "a" : "span";
            const link = onChain(c.signature) ? { href: tx(c.signature), target: "_blank", rel: "noreferrer", title: "This position on Solana" } : {};
            return (
              <li key={c.commitment} className={me ? "is-mine" : ""}>
                <Hash className="book__seal" {...link}>
                  <Seal />
                  {short(c.commitment, 4)}
                </Hash>
                <span className="book__who">{me ? "you" : c.house ? "maker" : "trader"}</span>
                <span className="book__size">${money(cost)}</span>
                {me ? (
                  <span className={`book__side book__side--${me.side}`}>
                    <Arrow side={me.side} />
                    {sideName(me.side)}
                  </span>
                ) : (
                  <span className="book__side">sealed</span>
                )}
              </li>
            );
          })}
        </ol>
      )}
      {all.length > ROWS && <p className="book__more">and {all.length - ROWS} more, every one sealed</p>}
    </div>
  );
}
