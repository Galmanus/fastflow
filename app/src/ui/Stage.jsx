import { useEffect, useRef, useState } from "react";
import { node } from "../node.js";
import { now, useNow } from "../clock.js";
import { usd, clock, money, sideName, closed, calledOff, tierName, ifClosedNow } from "../market.js";
import { useTickets } from "../tickets.js";
import { sfx } from "../sfx.js";
import Arena from "./Arena.jsx";
import Chips from "./Chips.jsx";
import Digits from "./Digits.jsx";
import { Up, Down } from "./icons.jsx";

const STAMP_SECS = 9;

// The oracle's own price readings for this asset: the last quarter hour, then each new one.
function useReadings(asset, quick) {
  const [pts, setPts] = useState([]);
  useEffect(() => {
    let alive = true;
    setPts([]);
    const merge = (add) =>
      alive &&
      setPts((p) => {
        const m = new Map(p);
        for (const [ts, v] of add) m.set(ts, v);
        return [...m].sort((a, b) => a[0] - b[0]).slice(-600);
      });
    const t = Math.floor(now());
    node
      .history(asset, t - 900, t)
      .then((h) => merge(h.points || []))
      .catch(() => {});
    const tick = () =>
      node
        .price(asset)
        .then((p) => merge([[p.ts, p.usd]]))
        .catch(() => {});
    tick();
    const iv = setInterval(tick, quick ? 1000 : 4000);
    return () => {
      alive = false;
      clearInterval(iv);
    };
  }, [asset, quick]);
  return pts;
}

