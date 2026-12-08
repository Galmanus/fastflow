// Playing: the one-time setup, and one sealed call per tap.
import { useCallback, useEffect, useState } from "react";
import { node } from "./node.js";
import { falcon } from "./falcon.js";
import { signTransaction, signers, message } from "./wallet.js";
import { upsert, remove, deviceKey } from "./tickets.js";
import { armAutoCollect } from "./autocollect.js";
import { assetOf, pubkeyHex } from "./market.js";
import { now } from "./clock.js";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export const b64 = {
  dec: (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0)),
  enc: (bytes) => {
    let s = "";
    for (const b of bytes) s += String.fromCharCode(b);
    return btoa(s);
  },
};

/** The wallet's play dollars: { exists, balance, allowance, ready } or null. */
export function useBalance(wallet) {
  const [b, setB] = useState(null);
  const address = wallet?.address;
  const refresh = useCallback(async () => {
    if (!address) return setB(null);
    try {
      setB(await node.playBalance(address));
    } catch {}
  }, [address]);
  useEffect(() => {
    refresh();
    const iv = setInterval(refresh, 20000);
    addEventListener("sealed-balance", refresh);
    return () => {
      clearInterval(iv);
      removeEventListener("sealed-balance", refresh);
    };
  }, [refresh]);
  return b;
}

/** Does this setup transaction need the wallet's own signature? (A top-up alone does not.) */
export const asksWallet = (start, owner) =>
  !!start.tx && signers(b64.dec(start.tx)).some((s) => s.key === owner && !s.signed);

/** Sends the setup transaction the node prepared, signing it first when it asks for the wallet. */
export async function finishSetup(start, owner) {
  let tx = b64.dec(start.tx);
  if (asksWallet(start, owner)) {
    const signed = await signTransaction(tx);
    const same = signed.length === tx.length && message(signed).every((b, i) => b === message(tx)[i]);
    if (!same) throw new Error("Your wallet changed the transaction, so it was not sent.");
    tx = signed;
  }
  const r = await node.playSubmit(b64.enc(tx));
  dispatchEvent(new Event("sealed-balance"));
  return r;
}

/** A top-up that needs no signature from the wallet, done quietly when play dollars run low. */
export async function topUp(owner) {
  try {
    const s = await node.playStart(owner);
    if (!s.ready && s.tx && !asksWallet(s, owner)) await finishSetup(s, owner);
  } catch {}
}

/**
 * One sealed call. The side, the salt and the key are made here and stored on this device
 * before anything is sent; the node receives only the commitment.
 */
export async function placeCall(market, side, owner) {
  const f = await falcon();
  const key = deviceKey(f);
  const salt = f.random_salt();
  const c = f.commitment(pubkeyHex(market.market), side === "yes" ? 1 : 0, salt, key.key_hash);
  const ticket = {
    commitment: c,
    market: market.market,
    asset: assetOf(market),
    lock_ts: market.lock_ts,
    end_ts: market.end_ts,
    side,
    salt,
    key_hash: key.key_hash,
    owner,
    mode: "fast",
    created: Math.floor(now()),
    state: "sending",
  };
  upsert(ticket);
  try {
    const r = await node.bet(market.market, c, "fast", owner);
    for (let i = 0; ; i++) {
      const j = await node.job(r.job);
      if (j.error) throw new Error(j.error);
      if (j.stage === "done") {
        upsert({ commitment: c, state: "sealed", bet_tx: j.signature || null });
        break;
      }
      if (i > 150) throw new Error("Sealing is taking too long.");
      await sleep(300);
    }
  } catch (e) {
    // Refused before anything was sent: forget it. Otherwise ask the node whether it landed.
    const landed = e.code ? false : await node.ticket(market.market, c).then((t) => !!t?.state, () => false);
    if (!landed) {
      remove(c);
      throw e;
    }
    upsert({ commitment: c, state: "sealed" });
  }
  dispatchEvent(new Event("sealed-balance"));
  // The payout is armed in the background; a call never waits for it.
  armAutoCollect(ticket, key, market, owner).catch(() => upsert({ commitment: c, auto: "failed" }));
  return ticket;
}
