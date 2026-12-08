// Two ways to hold play dollars, one interface.
//
//   The play wallet: an Ed25519 key this browser makes on the first tap (WebCrypto), so
//   anyone can play in seconds with nothing installed. It holds devnet play money only.
//
//   Your own wallet: Phantom, Solflare, or any other Wallet Standard wallet this browser
//   has. Discovery follows the Wallet Standard events (the protocol of @wallet-standard/app
//   1.1.0, lib/esm/wallets.js) without the dependency. A phone's browser has no extensions,
//   so there the page offers to open itself inside the wallet's own app.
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

// The two wallets this page names, offered whether or not this browser has them. Found: it
// connects. Not found on a phone: the page opens inside the wallet's own browser, where the
// wallet is (each wallet's documented "browse" link, read on 8 Dec 2026:
// docs.phantom.com/phantom-deeplinks/other-methods/browse and
// docs.solflare.com/solflare/technical/deeplinks/other-methods/browse). Not found on a
// computer: where to get it.
const KNOWN = [
  { id: "phantom", name: "Phantom", is: /phantom/i, get: "https://phantom.com/download", browse: "https://phantom.com/ul/browse/" },
  { id: "solflare", name: "Solflare", is: /solflare/i, get: "https://solflare.com/download", browse: "https://solflare.com/ul/v1/browse/" },
];
const PHONE = /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
// The wallet named by the link that brought the visitor here, from a wallet's own browser.
const ARRIVE = KNOWN.find((k) => k.id === new URLSearchParams(location.search).get("w"))?.id || null;

/** This page, as a link that says which wallet to connect on arrival. */
function arrival(id) {
  const u = new URL(location.href);
  if (u.pathname === "/") u.pathname = "/app";
  u.searchParams.delete("embed");
  u.searchParams.set("w", id);
  return u.toString();
}

const named = (w) => KNOWN.find((k) => k.is.test(w.name));
const wanted = (id) => {
  const k = KNOWN.find((x) => x.id === id);
  return found.filter(usable).find((w) => (k ? k.is.test(w.name) : w.name === id)) || null;
};

/**
 * The wallets a person can choose here, Phantom and Solflare first: { id, name, found, icon,
 * open, get }. `open` is set on a phone that does not have the wallet in this browser: the
 * link that opens this page inside the wallet's app. `get` is where to install it.
 */
export function ownWallets() {
  const ok = found.filter(usable);
  return [
    ...KNOWN.map((k) => {
      const w = ok.find((x) => k.is.test(x.name));
      const open = !w && PHONE ? `${k.browse}${encodeURIComponent(arrival(k.id))}?ref=${encodeURIComponent(location.origin)}` : null;
      return { id: k.id, name: k.name, found: !!w, icon: w?.icon || null, open, get: k.get };
    }),
    ...ok.filter((w) => !named(w)).map((w) => ({ id: w.name, name: w.name, found: true, icon: w.icon || null, open: null, get: null })),
  ];
}

/** True when `wallet` (the wallet in use) is the one a row of ownWallets() stands for. */
export const sameWallet = (wallet, row) => wallet?.kind === "own" && (named(wallet)?.id || wallet.name) === row.id;

/** A visitor sent here from a wallet's own browser is about to connect it: no other wallet is made meanwhile. */
export const arriving = () => !!ARRIVE && current()?.kind !== "own";

// The browser wallet, if this browser has one, becomes the wallet in use.
function fallBack() {
  const p = read(PLAY);
  if (p) localStorage.setItem(KEY, JSON.stringify(asPlay(p)));
  else localStorage.removeItem(KEY);
  announce();
}

/**
 * Connects the person's own wallet: the one named by `id` (a row of ownWallets()), or the one
 * remembered from an earlier visit. Returns null when this browser does not have it.
 */
export async function connectOwn({ id, silent } = {}) {
  const kept = read(KEY);
  const w = id ? wanted(id) : kept?.kind === "own" ? wanted(named(kept)?.id || kept.name) : null;
  if (!w) {
    // A wallet remembered from an earlier visit that this browser no longer has.
    if (!id && !silent && kept?.kind === "own") fallBack();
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

// A wallet remembered from the last visit reconnects quietly once it shows up, and a visitor
// who came through a wallet's own browser is connected to that wallet (asked once).
let asked = false;
function onWallets() {
  if (active || practice()) return;
  const w = read(KEY);
  if (w?.kind === "own") return void connectOwn({ silent: true }).catch(() => {});
  if (ARRIVE && !asked && wanted(ARRIVE)) {
    asked = true;
    connectOwn({ id: ARRIVE }).catch(() => {});
  }
}
addEventListener("sealed-wallets", onWallets);
// Wallets that registered while this file was still loading, and ones a wallet's browser adds late.
for (const ms of [0, 400, 1500, 4000]) setTimeout(onWallets, ms);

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
    if (/chain/i.test(e?.message || "")) [out] = await sign({ account: active.account, transaction: tx });
    // Solflare's extension was seen on 8 Dec 2026 refusing to sign for this site ("Scam site
    // detected": it had not reviewed the address yet). Said as it is, with what does work.
    else if (/solflare/i.test(w.name) && !/reject|denied|cancel|closed/i.test(e?.message || ""))
      throw new Error("Solflare did not sign this. It blocks sites it has not reviewed yet, and this one is new. Phantom and the browser wallet work here.");
    else throw e;
  }
  return new Uint8Array(out.signedTransaction);
}
