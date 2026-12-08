import { useEffect, useRef, useState } from "react";
import { node } from "../node.js";
import { money, sideName, onChain, tx } from "../market.js";
import { useTickets } from "../tickets.js";
import { current, playWallet } from "../wallet.js";
import { asksWallet, finishSetup, placeCall, topUp, warmingUp } from "../play.js";
import { sfx, wake, buzz } from "../sfx.js";
import { share } from "../share.js";
import { Up, Down, Arrow } from "./icons.jsx";

const WHY = {
  locked: "That round just started, so your pick was not placed. Tap again for the next one.",
  funds: "You are out of play dollars. Tap again in a moment.",
  none: "No round is taking picks right now.",
};
/** One tap to bring someone into the round the player is waiting for: more picks, bigger pot. */
function Invite({ asset }) {
  const [said, setSaid] = useState(null);
  // Inside another site's page, the link goes to that page.
  const url = (document.documentElement.classList.contains("embed") && document.referrer) || location.origin;
  const go = async () => {
    const how = await share(`Up or down? I sealed my pick on the next ${asset} round. Nobody can see a side until the round ends. Pick yours before it starts.`, url);
    if (how === "shared") return;
    setSaid(how === "copied" ? "Link copied. Send it before the round starts" : `Send this link: ${url.replace(/^https?:\/\//, "")}`);
    setTimeout(() => setSaid(null), how === "copied" ? 2500 : 8000);
  };
  return (
    <button className="slip__invite" onClick={go}>
      {said || "Invite a friend to this round"}
    </button>
  );
}

const explain = (e) =>
  WHY[e.code] ||
  (e.unknown
    ? "Could not reach Sealed. If your pick went through, it shows up here once you are back online."
    : e.unanswered
    ? "Could not reach Sealed, so nothing was placed. Check your connection and tap again."
    : e.status >= 500
      ? "Solana did not answer just now, so nothing was placed. Tap again in a moment."
      : /reject|denied|cancel|closed/i.test(e.message || "")
        ? "You closed the wallet window. Nothing was placed."
        : e.message);

// A coin leaves the balance for the button that was tapped: a pick is paid for.
function spend(to) {
  const from = document.querySelector(".purse .coin");
  if (!from || !to || matchMedia("(prefers-reduced-motion: reduce)").matches) return 0;
  const a = from.getBoundingClientRect();
  const b = to.getBoundingClientRect();
  const el = document.createElement("i");
  el.className = "coinfly";
  el.style.left = `${a.left + a.width / 2 - 12}px`;
  el.style.top = `${a.top + a.height / 2 - 12}px`;
  document.body.appendChild(el);
  const dx = b.left + b.width / 2 - (a.left + a.width / 2);
  const dy = b.top + b.height / 2 - (a.top + a.height / 2);
  el.animate([{ transform: "translate(0, 0) scale(0.8)" }, { transform: `translate(${dx}px, ${dy}px) scale(1.15)` }], {
    duration: 340,
    easing: "cubic-bezier(.4, 0, .2, 1)",
  }).onfinish = () => el.remove();
  return 300;
}

