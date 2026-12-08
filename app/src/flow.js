// The landing page's scene: orders as tiles on a floor seen in perspective, drifting from the
// horizon toward the visitor. Far away, behind the words, each one is sealed: a grey tile and
// nothing else. At the line where a round settles it turns over, and only then shows its side:
// green for higher, red for lower. The ones on the correct side lift off the floor (paid); the
// others stay down and fade (expired). Drawn on a 2D canvas with its own projection, so it
// costs no library. It is a picture of the mechanism, not a reading of the live book.

const css = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
const ease = (k) => k * k * (3 - 2 * k);

const FAR = 22; // where a tile appears, in floor units from the eye
const NEAR = 0.95; // where it has passed under the visitor
const SIDE = 0.14; // a tile's edge
const LANE = 0.27; // lane spacing
const LANES = 23;
const SPEED = 0.62; // floor units a second
const TURN = 0.42; // how far a tile travels while it turns over

/** A deterministic scatter, so the floor is the same on every visit and never a grid. */
function scatter() {
  let seed = 20261208;
  const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32);
  const tiles = [];
  for (let lane = 0; lane < LANES; lane++) {
    for (let z = NEAR + rnd() * 1.4; z < FAR; z += 0.5 + rnd() * 2.6) {
      tiles.push({ x: (lane - (LANES - 1) / 2) * LANE, z, up: rnd() < 0.5 });
    }
  }
  return tiles;
}

/**
 * Starts the scene on `canvas`, which covers `hero`. `lineUnder` is the element the settle
 * line is drawn just below (the last line of the words), so the reveal happens under the text
 * at any width. Returns a function that stops it.
 */
