import { useEffect, useRef, useState } from "react";
import { node } from "../node.js";
import { money, sideName, onChain, tx, payRange, lots, quick, book } from "../market.js";
import { useTickets } from "../tickets.js";
import { current, playWallet } from "../wallet.js";
import { asksWallet, finishSetup, placeCall, topUp, warmingUp } from "../play.js";
import { sfx, wake, buzz } from "../sfx.js";
import { Up, Down, Arrow } from "./icons.jsx";
import Book from "./Book.jsx";
import Invite from "./Invite.jsx";

// How many positions one tap opens.
// Quick amounts, in dollars. An order fills whole positions, each one its own transaction;
// they go to the node a few at a time, because its queue is short. Ten is what one order
// lands before a short round locks (measured: 5 in 7.3 s; 20 were tried and 4 landed).
const MOST = 10;
const BATCH = 5;

const WHY = {
  locked: "That round just started, so your order was not placed. Tap again for the next one.",
  funds: "You are out of test dollars. Tap again in a moment.",
  none: "No round is open right now.",
};
const explain = (e) =>
  WHY[e.code] ||
  (e.unknown
    ? "Could not reach fastflow. If your position went through, it shows up here once you are back online."
    : e.unanswered
    ? "Could not reach fastflow, so nothing was placed. Check your connection and tap again."
    : e.status >= 500
      ? "Solana did not answer just now, so nothing was placed. Tap again in a moment."
      : /reject|denied|cancel|closed/i.test(e.message || "")
        ? "You closed the wallet window. Nothing was placed."
        : e.message);

// A coin leaves the balance for the button that was tapped: a position is paid for.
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

// A chip leaves the button and lands on the stub: the position, on its way to being sealed.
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
  if (ups && downs) return `Your positions: ${ups} long, ${downs} short.`;
  const side = ups ? "long" : "short";
  return list.length === 1 ? `Your position: ${side}.` : `Your position: ${list.length} ${side}.`;
}

