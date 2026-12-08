import { useTickets } from "../tickets.js";
import { hhmm, money, paid, times, sideName, onChain, tx } from "../market.js";
import { Arrow } from "./icons.jsx";

// The rounds that just finished, newest first: who won and what a winning call was paid.
export default function Strip({ past, t }) {
  const tickets = useTickets();
  const shown = past.slice(0, 9);
  return (
    <section className="strip" aria-label="Settled rounds">
      <h2 className="strip__title">Settled</h2>
      {shown.length === 0 ? (
        <p className="strip__empty">Settled rounds line up here.</p>
      ) : (
        <ol>
          {shown.map((m) => {
            const p = paid(m, t);
            const mine = tickets.filter((x) => x.market === m.market && x.state !== "sending");
            const won = mine.filter((x) => x.side === m.outcome).length;
            const pay =
              m.stage === "void"
                ? "called off"
                : p
                  ? `paid ${times(p.x)}`
                  : t < m.reveal_end_ts
                    ? "opening positions"
                    : "nobody on it";
            const Tile = onChain(m.resolve_sig) ? "a" : "div";
            const link = onChain(m.resolve_sig) ? { href: tx(m.resolve_sig), target: "_blank", rel: "noreferrer", title: "The signed result on Solana" } : {};
            return (
              <li key={m.market}>
                <Tile className={`tile tile--${m.outcome || "void"}`} {...link}>
                  <span className="tile__disc">{m.outcome ? <Arrow side={m.outcome} /> : null}</span>
                  <span className="tile__main">
                    <strong>{m.outcome ? (m.outcome === "yes" ? "Higher" : "Lower") : "No result"}</strong>
                    <time>{hhmm(m.end_ts)}</time>
                  </span>
                  <span className="tile__pay">{pay}</span>
                  {mine.length > 0 && m.outcome && (
                    <span className={`tile__you tile__you--${won ? "won" : "lost"}`}>
                      {won ? (p ? `You +$${money(p.share * won)}` : "Paid") : "Expired"}
                    </span>
                  )}
                </Tile>
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}
