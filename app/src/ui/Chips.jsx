import { useEffect, useRef, useState } from "react";
import { node } from "../node.js";
import { sfx } from "../sfx.js";
import { Arrow } from "./icons.jsx";

const MAX = 16;

// Every pick in a round, as a face-down chip. Everyone sees how many there are; nobody
// sees a side. At the finish the winners open theirs to be paid, and their chips turn.
export default function Chips({ round, mine }) {
  const [list, setList] = useState(null);
  useEffect(() => {
    let alive = true;
    setList(null);
    // Each read costs the node a scan on Solana: not while the tab is hidden, and not too often.
    const pull = () =>
      document.hidden ||
      node
        .tickets(round.market)
        .then((l) => alive && setList(l))
        .catch(() => {});
    pull();
    const iv = setInterval(pull, 5000);
    return () => {
      alive = false;
      clearInterval(iv);
    };
  }, [round.market]);

  const all = (list || []).slice().sort((a, b) => a.ts - b.ts);
  const n = list ? all.length : round.sealed_count;
  const opened = all.filter((c) => c.state !== "sealed").length;
  const house = all.filter((c) => c.house).length;
  const own = Object.fromEntries(mine.map((t) => [t.commitment, t]));
  const picks = `${n} ${n === 1 ? "pick" : "picks"}`;

  // Each winning pick that turns face up is heard, when you have a pick in the round.
  const turned = useRef(0);
  useEffect(() => {
    if (round.outcome && mine.length && opened > turned.current) sfx.flip(opened);
    turned.current = opened;
  }, [opened]);

  return (
    <div className="chips">
      <ul aria-hidden="true">
        {all.slice(0, MAX).map((c) => {
          const me = own[c.commitment];
          const open = c.state !== "sealed" && round.outcome;
          return (
            <li
              key={c.commitment}
              className={`chip${open ? ` chip--open chip--${round.outcome}` : ""}${me ? " chip--mine" : ""}${c.house ? " chip--house" : ""}`}
            >
              {open ? <Arrow side={round.outcome} /> : me ? <Arrow side={me.side} /> : null}
            </li>
          );
        })}
        {n > MAX && <li className="chips__more">+{n - MAX}</li>}
      </ul>
      <p className="chips__note">
        {round.outcome
          ? opened
            ? `${opened} of ${picks} opened as ${opened === 1 ? "a winner" : "winners"}. The rest stay hidden.`
            : `${picks}. The winners are opening theirs now.`
          : `${picks} in this round${house ? `, ${house} from the house` : ""}. Every side stays hidden until it ends.`}
      </p>
    </div>
  );
}
