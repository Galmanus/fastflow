import { useEffect, useMemo, useState } from "react";
import { node } from "../node.js";
import { assetOf, usd } from "../market.js";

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

  useEffect(() => {
    let alive = true;
    const now = Math.floor(Date.now() / 1000);
    setPoints([]);
    setLast(null);
    node
      .history(asset, start, Math.min(now, end))
      .then((h) => alive && setPoints(h.points.filter(([t]) => t >= start)))
      .catch(() => {});
    const tick = async () => {
      try {
        const p = await node.price(asset);
        if (!alive) return;
        setLast(p);
        setPoints((pts) => (pts.length && pts[pts.length - 1][0] >= p.ts ? pts : [...pts, [Math.min(p.ts, end), p.usd]]));
      } catch {}
    };
    tick();
    const iv = setInterval(tick, 15000);
    return () => {
      alive = false;
      clearInterval(iv);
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
    <figure className={`chart ${diff == null ? "" : up ? "chart--up" : "chart--down"}`}>
      <figcaption className="chart__read">
        <span className="chart__label">{asset} right now</span>
        <span className="chart__price num">{price != null ? `$${usd(price)}` : "…"}</span>
        <span className="chart__diff num">
          {diff == null
            ? `Price to beat $${usd(target ?? 0)}`
            : `$${usd(Math.abs(diff))} ${up ? "above" : "below"} the price to beat, $${usd(target)}`}
        </span>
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
