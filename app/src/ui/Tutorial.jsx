import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { money, times } from "../market.js";

// The four things a round is, each drawn with the page's own pieces.
const Market = () => (
  <svg viewBox="0 0 240 132" aria-hidden="true">
    <rect width="240" height="132" rx="20" fill="#f5f1ff" />
    <g fontWeight="800" fontSize="15" textAnchor="middle">
      <rect x="22" y="24" width="196" height="38" rx="19" fill="#fff" />
      <text x="56" y="48" fill="#5d5478">SOL</text>
      <rect x="88" y="28" width="64" height="30" rx="15" fill="#1b1036" />
      <text x="120" y="48" fill="#fff">BTC</text>
      <text x="184" y="48" fill="#5d5478">ETH</text>
      <rect x="22" y="72" width="196" height="38" rx="19" fill="#fff" />
      <rect x="26" y="76" width="50" height="30" rx="15" fill="#1b1036" />
      <text x="51" y="96" fill="#fff">10 s</text>
      <text x="100" y="96" fill="#5d5478">1 min</text>
      <text x="150" y="96" fill="#5d5478">5 min</text>
      <text x="194" y="96" fill="#5d5478">1 h</text>
    </g>
  </svg>
);

const Side = () => (
  <svg viewBox="0 0 240 132" aria-hidden="true">
    <rect width="240" height="132" rx="20" fill="#f5f1ff" />
    <rect x="22" y="30" width="94" height="84" rx="18" fill="#0bb870" />
    <rect x="22" y="24" width="94" height="84" rx="18" fill="#14f195" />
    <path d="M69 46 80 64H58z" fill="#1b1036" stroke="#1b1036" strokeWidth="4" strokeLinejoin="round" />
    <text x="69" y="94" textAnchor="middle" fontWeight="800" fontSize="20" fill="#1b1036">
      Buy
    </text>
    <rect x="124" y="30" width="94" height="84" rx="18" fill="#d42a6b" />
    <rect x="124" y="24" width="94" height="84" rx="18" fill="#ff4d8d" />
    <path d="M171 64 160 46h22z" fill="#1b1036" stroke="#1b1036" strokeWidth="4" strokeLinejoin="round" />
    <text x="171" y="94" textAnchor="middle" fontWeight="800" fontSize="20" fill="#1b1036">
      Sell
    </text>
    <circle cx="92" cy="40" r="19" fill="#fff" fillOpacity="0.55" stroke="#1b1036" strokeWidth="4" />
    <g transform="translate(196 6)">
      <circle cx="16" cy="18" r="17" fill="#ffd23f" stroke="#1b1036" strokeWidth="3" />
      <path d="M11 17v-3a5 5 0 0 1 10 0v3" fill="none" stroke="#1b1036" strokeWidth="3" strokeLinecap="round" />
      <rect x="8" y="16" width="16" height="12" rx="3.5" fill="#1b1036" />
    </g>
  </svg>
);

const Round = () => (
  <svg viewBox="0 0 240 132" aria-hidden="true">
    <rect width="240" height="132" rx="20" fill="#f5f1ff" />
    <clipPath id="tut-field">
      <rect x="14" y="14" width="212" height="104" rx="14" />
    </clipPath>
    <g clipPath="url(#tut-field)">
      <rect x="14" y="14" width="212" height="52" fill="#dcfcee" />
      <rect x="14" y="66" width="212" height="52" fill="#ffe4ed" />
      <path d="M14 66C40 66 44 86 66 84S92 52 116 50s34 10 52-6 30-12 40-12V66H14z" fill="#14f195" />
      <path d="M40 66c8 6 14 18 26 18 10 0 14-10 20-18z" fill="#ff4d8d" />
      <path d="M14 66C40 66 44 86 66 84S92 52 116 50s34 10 52-6 30-12 40-12" fill="none" stroke="#1b1036" strokeWidth="4" strokeLinecap="round" />
      <path d="M14 66H226" stroke="#1b1036" strokeWidth="2" strokeDasharray="6 5" opacity="0.6" />
    </g>
    <circle cx="208" cy="32" r="8" fill="#1b1036" stroke="#fff" strokeWidth="3" />
    <rect x="20" y="55" width="50" height="22" rx="11" fill="#1b1036" />
    <text x="45" y="71" textAnchor="middle" fontWeight="800" fontSize="12" fill="#fff">
      Start
    </text>
    <text x="218" y="62" textAnchor="end" fontWeight="800" fontSize="12" fill="#08774a">
      Longs paid
    </text>
    <text x="218" y="110" textAnchor="end" fontWeight="800" fontSize="12" fill="#b01550">
      Shorts paid
    </text>
  </svg>
);

