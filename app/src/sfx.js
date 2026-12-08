// Small sounds, made in the browser: no files. They only ever follow something the
// player did or a result of their own call, and one tap in the top bar turns them off.
const KEY = "sealed-sound";
let on = localStorage.getItem(KEY) !== "off";
let ctx = null;

export const soundOn = () => on;
export function setSound(v) {
  on = v;
  localStorage.setItem(KEY, v ? "on" : "off");
  dispatchEvent(new Event("sealed-sound"));
}

/** Call from a tap: browsers only start audio after one. */
export function wake() {
  if (!on) return;
  try {
    ctx ||= new (window.AudioContext || window.webkitAudioContext)();
    if (ctx.state === "suspended") ctx.resume();
  } catch {}
}

function tone(freq, at, dur, { type = "sine", gain = 0.07, to = null } = {}) {
  if (!on || !ctx || ctx.state !== "running") return;
  const t = ctx.currentTime + at;
  const o = ctx.createOscillator();
  const g = ctx.createGain();
  o.type = type;
  o.frequency.setValueAtTime(freq, t);
  if (to) o.frequency.exponentialRampToValueAtTime(to, t + dur);
  g.gain.setValueAtTime(0.0001, t);
  g.gain.exponentialRampToValueAtTime(gain, t + 0.012);
  g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
  o.connect(g).connect(ctx.destination);
  o.start(t);
  o.stop(t + dur + 0.02);
}

export const sfx = {
  tap: () => tone(420, 0, 0.09, { type: "triangle", to: 620 }),
  seal: () => {
    tone(150, 0, 0.14, { type: "sine", gain: 0.12, to: 70 });
    tone(880, 0.05, 0.12, { type: "triangle", gain: 0.05 });
  },
  tick: () => tone(1000, 0, 0.04, { type: "square", gain: 0.02 }),
  start: () => {
    tone(523, 0, 0.1, { type: "triangle" });
    tone(784, 0.1, 0.16, { type: "triangle" });
  },
  win: () => [523, 659, 784, 1047, 1319].forEach((f, i) => tone(f, i * 0.09, 0.28, { type: "triangle", gain: 0.08 })),
  lose: () => tone(300, 0, 0.3, { type: "sine", gain: 0.06, to: 170 }),
  // Your side takes the lead, or loses it.
  ahead: () => {
    tone(660, 0, 0.09, { type: "triangle" });
    tone(990, 0.08, 0.15, { type: "triangle" });
  },
  behind: () => {
    tone(520, 0, 0.09, { type: "triangle", gain: 0.05 });
    tone(390, 0.08, 0.17, { type: "triangle", gain: 0.05 });
  },
  // A winning pick turns face up: each one a step higher than the last.
  flip: (i = 0) => tone(700 * 2 ** (Math.min(i, 12) / 12), 0, 0.1, { type: "triangle", gain: 0.05 }),
  coin: () => {
    tone(1319, 0, 0.08, { type: "square", gain: 0.03 });
    tone(1760, 0.07, 0.22, { type: "square", gain: 0.03 });
  },
};

export const buzz = (ms = 12) => {
  try {
    navigator.vibrate?.(ms);
  } catch {}
};
