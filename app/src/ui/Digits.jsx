// A number whose digits each keep a fixed cell, so a ticking price or clock never
// shifts sideways. A digit that changes rolls in.
export default function Digits({ text }) {
  return (
    <span className="digits" aria-label={text} role="text">
      {[...text].map((ch, i) =>
        /\d/.test(ch) ? (
          <span key={`${i}${ch}`} className="digits__d" aria-hidden="true">
            {ch}
          </span>
        ) : (
          <span key={i} aria-hidden="true">
            {ch}
          </span>
        ),
      )}
    </span>
  );
}
