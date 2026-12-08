import { useEffect, useRef } from "react";
import { useNow } from "../clock.js";
import { clock } from "../market.js";
import { sfx } from "../sfx.js";

const C = 2 * Math.PI * 44;

// The one clock on the page. It sits between the round being played and the round taking
// calls, because one moment ends the first and starts the second.
export default function Dial({ until, total, label, tense }) {
  const t = useNow(200);
  const left = until ? Math.max(0, until - t) : 0;
  const secs = Math.ceil(left);
  const urgent = until && secs <= 10 && secs > 0;
  const last = useRef(secs);

  // The last five seconds tick out loud, only while the player has a call riding on them.
  useEffect(() => {
    if (tense && secs !== last.current && secs <= 5 && secs > 0) sfx.tick();
    if (tense && secs === 0 && last.current > 0) sfx.start();
    last.current = secs;
  }, [secs, tense]);

  return (
    <div className={`dial${urgent ? " dial--urgent" : ""}${until ? "" : " dial--idle"}`} role="timer" aria-label={until ? `${clock(left)} ${label}` : label}>
      <svg viewBox="0 0 100 100" aria-hidden="true">
        <circle cx="50" cy="50" r="44" className="dial__track" />
        {until ? (
          <circle
            cx="50"
            cy="50"
            r="44"
            className="dial__ring"
            strokeDasharray={C}
            strokeDashoffset={C * (1 - Math.min(1, left / (total || 1)))}
            transform="rotate(-90 50 50)"
          />
        ) : null}
      </svg>
      <span className="dial__time" key={urgent ? secs : "steady"}>
        {until ? clock(left) : "…"}
      </span>
      <span className="dial__label">{label}</span>
    </div>
  );
}
