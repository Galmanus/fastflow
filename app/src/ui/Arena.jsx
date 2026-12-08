import { useEffect, useRef } from "react";
import { now } from "../clock.js";

// The chart draws with the page's own colours (palette.css), read once.
const css = (name, or) => (typeof document === "undefined" ? "" : getComputedStyle(document.documentElement).getPropertyValue(name).trim()) || or;
let INK, UP, DOWN, GOLD, PAPER, WASH, FULL;
function palette() {
  INK = css("--ink", "#1d1d1f");
  UP = css("--up", "#12904a");
  DOWN = css("--down", "#dc3d33");
  GOLD = css("--coin", "#e0a81c");
  PAPER = css("--paper", "#ffffff");
  WASH = [css("--up-wash", "#e7f6ed"), css("--down-wash", "#fdecea")]; // a half at rest: up, down
  FULL = [css("--up-full", "#c9ecd6"), css("--down-full", "#f9d0cc")]; // a half in front
}
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const TAU = Math.PI * 2;
const PAD_R = 24; // the finish line stands this far in, so the ball is never cut by the edge
const TOP = 0.08;
const BOT = 0.92;

// A smooth line through the readings that never overshoots one (monotone cubic).
function curve(path, P) {
  const n = P.length;
  if (n < 2) return;
  const dx = [];
  const m = [];
  for (let i = 0; i < n - 1; i++) {
    dx[i] = P[i + 1][0] - P[i][0];
    m[i] = (P[i + 1][1] - P[i][1]) / (dx[i] || 1e-6);
  }
  const t = [m[0]];
  for (let i = 1; i < n - 1; i++) t[i] = m[i - 1] * m[i] <= 0 ? 0 : (2 * m[i - 1] * m[i]) / (m[i - 1] + m[i]);
  t[n - 1] = m[n - 2];
  for (let i = 0; i < n - 1; i++) {
    const h = dx[i] / 3;
    path.bezierCurveTo(P[i][0] + h, P[i][1] + t[i] * h, P[i + 1][0] - h, P[i + 1][1] - t[i + 1] * h, P[i + 1][0], P[i + 1][1]);
  }
}

