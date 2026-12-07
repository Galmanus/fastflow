import { useEffect, useState } from "react";
import { clock, dollars, headline } from "../market.js";
import { sealRun } from "../run.js";
import PriceChart from "./PriceChart.jsx";
import AssetTabs from "./AssetTabs.jsx";

function useNow() {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(t);
  }, []);
  return now;
}

export const MODES = {
  fast: { name: "Sealed", time: "Seconds", detail: "Your side is hidden. Payouts signed with Falcon." },
  max: {
    name: "Sealed and untraceable",
    time: `About ${Math.round(sealRun.secs / 60)} minutes`,
    detail: "Your side and your wallet are hidden. Adds a STARK proof.",
  },
};

export default function Hero({ market, status, onSeal, onReplay, assets = [], asset, onAsset }) {
  const now = useNow();
  const [side, setSide] = useState(null);
  const [mode, setMode] = useState("fast");

  if (!market) {
    return (
      <section className="hero">
        <h1 className="hero__q hero__q--brand">Trade the next hour of SOL. Privately.</h1>
        <p className="hero__lede">
          One question every hour: will SOL be higher? Your side stays sealed until the hour ends, so no bot, whale or
          market maker can copy you or trade against you.
        </p>
        <button className="cta" onClick={onReplay}>
          See how a bet is sealed
        </button>
        <p className="hero__fine">
          {status === "loading" ? "Checking for this hour's market." : "Live betting is offline right now. Back soon."}
        </p>
      </section>
    );
  }

  const left = market.close_ts - now;
  const closed = left <= 0;
  return (
    <section className="hero">
      <AssetTabs assets={assets} value={asset} onChange={onAsset} />
      <p className="hero__clock">
        {closed ? "This hour is closed" : <>Closes in <span className="num">{clock(left)}</span></>}
      </p>
      <h1 className="hero__q">{headline(market)}</h1>
      {market.price_open != null && <PriceChart market={market} />}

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
            {s === "yes" ? "Yes, higher" : "No, not higher"}
          </button>
        ))}
      </div>

      <div className="modes" role="radiogroup" aria-label="Privacy">
        {Object.entries(MODES).map(([k, m]) => (
          <button
            key={k}
            role="radio"
            aria-checked={mode === k}
            className={`mode${mode === k ? " is-on" : ""}`}
            disabled={closed}
            onClick={() => setMode(k)}
          >
            <span className="mode__name">{m.name}</span>
            <span className="mode__time">{m.time}</span>
            <span className="mode__detail">{m.detail}</span>
          </button>
        ))}
      </div>

      <button className="cta" disabled={!side || closed} onClick={() => onSeal(side, mode)}>
        {side ? "Place sealed bet" : "Pick Yes or No"}
      </button>
      <p className="hero__fine">
        Your bet stays private until the hour ends: nobody can see it, copy it or trade against it.{" "}
        <span className="num">{dollars(market.ticket_amount)}</span> per bet in play money on Solana's test network. No
        wallet needed.
      </p>

      <dl className="facts">
        <div>
          <dt>Bets this hour</dt>
          <dd className="num">{market.sealed_count}</dd>
        </div>
        <div>
          <dt>Prize pool</dt>
          <dd className="num">{dollars(market.pot)}</dd>
        </div>
        <div>
          <dt>Who bet what</dt>
          <dd>Sealed</dd>
        </div>
      </dl>
    </section>
  );
}
