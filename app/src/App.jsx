import { useCallback, useEffect, useState } from "react";
import { node, nodeUrl, MOCK } from "./node.js";
import { load } from "./tickets.js";
import Hero from "./ui/Hero.jsx";
import BetSheet from "./ui/BetSheet.jsx";
import YourBets from "./ui/YourBets.jsx";
import PastHours from "./ui/PastHours.jsx";
import { CopyBot, PostQuantum } from "./ui/Evidence.jsx";

// The market the recorded bet was sealed into (devnet, 7 Dec 2026), for the replay.
const RECORDED = { market: "11111111111111111111111111111111", question: "The whale's bet in the copy-bot run" };

export default function App() {
  const [markets, setMarkets] = useState(null);
  const [status, setStatus] = useState("loading");
  const [betting, setBetting] = useState(null);
  const [tick, setTick] = useState(0);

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
  const current = (markets || []).find((m) => m.phase === "open" && m.close_ts > now) || null;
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
            <a href="#copy-bots">Why sealed</a>
            <a href="#post-quantum">Falcon</a>
            <span className={`net net--${status}`}>{status === "live" ? "Devnet, live" : status === "offline" ? "Devnet, paused" : "Devnet"}</span>
          </div>
        </div>
      </nav>

      <main id="top">
        <Hero
          market={current}
          status={status}
          onSeal={(side) => setBetting({ market: current, side })}
          onReplay={() => setBetting({ market: RECORDED, side: "yes", replay: true })}
        />
        <YourBets markets={markets} tick={tick} />
        <CopyBot />
        <PostQuantum />
        <PastHours markets={markets} />
      </main>

      <footer className="foot">
        <div className="wrap">
          <p>
            Sealed runs on Solana devnet with test dollars. A bet is a withdrawal from the Vineland privacy layer,
            proven with a post-quantum STARK and verified on Solana, into a ticket that carries only a commitment.
          </p>
          <p>
            New in this hackathon: the market program, Falcon signatures for the bettor and the oracle, hourly markets
            with a signed CoinGecko price, and the copy-bot run.
          </p>
        </div>
      </footer>

      {betting && (
        <BetSheet
          market={betting.market}
          side={betting.side}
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