// A chip leaves the button and lands on the stub: the pick, on its way to being sealed.
function fly(from, to, side, delay = 0) {
  if (!from || !to || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const a = from.getBoundingClientRect();
  const b = to.getBoundingClientRect();
  const el = document.createElement("i");
  el.className = `fly fly--${side}`;
  el.style.left = `${a.left + a.width / 2 - 14}px`;
  el.style.top = `${a.top + a.height / 2 - 14}px`;
  document.body.appendChild(el);
  const dx = b.left + 20 - (a.left + a.width / 2);
  const dy = b.top + b.height / 2 - (a.top + a.height / 2);
  el.animate(
    [
      { transform: "translate(0, 0) scale(1.5)" },
      { transform: `translate(${dx * 0.5}px, ${dy * 0.5 - 70}px) scale(1.25)`, offset: 0.5 },
      { transform: `translate(${dx}px, ${dy}px) scale(1)` },
    ],
    { duration: 520, delay, easing: "cubic-bezier(.3, .7, .3, 1)", fill: "backwards" },
  ).onfinish = () => el.remove();
}

// What the player already picked for this round, in words.
function picked(list) {
  const ups = list.filter((x) => x.side === "yes").length;
  const downs = list.length - ups;
  if (ups && downs) return `You picked ${ups} Up and ${downs} Down.`;
  const side = ups ? "Up" : "Down";
  return list.length === 1 ? `You picked ${side}.` : `You picked ${side} ${list.length} times.`;
}

// The next round: one question, two buttons. A tap is a sealed pick.
export default function Slip({ asset, next, length, wallet, balance, idle }) {
  const tickets = useTickets();
  const [busy, setBusy] = useState(null);
  const [note, setNote] = useState(null);
  const [consent, setConsent] = useState(null);
  const stub = useRef(null);
  const round = useRef(next);
  round.current = next;
  // A confirmation belongs to the round it was placed in.
  useEffect(() => setNote((n) => (n?.kind === "ok" ? null : n)), [next?.market]);

  const cost = Number(next?.ticket_amount || 980300);
  const mine = next ? tickets.filter((x) => x.market === next.market) : [];
  const placed = mine.filter((x) => x.state !== "sending");
  const fresh = tickets.length === 0 && (!wallet || wallet.kind === "play"); // never played on this device
  const latest = placed.reduce((a, b) => (!a || (b.created || 0) >= (a.created || 0) ? b : a), null);

  // Play dollars, and the permission to place picks from them. Returns false when it
  // stops to ask first, because the player's own wallet is about to open.
  async function ready(w, side, start, force) {
    const funded = balance?.exists && balance.balance >= cost && balance.allowance >= cost;
    if (funded && !start && !force) return true;
    const s = start || (await node.playStart(w.address));
    if (s.ready) return true;
    const asks = asksWallet(s, w.address);
    if (w.kind === "own" && asks && !start) {
      setConsent({ side, start: s });
      return false;
    }
    setNote({ kind: "info", text: w.kind === "own" && asks ? "Approve it in your wallet." : "Getting your play dollars." });
    await finishSetup(s, w.address);
    return true;
  }

  async function go(side, start = null, from = null) {
    if (busy) return;
    wake();
    sfx.tap();
    buzz();
    fly(from, stub.current, side, spend(from));
    setNote(null);
    setConsent(null);
    setBusy(side);
    const t0 = performance.now();
    try {
      const w = wallet || current() || (await playWallet());
      if (warmingUp()) {
        // The play dollars were already on their way when the tap came.
        setNote({ kind: "info", text: "Getting your play dollars." });
        await warmingUp();
      }
      if (!(await ready(w, side, start, false))) return;
      for (let attempt = 0; ; attempt++) {
        const r = round.current;
        if (!r) throw Object.assign(new Error(WHY.none), { code: "none" });
        setNote({ kind: "info", text: "Sealing your pick." });
        try {
          await placeCall(r, side, w.address);
          break;
        } catch (e) {
          // Out of play dollars or of permission: set up once more, then try again.
          if (attempt || (e.code !== "approve" && e.code !== "funds")) throw e;
          if (!(await ready(w, side, null, true))) return;
        }
      }
      sfx.seal();
      buzz(24);
      const ok = { kind: "ok", text: `Sealed in ${((performance.now() - t0) / 1000).toFixed(1)} s. Nobody can see that you picked ${sideName(side)}.` };
      setNote(ok);
      setTimeout(() => setNote((n) => (n === ok ? null : n)), 5000);
      if (balance && balance.balance - cost < 2 * cost) topUp(w.address);
    } catch (e) {
      setNote({ kind: "err", text: explain(e) });
    } finally {
      setBusy(null);
    }
  }

  const grant = consent?.start.grant || {};
  const rest = !next
    ? idle || WHY.none
    : placed.length
      ? "Your round starts when the clock hits zero. Every pick that joins grows the pot."
      : fresh
        ? balance?.exists && balance.balance >= cost
          ? `Tap one to play. It is free: you have $${money(balance.balance)} in play dollars.`
          : "Tap one to play. It is free and needs no wallet."
        : `A pick costs $${money(cost)} in play dollars. Winners split the pot.`;

  return (
    <aside className="slip" aria-label="Next round">
      <header className="slip__head">
        <h2>Next round, {length} long</h2>
        <p className="slip__q">{placed.length ? picked(placed) : `Will ${asset} go up or down?`}</p>
      </header>

      {consent ? (
        <div className="consent">
          <p>
            One approval and you are set. Your wallet will show one transaction that
            {Number(grant.mint) > 0 && (
              <>
                {" "}
                gives you <strong>${money(grant.mint)}</strong> in free play dollars and
              </>
            )}{" "}
            lets Sealed place picks from them for you
            {Number(grant.approve) > 0 && (
              <>
                , up to <strong>${money(grant.approve)}</strong>
              </>
            )}
            . After that a pick is one tap and costs you no SOL. You can revoke it in your wallet.
          </p>
          <div className="consent__row">
            <button className="btn btn--go" onClick={(e) => go(consent.side, consent.start, e.currentTarget)}>
              Continue
            </button>
            <button className="btn" onClick={() => setConsent(null)}>
              Not now
            </button>
          </div>
        </div>
      ) : (
        <div className="slip__btns">
          {fresh && next && <span className="slip__start">Start here</span>}
          <button className={`call call--up${busy === "yes" ? " call--busy" : ""}`} disabled={!next || !!busy} onClick={(e) => go("yes", null, e.currentTarget)}>
            <Up />
            <strong>Up</strong>
            <small>price ends higher</small>
          </button>
          <button className={`call call--down${busy === "no" ? " call--busy" : ""}`} disabled={!next || !!busy} onClick={(e) => go("no", null, e.currentTarget)}>
            <Down />
            <strong>Down</strong>
            <small>price ends lower</small>
          </button>
        </div>
      )}

      <p className={`slip__note${note ? ` slip__note--${note.kind}` : ""}`} aria-live="polite">
        {note?.text || rest}
        {!note && latest && onChain(latest.bet_tx) && (
          <>
            {" "}
            <a href={tx(latest.bet_tx)} target="_blank" rel="noreferrer">
              See what Solana recorded
            </a>
          </>
        )}
      </p>
      {next && placed.length > 0 && !consent && !busy && <Invite asset={asset} />}

      <div className="slip__stub" ref={stub}>
        {mine.length ? (
          <div className="slip__mine">
            <span>Your picks</span>
            <ul>
              {mine.map((x) => (
                <li key={x.commitment} className={`chip chip--mine chip--${x.side}${x.state === "sending" ? " chip--pending" : ""}`}>
                  <Arrow side={x.side} />
                </li>
              ))}
            </ul>
          </div>
        ) : (
          <span className="slip__hint">Your picks show up here.</span>
        )}
        {next && (
          <span className="slip__pot">
            Prize pot <strong key={next.pot}>${money(next.pot)}</strong>
          </span>
        )}
      </div>
    </aside>
  );
}
