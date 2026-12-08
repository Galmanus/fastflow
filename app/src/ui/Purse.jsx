import { useEffect, useRef, useState } from "react";
import { money, short, addr } from "../market.js";
import { connectOwn, disconnectOwn, ownWallets, sameWallet, playWallet } from "../wallet.js";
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

// The trader's wallet, top right: the test dollars, the number that moves when a position is
// paid, and the choice of wallet (the one this browser makes, Phantom, Solflare, any other found).
export default function Purse({ wallet, balance, live, embed }) {
  const [open, setOpen] = useState(false);
  const [sound, setS] = useState(soundOn);
  const [gain, setGain] = useState(null);
  const [say, setSay] = useState(null);
  // Not read yet is not zero: nothing is shown until the chain (or this device's memory) says.
  const units = !wallet || !balance ? null : balance.exists ? balance.balance : 0;
  const shown = useCount(units);
  const prev = useRef(units);
  const root = useRef(null);
  const [list, setList] = useState(ownWallets);
  useEffect(() => {
    const on = () => setList(ownWallets());
    addEventListener("sealed-wallets", on);
    on();
    return () => removeEventListener("sealed-wallets", on);
  }, [open]);
  // The market framed in another page cannot reach an extension: the app itself can.
  const app = `${location.origin}/app${location.search.replace(/([?&])embed=1&?/, "$1").replace(/[?&]$/, "")}`;
  const connect = async (w) => {
    setSay(null);
    try {
      if (await connectOwn({ id: w.id })) return setOpen(false);
      setSay(`${w.name} did not answer. Open it and try again.`);
    } catch (e) {
      setSay(/reject|denied|cancel|closed/i.test(e?.message || "") ? `You closed the ${w.name} window, so nothing changed.` : `${w.name} did not connect: ${e?.message || "no reason given"}.`);
    }
  };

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
      ) : (
        <button className="connect" aria-expanded={open} onClick={() => setOpen(!open)}>
          Connect wallet
        </button>
      )}
      {open && (
        <div className="purse__menu">
          <p>
            {!wallet
              ? "Choose a wallet. Everything here is on Solana's test network, in test dollars."
              : wallet.kind === "play"
                ? "Your wallet lives in this browser. It holds test dollars on Solana's test network, nothing of value."
                : `${wallet.name} is connected. Positions are opened from its test dollars on Solana's test network.`}
          </p>
          <ul className="wallets">
            <li>
              <span>
                <b>Browser wallet</b>
                <small>Made in this browser. Nothing to install.</small>
              </span>
              {wallet?.kind === "play" ? (
                <em>In use</em>
              ) : (
                <button
                  onClick={() => {
                    setOpen(false);
                    playWallet().catch(() => {});
                  }}
                >
                  Use
                </button>
              )}
            </li>
            {list.map((w) => (
              <li key={w.id}>
                <span>
                  <b>
                    {w.icon && <img src={w.icon} alt="" />}
                    {w.name}
                  </b>
                  <small>{w.found ? "Found in this browser." : embed ? "Connects in the app itself." : w.open ? `Opens this page inside the ${w.name} app.` : "Not in this browser yet."}</small>
                </span>
                {sameWallet(wallet, w) ? (
                  <em>In use</em>
                ) : w.found ? (
                  <button onClick={() => connect(w)}>Connect</button>
                ) : embed ? (
                  <a href={app} target="_top">
                    Open the app
                  </a>
                ) : w.open ? (
                  <a href={w.open}>Open in {w.name}</a>
                ) : (
                  <a href={w.get} target="_blank" rel="noreferrer">
                    Get {w.name}
                  </a>
                )}
              </li>
            ))}
          </ul>
          {say && <p className="purse__say">{say}</p>}
          {live && wallet && balance?.exists && (
            <a href={addr(balance.token_account)} target="_blank" rel="noreferrer">
              See the balance on Solana
            </a>
          )}
          {wallet?.kind === "own" && (
            <button
              onClick={() => {
                setOpen(false);
                disconnectOwn();
              }}
            >
              Disconnect
            </button>
          )}
        </div>
      )}
    </div>
  );
}
