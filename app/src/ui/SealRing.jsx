// The signature moment: one tick per verification transaction that lands on
// Solana, then the ring closes into a sealed disc.
export default function SealRing({ landed = 0, total = 213, sealed = false, size = 168, counter = true }) {
  const r = 70;
  const c = 2 * Math.PI * r;
  const p = total ? Math.min(1, landed / total) : 0;
  return (
    <div className={`seal${sealed ? " seal--done" : ""}`} style={{ width: size, height: size }} aria-hidden="true">
      <svg viewBox="0 0 168 168" width={size} height={size}>
        <circle className="seal__track" cx="84" cy="84" r={r} />
        <circle
          className="seal__fill"
          cx="84"
          cy="84"
          r={r}
          strokeDasharray={c}
          strokeDashoffset={c * (1 - p)}
          transform="rotate(-90 84 84)"
        />
        <circle className="seal__disc" cx="84" cy="84" r={r - 6} />
        <g className="seal__lock" transform="translate(84 84)">
          <rect x="-13" y="-4" width="26" height="20" rx="4" />
          <path d="M-8 -4 v-6 a8 8 0 0 1 16 0 v6" />
        </g>
      </svg>
      {!sealed && counter && (
        <div className="seal__count">
          <span className="num">{landed}</span>
          <span className="seal__of">of {total}</span>
        </div>
      )}
    </div>
  );
}
