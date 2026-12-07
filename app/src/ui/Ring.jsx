// Progress ring driven by landed / total. Each landed transaction sends one soft pulse
// out from the ring; `sealed` turns the stroke gold (gold is reserved for sealed things).
export default function Ring({ progress, size = 248, stroke = 10, sealed, busy, pulseKey, children }) {
  const r = (size - stroke) / 2 - 6;
  const c = 2 * Math.PI * r;
  const p = Math.min(1, Math.max(0, progress || 0));
  const angle = p * 360 - 90;
  const tipX = size / 2 + r * Math.cos((angle * Math.PI) / 180);
  const tipY = size / 2 + r * Math.sin((angle * Math.PI) / 180);
  return (
    <div className={`ring ${sealed ? "is-sealed" : ""} ${busy ? "is-busy" : ""}`} style={{ width: size, height: size }}>
      {pulseKey > 0 && <span key={pulseKey} className="ring-pulse" aria-hidden="true" />}
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
        <circle className="ring-track" cx={size / 2} cy={size / 2} r={r} strokeWidth={stroke} />
        {busy && (
          <circle
            className="ring-busy"
            cx={size / 2}
            cy={size / 2}
            r={r}
            strokeWidth={stroke}
            strokeDasharray={`${c * 0.12} ${c}`}
          />
        )}
        <circle
          className="ring-arc"
          cx={size / 2}
          cy={size / 2}
          r={r}
          strokeWidth={stroke}
          strokeDasharray={`${c * p} ${c}`}
          transform={`rotate(-90 ${size / 2} ${size / 2})`}
        />
        {p > 0 && p < 1 && (
          <circle key={pulseKey} className="ring-tip" cx={tipX} cy={tipY} r={stroke / 2 + 1} />
        )}
      </svg>
      <div className="ring-center">{children}</div>
    </div>
  );
}
