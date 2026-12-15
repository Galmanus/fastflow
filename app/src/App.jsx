import { useEffect, useMemo, useRef, useState } from "react";
import { node, boot, probe, practiceReason } from "./node.js";
import { useNow, now } from "./clock.js";
import { isActive, somebody } from "./active.js";
import { view, ASSETS, assetOf, isRound, span, whole, tiersFor } from "./market.js";
import { useWallet, arriving } from "./wallet.js";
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
import { Mark } from "./ui/icons.jsx";
import { Learn } from "./ui/Tutorial.jsx";

const PRACTICE = {
  forced: "Practice mode. These rounds run on a simulated price and nothing here touches Solana.",
  offline: "Practice mode. The fastflow node is not answering, so these rounds run on a simulated price. Nothing here touches Solana.",
  engine: "Practice mode. The on-chain rounds are being switched on. Until then these rounds run on a simulated price.",
};

// The whole game, in the order it happens.
const STEPS = ["Buy or Sell", "The round runs", "The correct side is paid"];

// The market this browser was last on.
const CHOICE = "sealed-market";
// An invite link names its market: ?m=BTC-10.
const invited = () => {
  const m = /^([A-Z]{3,5})-(\d{1,5})$/.exec(new URLSearchParams(location.search).get("m") || "");
  return m && ASSETS[m[1]] ? { asset: m[1], secs: Number(m[2]) } : null;
};
const remembered = () => {
  const link = invited();
  if (link) return link;
  try {
    return JSON.parse(localStorage.getItem(CHOICE)) || {};
  } catch {
    return {};
  }
};

// ?embed=1: the round alone, for a frame inside somebody else's page.
const EMBED = new URLSearchParams(location.search).get("embed") === "1";
if (EMBED) document.documentElement.classList.add("embed");