// The round being played, as a playing field: the start price is the line across the
// middle, Up owns the top half and Down the bottom, and the ball is the price.
export default function Stage({ asset, assets, onAsset, tiers = [], secs, onSecs, quick, rounds, idle }) {
  const { playing, finishing, next, past, closing } = rounds;
  const t = useNow(200);
  const readings = useReadings(asset, quick);
  const tickets = useTickets();

  // A round that just got its result stays on stage for a moment, stamped.
  const [stamp, setStamp] = useState(null);
  const watched = useRef(null);
  useEffect(() => {
    if (finishing) watched.current = finishing.market;
  }, [finishing?.market]);
  useEffect(() => {
    if (!watched.current) return;
    const done = past.find((m) => m.market === watched.current);
    if (done) {
      watched.current = null;
      setStamp({ market: done.market, until: now() + STAMP_SECS });
    }
  }, [past]);
  // Between two rounds the result keeps the stage until the next one starts.
  const between = !playing && !finishing && !!next;
  const stamped = (stamp && (t < stamp.until || between) && past.find((m) => m.market === stamp.market)) || null;

  const r = stamped || finishing || playing;
  const latest = readings.length ? readings[readings.length - 1][1] : null;

  // A round settled on one-second candles starts at the candle of its lock second. The
  // feed shows that candle a moment before the oracle has written the start down, and it
  // is the same number, so the line is drawn from it meanwhile.
  const early = r && r.price_open == null && r.source === "binance-1s" ? (readings.find(([ts]) => ts === r.lock_ts)?.[1] ?? null) : null;
  const start = r ? (r.price_open ?? early) : null;

  let g = null;
  if (r && start != null) {
    const L = r.lock_ts;
    const E = r.end_ts;
    const open = start;
    const from = r.open_obs_ts ?? L;
    const stop = r.close_obs_ts ?? E;
    const closed = r.price_close != null;
    // Until the oracle signs the result, nothing read after the finish is shown.
    const pts = [[from, open], ...readings.filter(([ts]) => ts > from && ts < stop)];
    if (closed) pts.push([stop, r.price_close]);
    const cur = pts[pts.length - 1][1];
    const half = Math.max(Math.max(...pts.map(([, v]) => Math.abs(v - open))) * 1.35, open * 0.0004);
    g = {
      open,
      cur,
      diff: cur - open,
      // Roughly where the ball is, to keep its tag inside the field.
      late: closed || (t - L) / (E - L) > 0.62,
      high: 0.5 - (cur - open) / (2 * half) < 0.3,
      arena: { L, E, open, pts, closed, outcome: r.outcome ?? null },
    };
  }

  const lead = r?.outcome ?? (g ? (g.diff > 0 ? "yes" : "no") : null);
  const side = !lead ? "idle" : lead === "yes" ? "up" : "down";
  const shown = g ? g.cur : latest;

  const placed = (m) => (m ? tickets.filter((x) => x.market === m.market && x.state !== "sending") : []);
  const mine = placed(r);
  const queued = placed(next).length > 0;
  let you = null;
  let mood = "";
  if (mine.length && lead) {
    const ahead = mine.filter((x) => x.side === lead).length;
    mood = ahead ? " field__you--ahead" : " field__you--behind";
    const done = r.outcome != null;
    // While the round runs the tag is money: what these positions are worth, net, if it closed now.
    const held = { yes: mine.filter((x) => x.side === "yes").length, no: mine.filter((x) => x.side === "no").length };
    const worth = !done && Number(r.pot) > 0 ? ifClosedNow(r, held, lead) : null;
    const cash = (v) => `${v < 0 ? "\u2212" : "+"}$${money(Math.abs(v))}`;
    you = worth
      ? `If it closes now: ${worth[0] === worth[1] ? cash(worth[0]) : `${cash(worth[0])} to ${cash(worth[1])}`}`
      : mine.length === 1
        ? `Your ${sideName(mine[0].side).toLowerCase()} ${done ? (ahead ? "closed in the money" : "expired") : ahead ? "is ahead" : "is behind"}`
        : `${ahead} of your ${mine.length} positions ${done ? "closed in the money" : "are ahead"}`;
  }

  // Your side taking the lead, or losing it, is heard as well as seen.
  const ahead = mine.length && lead && !r.outcome ? mine.some((x) => x.side === lead) : null;
  const heard = useRef({ market: null, ahead: null });
  useEffect(() => {
    const was = heard.current;
    if (ahead != null && was.ahead != null && was.market === r?.market && was.ahead !== ahead) (ahead ? sfx.ahead : sfx.behind)();
    heard.current = { market: r?.market ?? null, ahead };
  }, [ahead, r?.market]);
  // The last ten seconds of a round you are in.
  const tense = r === playing && mine.length > 0 && r.end_ts - t <= 10 && r.end_ts - t > 0;

  // What this round is to the person looking at it.
  const status = !r ? null : stamped ? "Finished" : finishing ? "Finishing" : mine.length ? "Your round" : "Live now";
  // A round you are not in: say so, and say where to act.
  const hint =
    !r || stamped || finishing || mine.length
      ? null
      : queued
        ? "Your round is next. It starts when this one ends."
        : "This round is locked. Trade the next one.";

  let note = null;
  if (!r)
    note = closing
      ? `Positions are locked. The round starts in ${clock(closing.lock_ts - t)}.`
      : next
        ? `The ${past.length ? "next" : "first"} round starts in ${clock(next.lock_ts - t)}.`
        : idle || "No round is running right now.";
  else if (!stamped && calledOff(r, t)) note = "No price arrived in time, so this round is called off. Every position in it is refunded.";
  else if (!stamped && finishing) note = "Time. Reading the final price.";
  else if (!stamped && start == null) note = "The round has started. Reading the starting price.";

  return (
    <section className={`stage stage--${side}${tense ? " stage--tense" : ""}`} aria-label={`${asset} round running`}>
      <header className="stage__head">
        {status && (
          <span className={`live${mine.length ? " live--yours" : ""}`}>
            {!stamped && <i aria-hidden="true" />}
            {status}
          </span>
        )}
        {assets.length > 1 ? (
          <div className="pick" role="tablist" aria-label="Asset">
            {assets.map((a) => (
              <button key={a} role="tab" aria-selected={a === asset} className={a === asset ? "is-on" : ""} onClick={() => onAsset(a)}>
                {a}
              </button>
            ))}
          </div>
        ) : (
          <span className="stage__asset">{asset}</span>
        )}
        {tiers.length > 1 && (
          <div className="pick pick--tier" role="tablist" aria-label="Round length">
            {tiers.map((s) => (
              <button key={s} role="tab" aria-selected={s === secs} className={s === secs ? "is-on" : ""} onClick={() => onSecs(s)}>
                {tierName(s)}
              </button>
            ))}
          </div>
        )}
        <span className="stage__price">{shown != null ? <Digits text={`$${usd(shown, asset)}`} /> : "…"}</span>
        {g && (
          <span className="stage__delta" key={side}>
            {g.diff > 0 ? <Up /> : g.diff < 0 ? <Down /> : null}
            {g.diff === 0
              ? "Level with the start. Level settles as lower."
              : `$${usd(Math.abs(g.diff), asset)} ${g.diff > 0 ? "above" : "below"} the start`}
          </span>
        )}
      </header>
      {hint && !note && <p className="stage__hint">{hint}</p>}

      <div className="field" key={r?.market || "idle"}>
        <Arena data={g?.arena || null} />
        <span className="field__label field__label--up">
          Longs paid <Up />
        </span>
        <span className="field__label field__label--down">
          Shorts paid <Down />
        </span>
        {g && (
          <div className="field__start">
            <span>Start ${usd(g.open, asset)}</span>
          </div>
        )}
        {hint && !note && <p className="field__hint">{hint}</p>}
        {g && you && <span className={`field__you${mood}${g.late ? " field__you--left" : ""}${g.high ? " field__you--under" : ""}`}>{you}</span>}
        {note && (
          <div className="field__note">
            <p>{note}</p>
          </div>
        )}
        {stamped && (
          <div className="field__note">
            <p className="stamp">{closed(stamped.outcome)}</p>
          </div>
        )}
      </div>

      <footer className="stage__foot">
        {r ? <Chips round={r} mine={mine} /> : <p className="chips__note">The positions of each round show up here, sealed.</p>}
        <p className="stage__source">
          {secs >= 300
            ? "This round settles on CoinGecko's price at its start and at its finish. "
            : "This round settles on Binance one-second candles; rounds of 5 minutes and longer on CoinGecko. "}
          <a href="https://www.coingecko.com/en/api" target="_blank" rel="noreferrer">
            Price data by CoinGecko
          </a>
        </p>
      </footer>
    </section>
  );
}
