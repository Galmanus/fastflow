import { useEffect, useMemo, useState } from "react";
import { node, boot, probe, practiceReason } from "./node.js";
import { useNow, now } from "./clock.js";
import { isActive, somebody } from "./active.js";
import { view, ASSETS, assetOf, isRound } from "./market.js";
import { useWallet } from "./wallet.js";
import { useBalance, settleSending, warmUp } from "./play.js";
import { useTickets } from "./tickets.js";
import Stage from "./ui/Stage.jsx";
import Slip from "./ui/Slip.jsx";
import Dial from "./ui/Dial.jsx";
import Strip from "./ui/Strip.jsx";
import Purse from "./ui/Purse.jsx";
import Moments from "./ui/Moments.jsx";
import YourCalls from "./ui/YourCalls.jsx";
import Sections from "./ui/Sections.jsx";

const PRACTICE = {
  forced: "Practice mode. These rounds run on a simulated price and nothing here touches Solana.",
  offline: "Practice mode. The game server is not answering, so these rounds run on a simulated price. Nothing here touches Solana.",
  engine: "Practice mode. The on-chain rounds are being switched on. Until then these rounds run on a simulated price.",
};

// The whole game, in the order it happens.
const STEPS = ["Pick Up or Down", "Watch the round", "Right? You split the pot"];

// ?embed=1: the round alone, for a frame inside somebody else's page.
const EMBED = new URLSearchParams(location.search).get("embed") === "1";
if (EMBED) document.documentElement.classList.add("embed");

const span = (secs) => (secs % 60 === 0 ? (secs === 60 ? "one minute" : `${secs / 60} minutes`) : `${secs} seconds`);