// The round as a playing field, drawn at the screen's own resolution. The start price is
// the line across the middle, Up owns the top and Down the bottom, the ball is the price.
// `data` is { L, E, open, pts: [[ts, price]], closed, outcome } or null between rounds.
export default function Arena({ data }) {
  if (!INK) palette();
  const canvas = useRef(null);
  const latest = useRef(data);
  latest.current = data;

  useEffect(() => {
    const el = canvas.current;
    const host = el.parentElement;
    const g = el.getContext("2d");
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const S = { w: 0, h: 0, dpr: 0, half: 0, hy: null, lead: 0, flood: [0, 0], off: [0, 0], bits: [], rings: [], bursts: [], last: 0, done: false, bx: "", by: "" };

    const fit = () => {
      const r = host.getBoundingClientRect();
      const dpr = Math.min(window.devicePixelRatio || 1, 3);
      if (r.width === S.w && r.height === S.h && dpr === S.dpr) return;
      S.w = r.width;
      S.h = r.height;
      S.dpr = dpr;
      el.width = Math.round(r.width * dpr);
      el.height = Math.round(r.height * dpr);
    };

    const burst = (x, y, colors, n, speed) => {
      return; // no sparks: a result is stated, not celebrated
      for (let i = 0; i < n; i++) {
        const a = Math.random() * TAU;
        const v = speed * (0.3 + Math.random() * 0.7);
        S.bits.push({ x, y, vx: Math.cos(a) * v, vy: Math.sin(a) * v - 40, age: 0, max: 0.7 + Math.random() * 0.6, r: 2.5 + Math.random() * 3, c: colors[(Math.random() * colors.length) | 0] });
      }
    };

    // Each half drifts its own way: up above the line, down below it.
    const chevrons = (dir, mid, w, alpha, off) => {
      const step = 40;
      const rows = Math.ceil(mid / step) + 1;
      g.lineWidth = 2.5;
      g.strokeStyle = PAPER;
      for (let i = 0; i < rows; i++) {
        const d = (i * step + off) % (rows * step);
        const fade = Math.sin(Math.PI * clamp(d / mid, 0, 1));
        if (fade < 0.04) continue;
        const y = mid + dir * d;
        g.globalAlpha = alpha * fade;
        g.beginPath();
        for (let x = i % 2 ? 62 : 22; x < w; x += 80) {
          g.moveTo(x - 8, y - dir * 4);
          g.lineTo(x, y + dir * 4);
          g.lineTo(x + 8, y - dir * 4);
        }
        g.stroke();
      }
      g.globalAlpha = 1;
    };

    const draw = (ms) => {
      fit();
      const { w, h, dpr } = S;
      if (!w || !h) return;
      const dt = S.last ? Math.min(0.05, (ms - S.last) / 1000) : 0.016;
      S.last = ms;
      const d = latest.current;
      const mid = h / 2;
      const pw = w - PAD_R;
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      g.clearRect(0, 0, w, h);
      g.lineCap = "round";
      g.lineJoin = "round";

      let P = null;
      let hx = w / 2;
      let hy = mid;
      let lead = 0;
      if (d) {
        const cur = d.pts[d.pts.length - 1][1];
        let dev = 0;
        for (const p of d.pts) dev = Math.max(dev, Math.abs(p[1] - d.open));
        const want = Math.max(dev * 1.35, d.open * 0.0004);
        S.half = S.half ? S.half + (want - S.half) * Math.min(1, dt * 6) : want;
        const span = d.E - d.L || 1;
        const X = (ts) => clamp((ts - d.L) / span, 0, 1) * pw;
        const Y = (v) => clamp(0.5 - (v - d.open) / (2 * S.half), TOP, BOT) * h;
        P = d.pts.map(([ts, v]) => [X(ts), Y(v)]);
        const tail = P[P.length - 1];
        hx = d.closed ? pw : Math.max(X(now()), tail[0]);
        S.hy = S.hy == null ? tail[1] : S.hy + (tail[1] - S.hy) * Math.min(1, dt * 8);
        hy = S.hy;
        // Level counts as Down, the same rule the program settles by.
        lead = d.outcome ? (d.outcome === "yes" ? 1 : -1) : cur > d.open ? 1 : -1;
        const mine = lead > 0 ? [UP, PAPER, INK] : [DOWN, PAPER, INK];
        if (S.lead && lead !== S.lead && !still) {
          S.rings.push({ x: hx, y: hy, age: 0 });
          burst(hx, hy, mine, 18, 230);
        }
        S.lead = lead;
        if (d.outcome && !S.done) {
          S.done = true;
          if (!still)
            for (let i = 0; i < 5; i++)
              S.bursts.push({ at: ms + i * 220, x: w * (0.12 + Math.random() * 0.76), y: h * (lead > 0 ? 0.14 + Math.random() * 0.28 : 0.58 + Math.random() * 0.28), colors: [...mine, GOLD] });
        }
      }

      // The two halves. The side in front floods its half with colour, outward from the ball.
      const far = Math.hypot(w, h);
      for (const k of [0, 1]) {
        const on = k === 0 ? lead > 0 : lead < 0;
        S.flood[k] = still ? +on : S.flood[k] + ((on ? 1 : 0) - S.flood[k]) * Math.min(1, dt * 4.5);
        const y0 = k * mid;
        g.fillStyle = WASH[k];
        g.fillRect(0, y0, w, mid);
        if (S.flood[k] > 0.004) {
          g.save();
          g.beginPath();
          g.rect(0, y0, w, mid);
          g.clip();
          g.fillStyle = FULL[k];
          g.beginPath();
          g.arc(hx, hy, S.flood[k] * far, 0, TAU);
          g.fill();
          g.restore();
        }
        if (!still) S.off[k] += dt * (7 + S.flood[k] * 22);
      }

      // The start line and the finish line.
      g.setLineDash([7, 8]);
      g.strokeStyle = "rgba(29,29,31,0.35)";
      g.lineWidth = 2;
      g.beginPath();
      g.moveTo(0, mid);
      g.lineTo(w, mid);
      g.stroke();
      g.setLineDash([]);
      g.fillStyle = INK;
      g.fillRect(pw - 1, 0, 2, h);

      if (P) {
        const tail = P[P.length - 1];
        const line = new Path2D();
        line.moveTo(P[0][0], P[0][1]);
        curve(line, P);
        const area = new Path2D(line);
        area.lineTo(hx, hy);
        area.lineTo(hx, mid);
        area.lineTo(P[0][0], mid);
        area.closePath();
        // Green above the start line, pink below it, wherever the price went.
        const fill = g.createLinearGradient(0, 0, 0, h);
        fill.addColorStop(0, UP);
        fill.addColorStop(0.5, UP);
        fill.addColorStop(0.5, DOWN);
        fill.addColorStop(1, DOWN);
        g.fillStyle = fill;
        g.fill(area);
        g.strokeStyle = INK;
        g.lineWidth = 4;
        g.stroke(line);
        // No new reading yet: the ball keeps time on a dotted line.
        if (hx > tail[0] + 1) {
          g.setLineDash([0.5, 9]);
          g.lineWidth = 3.5;
          g.beginPath();
          g.moveTo(tail[0], tail[1]);
          g.lineTo(hx, hy);
          g.stroke();
          g.setLineDash([]);
        }
      }

      S.bursts = S.bursts.filter((b) => {
        if (ms < b.at) return true;
        burst(b.x, b.y, b.colors, 26, 280);
        return false;
      });
      for (const r of S.rings) {
        r.age += dt;
        const k = Math.min(1, r.age / 0.7);
        g.globalAlpha = 1 - k;
        g.strokeStyle = INK;
        g.lineWidth = 1 + 4 * (1 - k);
        g.beginPath();
        g.arc(r.x, r.y, 14 + 90 * (1 - (1 - k) ** 3), 0, TAU);
        g.stroke();
      }
      g.globalAlpha = 1;
      S.rings = S.rings.filter((r) => r.age < 0.7);
      const drag = 1 - Math.min(1, dt * 1.6);
      for (const b of S.bits) {
        b.age += dt;
        b.vy += 520 * dt;
        b.x += b.vx * dt;
        b.y += b.vy * dt;
        b.vx *= drag;
        const k = b.age / b.max;
        g.globalAlpha = k > 0.7 ? Math.max(0, (1 - k) / 0.3) : 1;
        g.fillStyle = b.c;
        g.beginPath();
        g.arc(b.x, b.y, b.r, 0, TAU);
        g.fill();
      }
      g.globalAlpha = 1;
      S.bits = S.bits.filter((b) => b.age < b.max).slice(-240);

      if (P) {
        if (!d.closed && !still) {
          const k = (ms % 1800) / 1800;
          g.globalAlpha = 0.6 * (1 - k);
          g.strokeStyle = INK;
          g.lineWidth = 3;
          g.beginPath();
          g.arc(hx, hy, 12 + 16 * k, 0, TAU);
          g.stroke();
          g.globalAlpha = 1;
        }
        g.fillStyle = PAPER;
        g.beginPath();
        g.arc(hx, hy, 11.5, 0, TAU);
        g.fill();
        g.fillStyle = INK;
        g.beginPath();
        g.arc(hx, hy, 7.5, 0, TAU);
        g.fill();
        // The tag that follows the ball is ordinary text, placed from here.
        const bx = hx.toFixed(1);
        const by = hy.toFixed(1);
        if (bx !== S.bx || by !== S.by) {
          S.bx = bx;
          S.by = by;
          host.style.setProperty("--bx", `${bx}px`);
          host.style.setProperty("--by", `${by}px`);
        }
      }
    };

    const ro = new ResizeObserver(fit);
    ro.observe(host);
    let raf = 0;
    let timer = 0;
    const loop = (ms) => {
      draw(ms);
      raf = requestAnimationFrame(loop);
    };
    if (still) {
      draw(performance.now());
      timer = setInterval(() => draw(performance.now()), 400);
    } else raf = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(raf);
      clearInterval(timer);
      ro.disconnect();
    };
  }, []);

  return <canvas ref={canvas} aria-hidden="true" />;
}