const Coin = ({ x, y, won }) => (
  <g>
    <circle cx={x} cy={y + 3} r="11" fill={won ? "#d9a60f" : "#b9b1d6"} />
    <circle cx={x} cy={y} r="11" fill={won ? "#ffd23f" : "#e6e0f5"} />
    {won ? (
      <path d={`M${x} ${y - 5} ${x + 5} ${y + 3}h-10z`} fill="#1b1036" stroke="#1b1036" strokeWidth="2" strokeLinejoin="round" />
    ) : (
      <g>
        <path d={`M${x - 3} ${y - 1}v-2a3 3 0 0 1 6 0v2`} fill="none" stroke="#5d5478" strokeWidth="2" strokeLinecap="round" />
        <rect x={x - 5} y={y - 2} width="10" height="8" rx="2" fill="#5d5478" />
      </g>
    )}
  </g>
);

const Split = () => (
  <svg viewBox="0 0 240 132" aria-hidden="true">
    <rect width="240" height="132" rx="20" fill="#f5f1ff" />
    <rect x="62" y="14" width="116" height="34" rx="17" fill="#1b1036" />
    <text x="120" y="37" textAnchor="middle" fontWeight="800" fontSize="16" fill="#fff">
      Pool $3.92
    </text>
    <path d="M100 50 70 72M140 50l30 22" stroke="#1b1036" strokeWidth="3" strokeLinecap="round" />
    <Coin x={52} y={88} won />
    <Coin x={78} y={88} won />
    <Coin x={162} y={88} />
    <Coin x={188} y={88} />
    <text x="65" y="122" textAnchor="middle" fontWeight="800" fontSize="13" fill="#08774a">
      $1.96 each
    </text>
    <text x="175" y="122" textAnchor="middle" fontWeight="800" fontSize="13" fill="#5d5478">
      expire sealed
    </text>
  </svg>
);

const STEPS = [
  [Market, "Choose a market", "Bitcoin, Ethereum or Solana. A round of 10 seconds, 1 minute, 5 minutes or 1 hour."],
  [Side, "Buy or Sell", "Buy if you think the price closes higher, Sell if you think it closes lower. One tap opens a $0.98 position, and nobody can see which side you took."],
  [Round, "The round runs", "The line is the live price. If it closes above where it started, longs are paid. Level or below, shorts are paid."],
  [Split, "The pool settles", "Everything paid into the round goes to the positions on the correct side, split evenly. Your share lands in your wallet on its own."],
];

const T = 980300; // one position, in the token's base units

// in: positions in the round, right: how many of them were on the winning side
const CASES = [
  { in: 4, right: 2, what: "Half the round on the correct side" },
  { in: 10, right: 2, what: "Most of the round on the other side" },
  { in: 10, right: 8, what: "Most of the round on the correct side" },
];

function Case({ c }) {
  const share = Math.floor((c.in * T) / c.right);
  return (
    <li>
      <p className="pays__what">{c.what}</p>
      <div className="pays__dots" aria-hidden="true">
        {Array.from({ length: c.in }, (_, i) => (
          <i key={i} className={i < c.right ? "is-right" : ""} />
        ))}
      </div>
      <p className="pays__sum">
        {c.in} positions, {c.right} correct: each one gets <strong>${money(share)}</strong> for ${money(T)} in ({times(share / T)}).
      </p>
    </li>
  );
}

/** How a round works and what the correct side is paid, drawn. */
export function Tutorial() {
  return (
    <div className="tut">
      <ol className="tut__steps">
        {STEPS.map(([Art, title, text]) => (
          <li key={title}>
            <Art />
            <h3>{title}</h3>
            <p>{text}</p>
          </li>
        ))}
      </ol>
      <h3 className="tut__sub">What the correct side is paid</h3>
      <ul className="pays">
        {CASES.map((c) => (
          <Case key={c.what} c={c} />
        ))}
      </ul>
      <p className="tut__rule">
        The fewer positions on your side, the more the correct side is paid. That is why every order stays sealed: nobody can read the book
        and nobody can copy you. A position on the other side expires: it costs its ${money(T)}, never more.
      </p>
      <p className="fine">
        Today this runs on Solana's test network. The dollars are test dollars: free, and worth nothing outside this page. In each round the
        exchange opens one long and one short of its own, so there is always a pool on both sides.
      </p>
    </div>
  );
}

/** The button in the bar at the top: the same tutorial, over the page. */
export function Learn() {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!open) return;
    const esc = (ev) => ev.key === "Escape" && setOpen(false);
    addEventListener("keydown", esc);
    return () => removeEventListener("keydown", esc);
  }, [open]);
  return (
    <>
      <button className="learn" onClick={() => setOpen(true)}>
        How it works
      </button>
      {open &&
        createPortal(
          <div className="invite" role="dialog" aria-modal="true" aria-label="How it works" onPointerDown={(ev) => ev.target === ev.currentTarget && setOpen(false)}>
            <div className="invite__card tut__card">
              <button className="invite__x" aria-label="Close" onClick={() => setOpen(false)}>
                ×
              </button>
              <h2>How a market works, and what it pays</h2>
              <Tutorial />
              <button className="tut__go" onClick={() => setOpen(false)}>
                Got it, take me to the market
              </button>
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}
