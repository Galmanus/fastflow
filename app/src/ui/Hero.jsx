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
  const [untraceable, setUntraceable] = useState(false);

  if (!market) {
    return (
      <section className="hero arena">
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
    <section className="hero arena">
      <AssetTabs assets={assets} value={asset} onChange={onAsset} />
      <p className="hero__clock">
        {closed ? "This hour is closed" : <>Closes in <span className="num">{clock(left)}</span></>}
      </p>
      <h1 className="hero__q">{headline(market)}</h1>
      {market.price_open != null && <PriceChart market={market} />}

      <div className="bet2" aria-label="Place a sealed bet">
        <button className="bet2__btn bet2__btn--yes" disabled={closed} onClick={() => onSeal("yes", untraceable ? "max" : "fast")}>
          <span className="bet2__arrow" aria-hidden="true">↑</span>
          <span className="bet2__label">Yes, higher</span>
          <span className="bet2__sub">One tap. Sealed in seconds.</span>
        </button>
        <button className="bet2__btn bet2__btn--no" disabled={closed} onClick={() => onSeal("no", untraceable ? "max" : "fast")}>
          <span className="bet2__arrow" aria-hidden="true">↓</span>
          <span className="bet2__label">No, not higher</span>
          <span className="bet2__sub">One tap. Sealed in seconds.</span>
        </button>
      </div>
      <label className="untrace">
        <input type="checkbox" checked={untraceable} onChange={(e) => setUntraceable(e.target.checked)} disabled={closed} />
        <span>
          Also hide my wallet <span className="untrace__time">({MODES.max.time.toLowerCase()}, adds a STARK proof)</span>
        </span>
      </label>
      <p className="hero__fine">
        Your bet stays private until the hour ends: nobody can see it, copy it or trade against it.{" "}
        <span className="num">{dollars(market.ticket_amount)}</span> per bet in play money on Solana's test network. Connect a
        wallet and your winnings land in it on their own.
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
