import { headline, tx } from "../market.js";

export default function PastHours({ markets }) {
  const past = (markets || []).filter((m) => m.outcome);
  if (!past.length) return null;
  return (
    <section className="band" id="past">
      <div className="wrap">
        <h2 className="head">Past hours</h2>
        <ul className="past">
          {past.slice(0, 8).map((m) => (
            <li key={m.market}>
              <p className="past__q">{headline(m)}</p>
              <p className="past__a">
                <strong>{m.outcome === "yes" ? "Yes" : "No"}</strong>
                {m.price_close != null && <span className="num">SOL was ${m.price_close.toFixed(2)}</span>}
                <span className="num">{m.sealed_count} sealed</span>
                {m.resolve_sig && (
                  <a href={tx(m.resolve_sig)} target="_blank" rel="noreferrer">
                    Signed result
                  </a>
                )}
              </p>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