export function flow(canvas, hero, lineUnder) {
  const ctx = canvas.getContext("2d");
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const col = { ink: css("--ink") || "#1d1d1f", up: css("--up") || "#12904a", down: css("--down") || "#dc3d33", line: css("--line") || "#e3e3e8" };
  const tiles = scatter();
  let W = 0;
  let H = 0;
  let yLine = 0;
  let seen = true;
  let raf = 0;
  let last = 0;
  const aim = { x: 0, y: 0 };
  const eye = { x: 0, y: 0 };

  function size() {
    const r = hero.getBoundingClientRect();
    const dpr = Math.min(devicePixelRatio || 1, 2);
    W = r.width;
    H = r.height;
    canvas.width = Math.round(W * dpr);
    canvas.height = Math.round(H * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    yLine = lineUnder.getBoundingClientRect().bottom - r.top + 30;
    if (still) draw(0);
  }

  function draw(dt) {
    eye.x += (aim.x - eye.x) * Math.min(1, dt * 4);
    eye.y += (aim.y - eye.y) * Math.min(1, dt * 4);
    const y0 = 34 - eye.y * 10; // the horizon
    const cx = W / 2 - eye.x * 46; // the vanishing point leans away from the pointer
    const F = 0.66 * Math.max(W, 760); // focal length, px
    const K = H * 1.04 - y0; // eye height times focal length: NEAR lands just past the bottom edge
    const zLine = K / (yLine - y0);
    const pt = (x, y, z) => [cx + (x * F) / z, y0 + ((K / F - y) * F) / z];

    ctx.clearRect(0, 0, W, H);

    // the floor's lanes, barely there, and the line where a round settles
    ctx.lineWidth = 1;
    ctx.strokeStyle = col.line;
    ctx.globalAlpha = 0.55;
    ctx.beginPath();
    for (let i = 0; i <= LANES; i++) {
      const x = (i - LANES / 2) * LANE;
      const a = pt(x, 0, FAR);
      const b = pt(x, 0, NEAR);
      ctx.moveTo(a[0], a[1]);
      ctx.lineTo(b[0], b[1]);
    }
    ctx.stroke();
    ctx.globalAlpha = 0.34;
    ctx.strokeStyle = col.ink;
    ctx.beginPath();
    ctx.moveTo(0, yLine);
    ctx.lineTo(W, yLine);
    ctx.stroke();

    for (const t of tiles) {
      t.z -= SPEED * dt;
      if (t.z < NEAR) t.z += FAR - NEAR;
    }
    tiles.sort((a, b) => b.z - a.z);

    for (const t of tiles) {
      const past = zLine - t.z; // how far beyond the settle line
      const k = clamp(past / TURN); // 0 sealed, 1 turned over
      const open = k > 0.5;
      const after = clamp((past - TURN) / 0.9);
      const rise = open && t.up ? 0.085 * ease(after) : 0;
      const turn = Math.PI * ease(k);
      const h = SIDE / 2;
      // the four corners, turned about the tile's own left-to-right axis
      const corner = (dx, dz) => pt(t.x + dx, rise + Math.abs(Math.sin(turn)) * h + dz * Math.sin(turn) * (k < 1 ? 1 : 0), t.z + dz * Math.cos(turn));
      const q = [corner(-h, h), corner(h, h), corner(h, -h), corner(-h, -h)];
      const fog = ease(clamp((FAR - t.z) / 9));
      const edge = clamp((t.z - NEAR) / 0.25);

      if (rise > 0) {
        // what is paid has left the floor: its shadow stays behind
        const s = [pt(t.x - h, 0, t.z + h), pt(t.x + h, 0, t.z + h), pt(t.x + h, 0, t.z - h), pt(t.x - h, 0, t.z - h)];
        ctx.globalAlpha = 0.1 * ease(after) * edge;
        ctx.fillStyle = col.ink;
        ctx.beginPath();
        s.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.fill();
      }

      const w = Math.abs(q[1][0] - q[0][0]);
      ctx.globalAlpha = (open ? (t.up ? 0.94 : 0.94 - 0.6 * after) : 0.035 + 0.075 * fog * clamp(1 - past * 2, 0.4, 1)) * edge * (open ? 1 : fog > 0 ? 1 : 0);
      ctx.fillStyle = ctx.strokeStyle = open ? (t.up ? col.up : col.down) : col.ink;
      ctx.lineJoin = "round";
      ctx.lineWidth = Math.max(1, w * 0.22); // a round join, so the corners are not sharp
      ctx.beginPath();
      // drawn a little inside its footprint: the stroke gives the rest back, rounded
      const c = [(q[0][0] + q[2][0]) / 2, (q[0][1] + q[2][1]) / 2];
      q.forEach(([x, y], i) => {
        const px = c[0] + (x - c[0]) * 0.8;
        const py = c[1] + (y - c[1]) * 0.8;
        i ? ctx.lineTo(px, py) : ctx.moveTo(px, py);
      });
      ctx.closePath();
      ctx.fill();
      ctx.stroke();

      if (open && k === 1 && w > 9) {
        // its side, now that it may be read: a mark pointing up or down
        const d = t.up ? 1 : -1;
        const g = [pt(t.x, rise, t.z + d * h * 0.42), pt(t.x - h * 0.46, rise, t.z - d * h * 0.3), pt(t.x + h * 0.46, rise, t.z - d * h * 0.3)];
        ctx.fillStyle = "#fff";
        ctx.beginPath();
        g.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.closePath();
        ctx.fill();
      }
    }
    ctx.globalAlpha = 1;
  }

  function frame(now) {
    const dt = Math.min(0.05, (now - last) / 1000 || 0);
    last = now;
    if (seen && !document.hidden) draw(dt);
    raf = requestAnimationFrame(frame);
  }

  const onMove = (e) => {
    aim.x = e.clientX / innerWidth - 0.5;
    aim.y = e.clientY / innerHeight - 0.5;
  };
  const ro = new ResizeObserver(size);
  ro.observe(hero);
  const io = new IntersectionObserver(([e]) => (seen = e.isIntersecting));
  io.observe(canvas);
  size();
  if (!still) {
    addEventListener("pointermove", onMove, { passive: true });
    raf = requestAnimationFrame(frame);
  }
  return () => {
    cancelAnimationFrame(raf);
    removeEventListener("pointermove", onMove);
    ro.disconnect();
    io.disconnect();
  };
}
