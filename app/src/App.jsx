import { useCallback, useEffect, useState } from "react";
import { node, nodeUrl, MOCK } from "./node.js";
import { load } from "./tickets.js";
import Hero from "./ui/Hero.jsx";
import BetSheet from "./ui/BetSheet.jsx";
import YourBets from "./ui/YourBets.jsx";
import PastHours from "./ui/PastHours.jsx";
import { CopyBot, PostQuantum } from "./ui/Evidence.jsx";
import HowItWorks from "./ui/HowItWorks.jsx";
import SealedWall from "./ui/SealedWall.jsx";
import Hidden from "./ui/Hidden.jsx";
import WinToast from "./ui/WinToast.jsx";
import { connect, disconnect, useWallet } from "./wallet.js";
import { short, assetOf, ASSETS } from "./market.js";

// The market the recorded bet was sealed into (devnet, 7 Dec 2026), for the replay.
const RECORDED = { market: "11111111111111111111111111111111", question: "The whale's bet in the copy-bot run" };

export default function App() {
  const [markets, setMarkets] = useState(null);
  const [status, setStatus] = useState("loading");
  const [betting, setBetting] = useState(null);
  const [tick, setTick] = useState(0);
  const wallet = useWallet();
  const [asset, setAsset] = useState("SOL");

  const poll = useCallback(async () => {
    try {
      if (!MOCK && !(await nodeUrl())) throw new Error("no node");
      setMarkets(await node.markets());
      setStatus("live");
    } catch {
      setStatus("offline");
    }
  }, []);

  useEffect(() => {
    poll();
    const t = setInterval(poll, 10000);
    return () => clearInterval(t);
  }, [poll]);

  const now = Date.now() / 1000;
  // The soonest-closing open market of each asset.
  const open = (markets || []).filter((m) => m.phase === "open" && m.close_ts > now).sort((a, b) => a.close_ts - b.close_ts);
  const byAsset = {};
  for (const m of open) byAsset[assetOf(m)] ||= m;
  const assets = Object.keys(ASSETS).filter((a) => byAsset[a]);
  const current = byAsset[asset] || open[0] || null;
  const mine = load().length > 0;

  return (
    <>
      <nav className="nav">
        <div className="nav__in">
          <a className="nav__mark" href="#top">
            Sealed
          </a>
          <div className="nav__links">
            {mine && <a href="#your-bets">Your bets</a>}
            <a href="#how">How it works</a>
            <a href="#copy-bots">Why sealed</a>
            <span className={`net net--${status}`}>{status === "live" ? "Live" : status === "offline" ? "Offline" : ""}</span>
            {wallet ? (
              <button className="wallet" onClick={disconnect} title="Disconnect">
                {short(wallet.address)}
              </button>
            ) : (
              <button className="wallet wallet--connect" onClick={() => connect().catch(() => {})}>
                Connect Solflare
              </button>
            )}
          </div>
        </div>
      </nav>

      <WinToast />
      <main id="top">
        <Hero
          market={current}
          status={status}
          onSeal={(side, mode) => setBetting({ market: current, side, mode })}
          onReplay={() => setBetting({ market: RECORDED, side: "yes", replay: true })}
          assets={assets}
          asset={current ? assetOf(current) : asset}
          onAsset={setAsset}
        />
        <YourBets markets={markets} tick={tick} />
        <SealedWall market={current} key={tick} />
        <HowItWorks />
        <CopyBot />
        <Hidden />
        <PostQuantum />
        <PastHours markets={markets} />
      </main>

      <footer className="foot">
        <div className="wrap">
          <p>
            Sealed runs on Solana's test network with play money. Prices from CoinGecko. Sealed bets carry only a
            commitment; payouts and results are signed with FN-DSA-512 (Falcon), pre-FIPS 206 implementation, and
            verified by the Solana program. Untraceable bets go through the Vineland privacy layer with a STARK proof
            verified on Solana.
          </p>
          <p>
            New in this hackathon: the market program, Falcon signatures for bettors and the oracle, one-transaction
            sealed bets, hourly markets and the copy-bot run.
          </p>
        </div>
      </footer>

      {betting && (
        <BetSheet
          market={betting.market}
          side={betting.side}
          mode={betting.mode}
          replay={betting.replay}
          onClose={() => {
            setBetting(null);
            setTick((x) => x + 1);
          }}
          onSealed={() => {
            setTick((x) => x + 1);
            poll();
          }}
        />
      )}
    </>
  );
}
