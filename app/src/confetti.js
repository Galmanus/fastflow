// A short burst of confetti on a canvas over the page. No dependency.
const COLORS = ["#14F195", "#00C2FF", "#9945FF", "#FF4D8D", "#FFD23F"];

export function confetti({ x = innerWidth / 2, y = innerHeight / 2, count = 140, spread = 1 } = {}) {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const c = document.createElement("canvas");
  c.className = "confetti";
  c.width = innerWidth * devicePixelRatio;
  c.height = innerHeight * devicePixelRatio;
  document.body.appendChild(c);
  const g = c.getContext("2d");
  g.scale(devicePixelRatio, devicePixelRatio);
  const parts = Array.from({ length: count }, () => {
    const a = Math.random() * Math.PI * 2;
    const v = (4 + Math.random() * 9) * spread;
    return {
      x, y,
      vx: Math.cos(a) * v,
      vy: Math.sin(a) * v - 7,
      r: Math.random() * Math.PI,
      vr: (Math.random() - 0.5) * 0.4,
      w: 6 + Math.random() * 6,
      h: 4 + Math.random() * 4,
      color: COLORS[(Math.random() * COLORS.length) | 0],
    };
  });
  const t0 = performance.now();
  const frame = (t) => {
    const life = (t - t0) / 1000;
    g.clearRect(0, 0, innerWidth, innerHeight);
    for (const p of parts) {
      p.vy += 0.32;
      p.vx *= 0.985;
      p.x += p.vx;
      p.y += p.vy;
      p.r += p.vr;
      g.save();
      g.globalAlpha = Math.max(0, 1 - life / 2.4);
      g.translate(p.x, p.y);
      g.rotate(p.r);
      g.fillStyle = p.color;
      g.fillRect(-p.w / 2, -p.h / 2, p.w, p.h);
      g.restore();
    }
    if (life < 2.4) requestAnimationFrame(frame);
    else c.remove();
  };
  requestAnimationFrame(frame);
}
