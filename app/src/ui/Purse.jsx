import { useEffect, useRef, useState } from "react";
import { money, short, addr } from "../market.js";
import { connectOwn, disconnectOwn, ownWallets, playWallet } from "../wallet.js";
import { soundOn, setSound, wake } from "../sfx.js";
import { Sound } from "./icons.jsx";

// A number that counts to its new value instead of jumping.
function useCount(target) {
  const [v, setV] = useState(target);
  const from = useRef(target);
  useEffect(() => {
    if (target == null || from.current == null || matchMedia("(prefers-reduced-motion: reduce)").matches) {
      from.current = target;
      return setV(target);
    }
    const a = from.current;
    const t0 = performance.now();
    let raf;
    const step = (now) => {
      const k = Math.min(1, (now - t0) / 900);
      const e = 1 - (1 - k) ** 3;
      setV(a + (target - a) * e);
      if (k < 1) raf = requestAnimationFrame(step);
      else from.current = target;
    };
    raf = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(raf);
      from.current = target;
    };
  }, [target]);
  return v;
}

// The player's test dollars, top right: the number that moves when they win.
export default function Purse({ wallet, balance, live }) {
  const [open, setOpen] = useState(false);
  const [sound, setS] = useState(soundOn);
  const [gain, setGain] = useState(null);
  const [say, setSay] = useState(null);
  // Not read yet is not zero: nothing is shown until the chain (or this device's memory) says.
  const units = !wallet || !balance ? null : balance.exists ? balance.balance : 0;
  const shown = useCount(units);
  const prev = useRef(units);
  const root = useRef(null);

  useEffect(() => {
    const was = prev.current;
    prev.current = units;
    if (was == null || units == null || units === was) return;
    setGain(units - was);
    const id = setTimeout(() => setGain(null), 2400);
    return () => clearTimeout(id);
  }, [units]);

  useEffect(() => {
    if (!open) return;
    const away = (e) => !root.current?.contains(e.target) && setOpen(false);
    addEventListener("pointerdown", away);
    return () => removeEventListener("pointerdown", away);
  }, [open]);

  return (
    <div className="nav__right" ref={root}>
      <button
        className="sound"
        aria-pressed={sound}
        aria-label={sound ? "Turn sound off" : "Turn sound on"}
        onClick={() => {
          setSound(!sound);
          setS(!sound);
          wake();
        }}
      >
        <Sound on={sound} />
      </button>
      {wallet ? (
        <button className={`purse${gain > 0 ? " purse--gain" : ""}`} aria-expanded={open} onClick={() => setOpen(!open)}>
          <i className="coin" aria-hidden="true" />
          <span className="purse__amount">{shown == null ? "\u2026" : `$${money(shown)}`}</span>
          <span className="purse__who">{wallet.kind === "play" ? "Browser wallet" : short(wallet.address)}</span>
          {gain ? (
            <span className={`purse__gain${gain < 0 ? " purse__gain--out" : ""}`} key={gain}>
              {gain > 0 ? "+" : "\u2212"}${money(Math.abs(gain))}
            </span>
          ) : null}
        </button>
      ) : null}
      {open && wallet && (
        <div className="purse__menu">
          <p>
            {wallet.kind === "play"
              ? "Your wallet lives in this browser. It holds test dollars on Solana's test network, nothing of value."
              : `${wallet.name} is connected. Positions are opened from its test dollars on Solana's test network.`}
          </p>
          {say && <p>{say}</p>}
          {live && balance?.exists && (
            <a href={addr(balance.token_account)} target="_blank" rel="noreferrer">
              See the balance on Solana
            </a>
          )}
          {wallet.kind === "play" ? (
            <button
              onClick={async () => {
                const own = await connectOwn().catch(() => null);
                if (own) return setOpen(false);
                setSay(
                  ownWallets().refused
                    ? "Solflare blocks every transaction from a site it has not reviewed yet, this one included, so it cannot be used here for now. Your browser wallet works."
                    : "No other Solana wallet was found in this browser.",
                );
              }}
            >
              Use my own wallet instead
            </button>
          ) : (
            <>
              <button
                onClick={() => {
                  setOpen(false);
                  playWallet().catch(() => {});
                }}
              >
                Use the browser wallet instead
              </button>
              <button
                onClick={() => {
                  setOpen(false);
                  disconnectOwn();
                }}
              >
                Disconnect
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
}