export default function App() {
  const [mode, setMode] = useState("loading");
  const [markets, setMarkets] = useState(null);
  const [asset, setAsset] = useState("SOL");
  const wallet = useWallet();
  const balance = useBalance(wallet);
  const tickets = useTickets();
  const t = useNow(1000);

  useEffect(() => {
    boot().then((m) => {
      setMode(m);
      // Wallet and picks are read again now that the page knows which mode it is in.
      dispatchEvent(new Event("sealed-wallet"));
      dispatchEvent(new Event("sealed-tickets"));
    });
  }, []);

  useEffect(() => {
    if (mode === "loading") return;
    let alive = true;
    const poll = () => {
      if (document.hidden) return;
      node
        .markets()
        // Stamped with when they were read, so nothing is concluded from an old answer.
        .then((m) => alive && setMarkets(Array.isArray(m) ? m.map((x) => ({ ...x, seen: now() })) : m))
        .catch(() => {});
    };
    poll();
    const iv = setInterval(poll, 3000);
    const hv = setInterval(() => node.health().catch(() => {}), 60000);
    document.addEventListener("visibilitychange", poll);
    addEventListener("sealed-here", poll); // the first touch asks for a round at once
    return () => {
      alive = false;
      clearInterval(iv);
      clearInterval(hv);
      document.removeEventListener("visibilitychange", poll);
      removeEventListener("sealed-here", poll);
    };
  }, [mode]);

  // A new visitor's play wallet and play dollars are made ready at the first touch, so the
  // first pick takes a second or two instead of waiting on the setup.
  useEffect(() => {
    if (mode !== "live") return;
    if (somebody()) return void warmUp();
    addEventListener("sealed-here", warmUp, { once: true });
    return () => removeEventListener("sealed-here", warmUp);
  }, [mode]);

  // Picks a closed tab or a dropped connection left half-sent: find out what became of them.
  useEffect(() => {
    if (mode !== "live") return;
    const settle = () => settleSending().catch(() => {});
    settle();
    addEventListener("online", settle);
    return () => removeEventListener("online", settle);
  }, [mode]);

  // In practice because the node ran no rounds: offer the real thing the moment it is on.
  const [real, setReal] = useState(false);
  useEffect(() => {
    if (mode !== "practice") return;
    const iv = setInterval(() => probe().then((on) => on && setReal(true)), 20000);
    return () => clearInterval(iv);
  }, [mode]);

  const assets = Object.keys(ASSETS).filter((a) => (markets || []).some((m) => isRound(m) && assetOf(m) === a));
  const a = assets.includes(asset) ? asset : assets[0] || "SOL";
  const rounds = useMemo(() => view(markets, a, t), [markets, a, t]);
  const { playing, next, finishing, past } = rounds;
  const length = span((playing || next || past[0])?.round_secs || 300);
  // Rounds open on demand. With none coming up, say whether one is on its way or the page went quiet.
  const idle =
    mode !== "live" || next
      ? null
      : isActive()
        ? "Setting up the next round. This takes a few seconds."
        : "Rounds pause when nobody is playing. Tap anywhere to start one.";

  // Where the player is in the game: picking, watching, or being paid.
  const mine = (m) => !!m && tickets.some((x) => x.market === m.market && x.state !== "sending");
  const tense = mine(playing);
  // Step three lasts until the pot of the player's last round has been split, and a little longer.
  const settling = mine(past[0]) && t < (past[0].reveal_end_ts || past[0].end_ts) + 30;
  const step = mine(finishing) || settling ? 3 : tense || mine(next) ? 2 : 1;

  return (
    <>
      <nav className="nav">
        <div className="wrap nav__in">
          <a className="nav__mark" href="#top">
            <i className="coin" aria-hidden="true" />
            Sealed
          </a>
          {!EMBED && (
            <ol className="how" aria-label="How to play">
              {STEPS.map((s, i) => (
                <li key={s} className={i + 1 === step ? "is-on" : i + 1 < step ? "is-done" : ""} aria-current={i + 1 === step ? "step" : undefined}>
                  <b>{i + 1}</b>
                  {s}
                </li>
              ))}
            </ol>
          )}
          <Purse wallet={wallet} balance={balance} live={mode === "live"} />
        </div>
      </nav>

      <main id="top">
        <div className={`wrap${mode === "practice" ? " wrap--practice" : ""}`}>
          {mode === "practice" && (
            <p className="practice">
              {real ? (
                <>
                  The on-chain rounds are on.{" "}
                  <button className="link" onClick={() => location.reload()}>
                    Play them on Solana's test network
                  </button>
                </>
              ) : (
                PRACTICE[practiceReason()]
              )}
            </p>
          )}
          <div className="board">
            <Stage asset={a} assets={assets} onAsset={setAsset} rounds={rounds} idle={idle} />
            <Dial
              until={next ? next.lock_ts : playing ? playing.end_ts : null}
              total={(next || playing)?.round_secs}
              label={next ? "left to pick" : playing ? "to the finish" : "no round"}
              tense={tense}
            />
            <Slip asset={a} next={next} length={length} wallet={wallet} balance={balance} idle={idle} />
          </div>
          {!EMBED && <Strip past={past} t={t} />}
        </div>

        <div className="sheet">
          <div className="wrap">
            <YourCalls markets={markets} />
            {EMBED ? (
              <p className="embed__by">
                A sealed market: every pick stays hidden until the round ends, and winners are paid on their own.{" "}
                <a className="link" href={location.origin} target="_blank" rel="noreferrer">
                  How Sealed works
                </a>
              </p>
            ) : (
              <Sections asset={a} length={length} />
            )}
          </div>
        </div>
      </main>

      {!EMBED && (
        <footer className="foot">
          <div className="wrap">
            <p>
              Sealed runs on Solana's test network with play money. Prices come from CoinGecko. Results and payouts are signed with
              FN-DSA-512 (Falcon) and checked by the Solana program. <a href="/build.html">Put a sealed market in your app</a>
            </p>
          </div>
        </footer>
      )}

      <Moments markets={markets} />
    </>
  );
}
