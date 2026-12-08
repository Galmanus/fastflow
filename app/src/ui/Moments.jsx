import { useEffect, useRef, useState } from "react";
import { node } from "../node.js";
import { now, useNow } from "../clock.js";
import { load, upsert, useTickets } from "../tickets.js";
import { money, times, paid, settled, closed, onChain, tx, clock, calledOff } from "../market.js";
import { sfx, buzz } from "../sfx.js";
import { share } from "../share.js";

const hour = (ts) => new Date(ts * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });

// How many of the latest rounds the player won without a miss.
function streak() {
  const rounds = new Map();
  for (const x of load()) {
    if (!x.result) continue;
    const r = rounds.get(x.market) || { end: x.end_ts || x.created || 0, won: false };
    r.won ||= x.result === "won";
    rounds.set(x.market, r);
  }
  let n = 0;
  for (const r of [...rounds.values()].sort((a, b) => b.end - a.end)) {
    if (!r.won) break;
    n++;
  }
  return n;
}

// An amount that counts up to its value: the payout, arriving. A later payout of the same
// order counts on from where the sum stood.
function Count({ to }) {
  const [v, setV] = useState(0);
  const at = useRef(0);
  useEffect(() => {
    const from = at.current;
    const land = (x) => setV((at.current = x));
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return land(to);
    const t0 = performance.now();
    let raf;
    const step = (ms) => {
      const k = Math.min(1, (ms - t0) / 900);
      land(from + (to - from) * (1 - (1 - k) ** 3));
      if (k < 1) raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [to]);
  return money(v);
}

// The two moments a player came for: the result of their call, and the money arriving.
// Tell somebody. The phone's own share sheet where there is one, the clipboard elsewhere.
function Share({ x }) {
  const [said, setSaid] = useState(null);
  const go = async () => {
    const how = await share(`My position paid ${x ? times(x) : "out"} on fastflow, the instant prediction exchange. Nobody could see my side until the round settled.`, location.origin);
    if (how === "shared") return;
    setSaid(how === "copied" ? "Copied. Paste it anywhere" : `Send this link: ${location.host}`);
    setTimeout(() => setSaid(null), how === "copied" ? 2000 : 8000);
  };
  return (
    <button className="moment__share" onClick={go}>
      {said || "Share this result"}
    </button>
  );
}

export default function Moments({ markets }) {
  const tickets = useTickets();
  const t = useNow(1000);
  const [cards, setCards] = useState([]);
  const by = useRef({});
  by.current = Object.fromEntries((markets || []).map((m) => [m.market, m]));
  const push = (card) => setCards((cs) => [...cs.filter((c) => c.id !== card.id), card].slice(-3));

  // A position whose round now has a result: say so once.
  useEffect(() => {
    const fresh = tickets.filter((x) => x.state === "sealed" && !x.result && by.current[x.market]?.outcome);
    if (!fresh.length) return;
    const rounds = {};
    for (const x of fresh) {
      const m = by.current[x.market];
      const won = x.side === m.outcome;
      (rounds[x.market] ||= { m, won: 0, lost: 0 })[won ? "won" : "lost"]++;
      upsert({ commitment: x.commitment, result: won ? "won" : "lost" });
    }
    for (const { m, won, lost } of Object.values(rounds)) {
      if (now() - m.end_ts > 600) continue; // old news
      push({ id: m.market, kind: won ? "won" : "lost", market: m.market, won, lost, streak: won ? streak() : 0, until: now() + (won ? 90 : 8) });
      if (won) {
        sfx.win();
        buzz([30, 50, 30, 50, 90]);
      } else sfx.lose();
    }
  }, [tickets, markets]);

  // A round that got no price in time: said once, so the position is not left hanging.
  const beat = Math.floor(t / 5);
  useEffect(() => {
    for (const x of tickets) {
      if (x.state !== "sealed" || x.result || x.off) continue;
      const m = by.current[x.market];
      if (!calledOff(m, now())) continue;
      upsert({ commitment: x.commitment, off: true });
      push({ id: m.market, kind: "off", market: m.market, at: m.resolve_deadline_ts, until: now() + 40 });
    }
  }, [tickets, markets, beat]);

  // The payout: the node opens winning positions after the finish and pays them.
  useEffect(() => {
    let alive = true;
    const check = async () => {
      const open = load().filter(
        (x) => (x.auto === "waiting" || x.auto === "revealed") && x.result !== "lost" && now() - (x.end_ts || x.created) < 7800,
      );
      for (const x of open) {
        if (x.end_ts && now() < x.end_ts) continue; // nothing to learn before the finish
        try {
          const s = await node.autoStatus(x.commitment);
          if (!alive || !s?.state || s.state === x.auto || s.state === "waiting") continue;
          upsert({
            commitment: x.commitment,
            auto: s.state === "none" ? "failed" : s.state,
            ...(s.reveal_tx ? { reveal_tx: s.reveal_tx } : {}),
            ...(s.claim_tx ? { claim_tx: s.claim_tx, state: "paid" } : {}),
            ...(s.state === "refunded" ? { state: "refunded", refund_tx: s.refund_tx || null } : {}),
          });
          if (s.state === "refunded") {
            push({ id: x.market, kind: "refunded", market: x.market, refund_tx: s.refund_tx, until: now() + 20 });
            setTimeout(() => dispatchEvent(new Event("sealed-balance")), 900);
          }
          if (s.state === "paid") {
            const p = paid(by.current[x.market], now());
            push({ id: x.market, kind: "paid", market: x.market, share: p?.share, x: p?.x, claim_tx: s.claim_tx, until: now() + 14 });
            sfx.coin();
            // The balance counts up as the coins land. Asked twice: the first answer can come before the payout is counted.
            for (const ms of [900, 4000]) setTimeout(() => dispatchEvent(new Event("sealed-balance")), ms);
          }
        } catch {}
      }
    };
    const iv = setInterval(check, 4000);
    return () => {
      alive = false;
      clearInterval(iv);
    };
  }, []);

  const live = cards.filter((c) => t < c.until);
  if (!live.length) return null;
  return (
    <div className="moments" role="status">
      {live.map((c) => {
        const m = by.current[c.market];
        const p = m ? paid(m, t) : null;
        const close = (
          <button className="moment__x" aria-label="Close" onClick={() => setCards((cs) => cs.filter((k) => k !== c))}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M7 7l10 10M17 7 7 17" />
            </svg>
          </button>
        );
        if (c.kind === "paid") {
          // every position of the order in this round, added up: an order of five is paid in five transactions
          const s = m ? settled(m, tickets.filter((x) => x.market === c.market && x.state !== "sending"), t) : null;
          const sum = s?.arrived || c.share;
          const net = s ? `${s.net < 0 ? "−" : "+"}$${money(Math.abs(s.net))} net on $${money(s.cost)} in, ${times(s.x)} a position.` : "";
          const where = !s || s.won === 1 ? "It is in your wallet." : s.paid < s.won ? `${s.paid} of your ${s.won} positions are in your wallet, the rest are landing.` : `All ${s.won} positions are in your wallet.`;
          return (
            <div key={c.id} className="moment moment--paid">
              {close}
              <p className="moment__big">
                {sum ? (
                  <span>
                    Paid $<Count to={sum} />
                  </span>
                ) : (
                  "Paid"
                )}
              </p>
              <p>
                {where} {net}{" "}
                {onChain(c.claim_tx) && (
                  <a href={tx(c.claim_tx)} target="_blank" rel="noreferrer">
                    See the payout on Solana
                  </a>
                )}
              </p>
              <Share x={c.x} />
            </div>
          );
        }
        if (c.kind === "off" || c.kind === "refunded")
          return (
            <div key={c.id} className="moment moment--off">
              {close}
              <p>
                <strong>{c.kind === "off" ? "Round called off." : "Your position is back."}</strong>{" "}
                {c.kind === "off"
                  ? `No price arrived in time, so nothing was settled. Your position goes back to your wallet${c.at ? ` at ${hour(c.at)}` : ""}, on its own.`
                  : "That round was called off, and your test dollars are in your wallet again."}{" "}
                {c.kind === "refunded" && onChain(c.refund_tx) && (
                  <a href={tx(c.refund_tx)} target="_blank" rel="noreferrer">
                    See the refund on Solana
                  </a>
                )}
              </p>
            </div>
          );
        if (c.kind === "won")
          return (
            <div key={c.id} className="moment moment--won">
              {close}
              <p className="moment__big">
                {p && m ? `In the money: +$${money(p.share * c.won - Number(m.ticket_amount) * (c.won + c.lost))}` : "In the money."}
                {c.streak >= 2 && <span className="moment__streak">{c.streak} in a row</span>}
              </p>
              <p>
                {m ? `${closed(m.outcome)}. ` : ""}
                {p
                  ? `$${money(p.share * c.won)} back for $${money(Number(m.ticket_amount) * (c.won + c.lost))} in, ${times(p.x)} a position.${
                      m.sealed_count - c.won - c.lost > 0
                        ? ` You beat ${m.sealed_count - m.winners - c.lost} of the other ${m.sealed_count - c.won - c.lost} positions.`
                        : ""
                    } It is on its way to your wallet.`
                  : m?.reveal_end_ts
                    ? `The correct side is opening its positions. The pool settles in ${clock(m.reveal_end_ts - t)}.`
                    : "The pool is settling to the correct side."}
              </p>
            </div>
          );
        return (
          <div key={c.id} className="moment moment--lost">
            {close}
            <p>
              <strong>{m ? `${closed(m.outcome)}: \u2212$${money(Number(m.ticket_amount) * (c.lost || 1))}.` : "Not this round."}</strong> {c.lost > 1 ? "Your positions expired and stay" : "Your position expired and stays"} sealed for good.
            </p>
          </div>
        );
      })}
    </div>
  );
}
