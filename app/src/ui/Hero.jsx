import { useEffect, useState } from "react";
import { clock, dollars, headline } from "../market.js";

function useNow() {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(t);
  }, []);
  return now;
}

export default function Hero({ market, status, onSeal, onReplay }) {
  const now = useNow();
  const [side, setSide] = useState(null);

  if (!market) {
    return (
      <section className="hero">
        <p className="hero__clock">{status === "offline" ? "Betting is paused" : "Finding this hour's market"}</p>
        <h1 className="hero__q">Bet without showing who you are, or which side you took.</h1>
        <p className="hero__lede">
          {status === "offline"
            ? "The relay that places sealed bets is offline right now. Everything below is from real runs on Solana devnet."
            : "One market every hour. Nobody sees who bets or which side until the hour ends."}
        </p>
        {status === "offline" && (
          <button className="cta" onClick={onReplay}>
            Watch a recorded bet
          </button>
        )}
      </section>
    );
  }

  const left = market.close_ts - now;
  const closed = left <= 0;
  return (
    <section className="hero">
      <p className="hero__clock">
        {closed ? "Betting closed for this hour" : <>Closes in <span className="num">{clock(left)}</span></>}
      </p>
      <h1 className="hero__q">{headline(market)}</h1>
      <p className="hero__lede">Nobody sees who bets or which side until the hour ends. Not other traders, not copy bots, not us.</p>

      <div className="choice" role="radiogroup" aria-label="Your side">
        {["yes", "no"].map((s) => (
          <button
            key={s}
            role="radio"
            aria-checked={side === s}
            className={`choice__opt${side === s ? " is-on" : ""}`}
            disabled={closed}
            onClick={() => setSide(s)}
          >
            {s === "yes" ? "Yes" : "No"}
          </button>
        ))}
      </div>
      <button className="cta" disabled={!side || closed} onClick={() => onSeal(side)}>
        Seal my bet
      </button>
      <p className="hero__fine">
        One ticket is <span className="num">{dollars(market.ticket_amount)}</span> test dollars on Solana devnet.
      </p>

      <dl className="facts">
        <div>
          <dt>Sealed bets</dt>
          <dd className="num">{market.sealed_count}</dd>
        </div>
        <div>
          <dt>In the pot</dt>
          <dd className="num">{dollars(market.pot)}</dd>
        </div>
        <div>
          <dt>Yes or No so far</dt>
          <dd>Sealed</dd>
        </div>
      </dl>
    </section>
  );
}