export default function App() {
  const [mode, setMode] = useState("loading");
  const [markets, setMarkets] = useState(null);
  const [asset, setAsset] = useState(() => remembered().asset || "SOL");
  const [secs, setSecs] = useState(() => remembered().secs || null); // the round length chosen, null for the engine's own
  const [engine, setEngine] = useState(null); // what the engine runs: { tiers, assets, default_secs }; null until it has said
  const [rested, setRested] = useState(null); // the market the choice has rested on, "BTC:10"
  const wallet = useWallet();
  const balance = useBalance(wallet);
  const tickets = useTickets();
  const t = useNow(1000);
  const want = useRef({ asset: null, secs: null, ask: false });
  const again = useRef(null); // reads the rounds now
  const [quick, setQuick] = useState(false);

  useEffect(() => {
    boot().then((m) => {
      setMode(m);
      // Wallet and positions are read again now that the page knows which mode it is in.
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
        .markets(want.current.asset, want.current.secs, want.current.ask)
        // Stamped with when they were read, so nothing is concluded from an old answer.
        .then((m) => alive && setMarkets(Array.isArray(m) ? m.map((x) => whole({ ...x, seen: now() }, now())) : m))
        .catch(() => {});
    };
    poll();
    again.current = poll;
    // A round of seconds is over before a three-second poll has seen it start.
    const iv = setInterval(poll, quick ? 1200 : 3000);
    const health = () =>
      node
        .health()
        .then((h) => alive && setEngine(h.rounds || {}))
        .catch(() => {});
    health();
    const hv = setInterval(health, 60000);
    document.addEventListener("visibilitychange", poll);
    addEventListener("sealed-here", poll); // the first touch asks for a round at once
    return () => {
      alive = false;
      clearInterval(iv);
      clearInterval(hv);
      document.removeEventListener("visibilitychange", poll);
      removeEventListener("sealed-here", poll);
    };
  }, [mode, quick]);

  // A new visitor's browser wallet and test dollars are made ready at the first touch, so the
  // first position takes a second or two instead of waiting on the setup.
  useEffect(() => {
    if (mode !== "live") return;
    // sent here from Phantom's or Solflare's own browser: that wallet is the one to set up
    if (arriving()) return;
    if (somebody()) return void warmUp();
    addEventListener("sealed-here", warmUp, { once: true });
    return () => removeEventListener("sealed-here", warmUp);
  }, [mode]);

  // Positions a closed tab or a dropped connection left half-sent: find out what became of them.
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

  // The markets on offer: what the engine says it runs, else what its rounds show.
  const listed = (markets || []).filter(isRound);
  const assets = Object.keys(ASSETS).filter((x) => (engine?.assets ? engine.assets.includes(x) : listed.some((m) => assetOf(m) === x)));
  const a = assets.includes(asset) ? asset : assets[0] || "SOL";
  const tiers = tiersFor(a, (engine?.tiers?.length ? engine.tiers : [...new Set(listed.map((m) => Number(m.round_secs)))]).slice().sort((x, y) => x - y));
  const len = tiers.includes(secs) ? secs : tiers.includes(engine?.default_secs) ? engine.default_secs : tiers[0] || null;
  // The market asked of the engine is the one on screen, once the choice has rested there:
  // every market asked for is opened and seeded on Solana, so flicking through the tabs asks
  // for none. An engine without tiers runs one market and is simply asked.
  const tiered = !!engine?.tiers?.length;
  want.current = { asset: tiered ? a : null, secs: tiered ? len : null, ask: mode !== "live" || (!!engine && (!tiered || rested === `${a}:${len}`)) };
  useEffect(() => {
    if (!tiered || !len) return;
    const id = setTimeout(
      () => {
        setRested(`${a}:${len}`);
        try {
          localStorage.setItem(CHOICE, JSON.stringify({ asset: a, secs: len }));
        } catch {}
        setTimeout(() => again.current?.(), 0);
      },
      rested ? 900 : 0,
    );
    return () => clearTimeout(id);
  }, [tiered, a, len]);
  useEffect(() => setQuick(!!len && len < 60), [len]);
  const rounds = useMemo(() => view(markets, a, t, len), [markets, a, t, len]);
  const { playing, next, finishing, past, closing } = rounds;
  const length = span(len || (playing || next || past[0])?.round_secs || 300);
  // Rounds open on demand. With none coming up, say whether one is on its way or the page went quiet.
  const idle =
    mode !== "live" || next
      ? null
      : closing
        ? "This round is locked and about to start."
        : isActive()
        ? "Setting up the next round. This takes a few seconds."
        : "Markets pause when nobody is here. Tap anywhere to open one.";

  // Where the player is in the game: picking, watching, or being paid.
  const mine = (m) => !!m && tickets.some((x) => x.market === m.market && x.state !== "sending");
  const tense = mine(playing);
  // Step three lasts until the pool of the player's last round has been split, and a little longer.
  const settling = mine(past[0]) && t < (past[0].reveal_end_ts || past[0].end_ts) + 30;
  const step = mine(finishing) || settling ? 3 : tense || mine(next) ? 2 : 1;

  return (
    <>
      <nav className="nav">
        <div className="wrap nav__in">
          <a className="nav__mark" href={EMBED ? "#top" : "/"} aria-label="fastflow, home">
            <Mark />
            <b className="nav__name">
              <span>fastflow</span>
              <small>Instant prediction exchange. Post-quantum signed.</small>
            </b>
          </a>
          {!EMBED && (
            <ol className="how" aria-label="How it works">
              {STEPS.map((s, i) => (
                <li key={s} className={i + 1 === step ? "is-on" : i + 1 < step ? "is-done" : ""} aria-current={i + 1 === step ? "step" : undefined}>
                  <b>{i + 1}</b>
                  {s}
                </li>
              ))}
            </ol>
          )}
          {!EMBED && <Learn />}
          <Purse wallet={wallet} balance={balance} live={mode === "live"} embed={EMBED} />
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
                    Trade them on Solana's test network
                  </button>
                </>
              ) : (
                PRACTICE[practiceReason()]
              )}
            </p>
          )}
          <div className="board">
            <Stage
              asset={a}
              assets={assets}
              onAsset={setAsset}
              tiers={tiers}
              secs={len}
              quick={quick}
              onSecs={setSecs}
              rounds={rounds}
              idle={idle}
            />
            <Dial
              until={next ? next.lock_ts : closing ? closing.lock_ts : playing ? playing.end_ts : null}
              total={(next || closing || playing)?.round_secs}
              label={next ? "left to order" : closing ? "until it starts" : playing ? "to the finish" : "no round"}
              tense={tense}
            />
            <Slip asset={a} next={next} length={length} wallet={wallet} balance={balance} idle={idle} />
          </div>
          {!EMBED && <Strip past={past} t={t} markets={markets} />}
        </div>

        <div className="sheet">
          <div className="wrap">
            <YourCalls markets={markets} />
            {EMBED ? (
              <p className="embed__by">
                An instant prediction exchange: every order stays sealed until the round settles, and the correct side is paid on its own.{" "}
                <a className="link" href={location.origin} target="_blank" rel="noreferrer">
                  How fastflow works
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
              fastflow runs on Solana's test network with test money. Prices come from Binance one-second candles for rounds under five minutes and from
              CoinGecko for longer ones. Results and payouts are signed with
              FN-DSA-512 (Falcon) and checked by the Solana program. <a href="/build.html">Put a sealed market in your app</a>
            </p>
          </div>
        </footer>
      )}

      <Moments markets={markets} />
    </>
  );
}
