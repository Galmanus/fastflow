// Two ways to hold play dollars, one interface.
//
//   The play wallet: an Ed25519 key this browser makes on the first tap (WebCrypto), so
//   anyone can play in seconds with nothing installed. It holds devnet play money only.
//
//   Your own wallet: Solflare first, then Phantom, then any Wallet Standard wallet.
//   Discovery follows the Wallet Standard events (the protocol of @wallet-standard/app
//   1.1.0, lib/esm/wallets.js) without the dependency.
import { useEffect, useState } from "react";
import { b58encode } from "./chain.js";
import { practice } from "./node.js";

const KEY = "sealed-wallet"; // the wallet in use: { kind: "play" | "own", address, name }
const PLAY = "sealed-play-wallet"; // the play wallet: { address, jwk }
const CHAIN = "solana:devnet";

const read = (k) => {
  try {
    return JSON.parse(localStorage.getItem(k));
  } catch {
    return null;
  }
};
const announce = () => dispatchEvent(new Event("sealed-wallet"));
const asPlay = (p) => ({ kind: "play", address: p.address, name: "Play wallet" });

/** A legacy Solana transaction: who has to sign it, and who already has. */
export function signers(tx) {
  const n = tx[0];
  const msg = 1 + 64 * n;
  const required = tx[msg];
  return Array.from({ length: required }, (_, i) => ({
    key: b58encode(tx.subarray(msg + 4 + 32 * i, msg + 36 + 32 * i)),
    signed: tx.subarray(1 + 64 * i, 65 + 64 * i).some((b) => b !== 0),
  }));
}
export const message = (tx) => tx.subarray(1 + 64 * tx[0]);

export function current() {
  // Practice never opens a real wallet: it always plays from the play wallet.
  if (practice()) {
    const p = read(PLAY);
    return p ? asPlay(p) : null;
  }
  return read(KEY);
}

export function useWallet() {
  const [w, setW] = useState(current);
  useEffect(() => {
    const on = () => setW(current());
    addEventListener("sealed-wallet", on);
    on();
    return () => removeEventListener("sealed-wallet", on);
  }, []);
  return w;
}

/** The play wallet, made on first use. */
export async function playWallet() {
  let p = read(PLAY);
  if (!p) {
    let pair;
    try {
      pair = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
    } catch {
      throw new Error("This browser cannot make a wallet of its own. Connect your own wallet instead.");
    }
    const pub = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
    p = { address: b58encode(pub), jwk: await crypto.subtle.exportKey("jwk", pair.privateKey) };
    localStorage.setItem(PLAY, JSON.stringify(p));
  }
  if (!practice()) localStorage.setItem(KEY, JSON.stringify(asPlay(p)));
  announce();
  return asPlay(p);
}

// ---- your own wallet (Wallet Standard) ----------------------------------------------
const found = [];
let listening = false;
let active = null; // { wallet, account }

function discover() {
  if (listening) return;
  listening = true;
  const api = Object.freeze({
    register: (...wallets) => {
      for (const w of wallets) if (!found.includes(w)) found.push(w);
      dispatchEvent(new Event("sealed-wallets"));
      return () => {};
    },
  });
  try {
    addEventListener("wallet-standard:register-wallet", (e) => e.detail(api));
  } catch {}
  try {
    dispatchEvent(new CustomEvent("wallet-standard:app-ready", { detail: api }));
  } catch {}
}
discover();

const usable = (w) =>
  w?.features?.["standard:connect"] && w.features["solana:signTransaction"] && (w.chains || []).some((c) => c.startsWith("solana:"));

// Solflare's extension refuses to sign anything for a site it has not reviewed ("Scam site
// detected", seen on this site on 8 Dec 2026) and gives the person no way past it. Until it
// lets the site through it is not offered: a wallet that cannot sign is not a way in.
const refuses = (w) => /solflare/i.test(w.name);

function pick() {
  const ws = found.filter(usable).filter((w) => !refuses(w));
  return ws.find((w) => /phantom/i.test(w.name)) || ws[0] || null;
}

/** What this browser has: a wallet that can be connected, and one that refuses this site. */
export const ownWallets = () => ({ usable: !!pick(), refused: found.filter(usable).some(refuses) });

// The browser wallet, if this browser has one, becomes the wallet in use.
function fallBack() {
  const p = read(PLAY);
  if (p) localStorage.setItem(KEY, JSON.stringify(asPlay(p)));
  else localStorage.removeItem(KEY);
  announce();
}

/** Connects the person's own wallet. Returns null when this browser has none that can sign here. */
export async function connectOwn() {
  const silent = arguments[0]?.silent === true;
  const w = pick();
  if (!w) {
    // A wallet remembered from an earlier visit that is no longer offered.
    if (read(KEY)?.kind === "own") fallBack();
    return null;
  }
  const r = await w.features["standard:connect"].connect(silent ? { silent: true } : undefined);
  const account = (r?.accounts?.length ? r.accounts : w.accounts)?.[0];
  if (!account) return null;
  active = { wallet: w, account };
  const v = { kind: "own", address: account.address, name: w.name };
  localStorage.setItem(KEY, JSON.stringify(v));
  announce();
  return v;
}

/** Leaves your own wallet. The play wallet, if this browser has one, takes over. */
export function disconnectOwn() {
  try {
    active?.wallet.features["standard:disconnect"]?.disconnect();
  } catch {}
  active = null;
  fallBack();
}

// A wallet remembered from the last visit reconnects quietly once it shows up.
addEventListener("sealed-wallets", () => {
  const w = read(KEY);
  if (w?.kind === "own" && !active && !practice()) connectOwn({ silent: true }).catch(() => {});
});

/** Signs a legacy transaction with the wallet in use and returns the signed bytes. */
export async function signTransaction(tx) {
  const w = current();
  if (!w) throw new Error("There is no wallet yet.");
  if (w.kind === "play") {
    const p = read(PLAY);
    const i = signers(tx).findIndex((s) => s.key === w.address);
    if (i < 0) throw new Error("This transaction does not ask for this wallet.");
    const key = await crypto.subtle.importKey("jwk", p.jwk, { name: "Ed25519" }, false, ["sign"]);
    const sig = new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, key, message(tx)));
    const out = tx.slice();
    out.set(sig, 1 + 64 * i);
    return out;
  }
  if (!active || active.account.address !== w.address) await connectOwn();
  if (!active) throw new Error("Open your wallet and try again.");
  const sign = active.wallet.features["solana:signTransaction"].signTransaction;
  let out;
  try {
    [out] = await sign({ account: active.account, transaction: tx, chain: CHAIN });
  } catch (e) {
    // A wallet that does not list devnet refuses the chain hint; the bytes are the same.
    if (!/chain/i.test(e?.message || "")) throw e;
    [out] = await sign({ account: active.account, transaction: tx });
  }
  return new Uint8Array(out.signedTransaction);
}