// The next round: one question, two buttons. A tap is a sealed position.
export default function Slip({ asset, next, length, wallet, balance, idle }) {
  const tickets = useTickets();
  const [busy, setBusy] = useState(null);
  const [note, setNote] = useState(null);
  const [consent, setConsent] = useState(null);
  const [amount, setAmount] = useState("1");
  const stub = useRef(null);
  const round = useRef(next);
  round.current = next;
  // A confirmation belongs to the round it was placed in.
  useEffect(() => setNote((n) => (n?.kind === "ok" ? null : n)), [next?.market]);

  // Between rounds there is no next market to read the size from: the last one seen holds.
  const sized = useRef(100_000_000);
  if (next?.ticket_amount) sized.current = Number(next.ticket_amount);
  const cost = sized.current;
  const chips = quick(cost);
  // The amount starts at one position of this market's size.
  useEffect(() => setAmount(String(chips[0])), [cost]);
  // The most one order can fill: what the balance covers, and never more than MOST.
  const cap = Math.max(1, Math.min(MOST, balance?.exists && balance.balance >= cost ? Math.floor(balance.balance / cost) : MOST));
  const size = lots(amount, cost, cap);
  const mine = next ? tickets.filter((x) => x.market === next.market) : [];
  const placed = mine.filter((x) => x.state !== "sending");
  const fresh = tickets.length === 0 && (!wallet || wallet.kind === "play"); // never played on this device
  const latest = placed.reduce((a, b) => (!a || (b.created || 0) >= (a.created || 0) ? b : a), null);

  // Play dollars, and the permission to place positions from them. Returns false when it
  // stops to ask first, because the player's own wallet is about to open.
  async function ready(w, side, start, force) {
    const funded = balance?.exists && balance.balance >= cost * size && balance.allowance >= cost * size;
    if (funded && !start && !force) return true;
    const s = start || (await node.playStart(w.address));
    if (s.ready) return true;
    const asks = asksWallet(s, w.address);
    if (w.kind === "own" && asks && !start) {
      setConsent({ side, start: s });
      return false;
    }
    setNote({ kind: "info", text: w.kind === "own" && asks ? "Approve it in your wallet." : "Getting your test dollars." });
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
        // The test dollars were already on their way when the tap came.
        setNote({ kind: "info", text: "Getting your test dollars." });
        await warmingUp();
      }
      if (!(await ready(w, side, start, false))) return;
      let sealed = 0;
      for (let attempt = 0; ; attempt++) {
        const r = round.current;
        if (!r) throw Object.assign(new Error(WHY.none), { code: "none" });
        setNote({ kind: "info", text: size > 1 ? `Sealing ${size} positions.` : "Sealing your position." });
        // Each position is its own seal and its own transaction; they go out together.
        let sent = [];
        for (let i = 0; i < size; i += BATCH)
          sent = sent.concat(await Promise.allSettled(Array.from({ length: Math.min(BATCH, size - i) }, () => placeCall(r, side, w.address))));
        sealed = sent.filter((x) => x.status === "fulfilled").length;
        if (sealed) break;
        const e = sent[0].reason;
        // Out of test dollars or of permission: set up once more, then try again.
        if (attempt || (e.code !== "approve" && e.code !== "funds")) throw e;
        if (!(await ready(w, side, null, true))) return;
      }
      sfx.seal();
      buzz(24);
      const took = ((performance.now() - t0) / 1000).toFixed(1);
      const ok = {
        kind: "ok",
        text:
          sealed < size
            ? `${sealed} of ${size} sealed in ${took} s. The rest did not go through and cost nothing.`
            : `Sealed in ${took} s. Nobody can see that you went ${sideName(side).toLowerCase()}.`,
      };
      setNote(ok);
      setTimeout(() => setNote((n) => (n === ok ? null : n)), 5000);
      if (balance && balance.balance - cost * sealed < 5 * cost) topUp(w.address);
    } catch (e) {
      setNote({ kind: "err", text: explain(e) });
    } finally {
      setBusy(null);
    }
  }

  // What being right pays back, as the book stands now: for the positions already held,
  // else for the tap about to be made. The pool is split between winners nobody can count.
  let pays = null;
  if (next && Number(next.pot) > 0) {
    const held = { yes: placed.filter((x) => x.side === "yes").length, no: placed.filter((x) => x.side === "no").length };
    // an order is in the pool before the next reading of the market says so
    const { pool, count, seed } = book(next, placed.length);
    if (placed.length)
      pays = ["yes", "no"]
        .filter((side) => held[side])
        .map((side) => ({ side, n: held[side], range: payRange(pool, count, seed, held[side], held[side === "yes" ? "no" : "yes"]) }));
    else pays = [{ side: null, n: size, range: payRange(pool + size * cost, count + size, seed, size, 0) }];
  }
  const back = ([lo, hi]) => (lo === hi ? `$${money(lo)}` : `$${money(lo)} to $${money(hi)}`);

  const grant = consent?.start.grant || {};
  const rest = !next
    ? idle || WHY.none
    : placed.length
      ? "Sealed. Your round starts when the clock hits zero."
      : fresh
        ? balance?.exists && balance.balance >= cost
          ? `Tap one to take a position. It is free: you have $${money(balance.balance)} in test dollars.`
          : "Tap one to take a position. It is free and needs no wallet."
        : `A position costs $${money(cost)} in test dollars. The pool settles to the correct side.`;

  return (
    <aside className="slip" aria-label="Order ticket">
      <header className="slip__head">
        <h2>Next round, {length} long</h2>
        <p className="slip__q">{placed.length ? picked(placed) : `${asset}: higher or lower?`}</p>
      </header>

      {consent ? (
        <div className="consent">
          <p>
            One approval and you are set. Your wallet will show one transaction that
            {Number(grant.mint) > 0 && (
              <>
                {" "}
                gives you <strong>${money(grant.mint)}</strong> in free test dollars and
              </>
            )}{" "}
            lets fastflow open positions from them for you
            {Number(grant.approve) > 0 && (
              <>
                , up to <strong>${money(grant.approve)}</strong>
              </>
            )}
            . After that a position is one tap and costs you no SOL. You can revoke it in your wallet.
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
        <>
          <div className="ticket">
            <label className="amount">
              <span className="sr-only">Amount</span>
              <span className="amount__box">
                <i aria-hidden="true">$</i>
                <input
                  inputMode="decimal"
                  autoComplete="off"
                  aria-label="Amount in test dollars"
                  value={amount}
                  disabled={!!busy}
                  onFocus={(ev) => ev.target.select()}
                  onChange={(ev) => setAmount(ev.target.value.replace(/[^\d.,]/g, "").slice(0, 8))}
                />
              </span>
            </label>
            <div className="pick pick--size" role="group" aria-label="Quick amounts">
              {chips.map((d) => (
                <button key={d} className={lots(String(d), cost, cap) === size ? "is-on" : ""} disabled={!!busy} onClick={() => setAmount(String(d))}>
                  ${d.toLocaleString("en-US")}
                </button>
              ))}
            </div>
          </div>
          <p className="ticket__pays">
            {pays?.[0].side ? (
              pays.map((x) => `If it closes ${x.side === "yes" ? "higher" : "lower"}: ${back(x.range)} back for $${money(x.n * cost)} in.`).join(" ")
            ) : !size ? (
              `The smallest order is $${money(cost)}.`
            ) : (
              <>
                ${money(cost * size)} in, {size === 1 ? "1 position" : `${size} positions`}
                {size === cap && lots(amount, cost, 1e6) > cap ? ", the most one order fills today" : ""}.{" "}
                {pays && <strong>Pays {back(pays[0].range)} on the correct side.</strong>}
              </>
            )}
          </p>
          <div className="slip__btns">
            {fresh && next && <span className="slip__start">Start here</span>}
          <button className={`call call--up${busy === "yes" ? " call--busy" : ""}`} disabled={!next || !!busy || !size} onClick={(e) => go("yes", null, e.currentTarget)}>
            <Up />
            <strong>Buy</strong>
            <small>Long: closes higher</small>
          </button>
          <button className={`call call--down${busy === "no" ? " call--busy" : ""}`} disabled={!next || !!busy || !size} onClick={(e) => go("no", null, e.currentTarget)}>
            <Down />
            <strong>Sell</strong>
            <small>Short: closes lower</small>
          </button>
          </div>
        </>
      )}

      <p className={`slip__note${note ? ` slip__note--${note.kind}` : ""}`} aria-live="polite">
        {note?.text || rest}
      </p>
      {next && !consent && <Book round={next} mine={mine} cost={cost} />}

      <div className="slip__stub" ref={stub}>
        {next && !consent ? <Invite asset={asset} secs={Number(next.round_secs)} /> : <span className="slip__hint">Sides open when the round ends.</span>}
        {next && (
          <span className="slip__pot">
            Pool <strong key={next.pot}>${money(next.pot)}</strong>
          </span>
        )}
      </div>
    </aside>
  );
}
