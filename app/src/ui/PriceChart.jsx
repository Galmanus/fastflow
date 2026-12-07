import { useEffect, useMemo, useState } from "react";
import { node } from "../node.js";
import { assetOf, usd, clock } from "../market.js";
import { load } from "../tickets.js";

// Only this device knows which side its tickets are on, so only it can keep score.
// Same rule as the oracle (client/src/bin/vsm.rs): Yes wins only if the close is above.
function Score({ market, price }) {
  const mine = load().filter((t) => t.market === market.market && t.side && t.state !== "sending");
  if (!mine.length || price == null) return null;
  const yesWins = price > market.price_open;
  const gap = usd(Math.abs(price - market.price_open));
  if (mine.length === 1) {
    const s = mine[0].side;
    const ahead = (s === "yes") === yesWins;
    return (
      <p className={`score ${ahead ? "score--ahead" : "score--behind"}`}>
        Your {s === "yes" ? "Yes" : "No"} is {ahead ? "winning" : "behind"}
        {price !== market.price_open && <> by <span className="num">${gap}</span></>}. Only you can see this.
      </p>
    );
  }
  const ahead = mine.filter((t) => (t.side === "yes") === yesWins).length;
  return (
    <p className={`score ${ahead ? "score--ahead" : "score--behind"}`}>
      <span className="num">{ahead}</span> of your <span className="num">{mine.length}</span> bets are winning right
      now. Only you can see this.
    </p>
  );
}

const W = 980;
const H = 260;
const PAD = { t: 18, r: 8, b: 26, l: 8 };

function fmtTime(ts) {
  return new Date(ts * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

// The hour as a chart: from when the market opened to when the price is read.
// The line grows toward the right edge as the hour runs out.
export default function PriceChart({ market }) {
  const target = market.price_open;
  const asset = assetOf(market);
  const end = market.close_ts;
  const start = end - 3600;
  const [points, setPoints] = useState([]);
  const [last, setLast] = useState(null);
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(t);
  }, []);
  const left = end - now;
  const final = left > 0 && left <= 60;

  useEffect(() => {
    let alive = true;
    const now = Math.floor(Date.now() / 1000);
    setPoints([]);
    setLast(null);
    node
      .history(asset, start, Math.min(now, end))
      // History can land after the first live quote: keep any live points newer than it.
      .then((h) => {
        if (!alive) return;
        const hist = h.points.filter(([t]) => t >= start);
        const lastT = hist.length ? hist[hist.length - 1][0] : -Infinity;
        setPoints((pts) => [...hist, ...pts.filter(([t]) => t > lastT)]);
      })
      .catch(() => {});
    const tick = async () => {
      try {
        const p = await node.price(asset);
        if (!alive) return;
        setLast(p);
        // The dot is always the live price: append it, or overwrite the last point when the
        // history already reaches past the quote's timestamp.
        setPoints((pts) =>
          pts.length && pts[pts.length - 1][0] >= p.ts
            ? [...pts.slice(0, pts.length - 1), [pts[pts.length - 1][0], p.usd]]
            : [...pts, [Math.min(p.ts, end), p.usd]],
        );
      } catch {}
    };
    // Every 15 s, every 5 s in the final minute.
    let timer;
    const loop = async () => {
      await tick();
      if (!alive) return;
      timer = setTimeout(loop, end - Date.now() / 1000 <= 60 ? 5000 : 15000);
    };
    loop();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [start, end, asset]);

  const g = useMemo(() => {
    if (!points.length || target == null) return null;
    const ys = points.map((p) => p[1]).concat(target);
    let lo = Math.min(...ys);
    let hi = Math.max(...ys);
    const pad = Math.max((hi - lo) * 0.25, target * 0.0008);
    lo -= pad;
    hi += pad;
    const x = (t) => PAD.l + ((t - start) / (end - start)) * (W - PAD.l - PAD.r);
    const y = (v) => PAD.t + (1 - (v - lo) / (hi - lo)) * (H - PAD.t - PAD.b);
    const d = points.map(([t, v], i) => `${i ? "L" : "M"}${x(t).toFixed(1)},${y(v).toFixed(1)}`).join("");
    const [lt, lv] = points[points.length - 1];
    const area = `${d}L${x(lt).toFixed(1)},${H - PAD.b}L${x(points[0][0]).toFixed(1)},${H - PAD.b}Z`;
    return { d, area, ty: y(target), cx: x(lt), cy: y(lv), lv };
  }, [points, target, start, end]);

  const price = last?.usd ?? g?.lv;
  const diff = price != null && target != null ? price - target : null;
  const up = diff != null && diff > 0;

  return (
    <figure className={`chart ${diff == null ? "" : up ? "chart--up" : "chart--down"}${final ? " chart--final" : ""}`}>
      <figcaption className="chart__read">
        <span className="chart__label">{asset} right now</span>
        <span className="chart__price num">{price != null ? `$${usd(price)}` : "…"}</span>
        <span className="chart__diff num">
          {diff == null
            ? `Price to beat $${usd(target ?? 0)}`
            : Math.abs(diff) < 0.005
              ? `Right at the price to beat, $${usd(target)}. Yes needs it higher.`
              : `$${usd(Math.abs(diff))} ${up ? "above" : "below"} the price to beat, $${usd(target)}`}
        </span>
        <Score market={market} price={price} />
        {final && (
          <span className="chart__final num" aria-live="polite">
            Final minute: {clock(left)}
          </span>
        )}
      </figcaption>
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={`${asset} price this hour against the target`}>
        <defs>
          <linearGradient id="chart-fill" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor="currentColor" stopOpacity="0.16" />
            <stop offset="1" stopColor="currentColor" stopOpacity="0" />
          </linearGradient>
        </defs>
        {g && (
          <>
            <path d={g.area} fill="url(#chart-fill)" className="chart__area" />
            <line x1={PAD.l} x2={W - PAD.r} y1={g.ty} y2={g.ty} className="chart__target" />
            <path d={g.d} className="chart__line" />
            <circle cx={g.cx} cy={g.cy} r="11" className="chart__pulse" />
            <circle cx={g.cx} cy={g.cy} r="4.5" className="chart__dot" />
          </>
        )}
      </svg>
      <div className="chart__axis num">
        <span>{fmtTime(start)}</span>
        <span>Price is read at {fmtTime(end)}</span>
      </div>
    </figure>
  );
}
