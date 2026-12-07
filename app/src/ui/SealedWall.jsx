import { useEffect, useState } from "react";
import { node } from "../node.js";
import { short, tx } from "../market.js";

function ago(ts, now) {
  if (!ts) return "";
  const s = Math.max(0, Math.floor(now - ts));
  if (s < 60) return `${s}s ago`;
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  return `${Math.floor(s / 3600)}h ago`;
}

// Every bet of this hour exactly as anyone on Solana sees it: a sealed hash.
export default function SealedWall({ market }) {
  const [tickets, setTickets] = useState([]);
  const [now, setNow] = useState(() => Date.now() / 1000);

  useEffect(() => {
    if (!market) return;
    let alive = true;
    const load = () =>
      node
        .tickets(market.market)
        .then((t) => alive && setTickets(t))
        .catch(() => {});
    load();
    const iv = setInterval(load, 5000);
    const clk = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => {
      alive = false;
      clearInterval(iv);
      clearInterval(clk);
    };
  }, [market?.market]);

  if (!market) return null;
  return (
    <section className="band band--grey" id="wall">
      <div className="wrap">
        <h2 className="head">This hour, as Solana sees it.</h2>
        <p className="sub">
          Every bet placed so far. Each one is a sealed fingerprint: no side, no owner. When the hour ends, only winners
          open theirs.
        </p>
        {tickets.length ? (
          <ul className="wall">
            {tickets.map((t) => (
              <li key={t.commitment} className={`seal-chip seal-chip--${t.state}`}>
                <span className="seal-chip__disc" aria-hidden="true" style={{ "--h": (parseInt(t.commitment.slice(0, 4), 16) / 65536) * 360 }}>
                  <svg viewBox="0 0 24 24" width="14" height="14">
                    <rect x="6" y="11" width="12" height="9" rx="2" />
                    <path d="M8.5 11V8.5a3.5 3.5 0 0 1 7 0V11" />
                  </svg>
                </span>
                <span className="seal-chip__hash num">{short(t.commitment, 6)}</span>
                <span className="seal-chip__side">{t.side ? (t.side === "yes" ? "Yes" : "No") : "Sealed"}</span>
                <span className="seal-chip__when num">
                  {t.signature ? (
                    <a href={tx(t.signature)} target="_blank" rel="noreferrer">
                      {ago(t.ts, now)}
                    </a>
                  ) : (
                    ago(t.ts, now)
                  )}
                </span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="wall__empty">No bets yet this hour. Be the first.</p>
        )}
      </div>
    </section>
  );
}
