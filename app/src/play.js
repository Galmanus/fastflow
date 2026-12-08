// Playing: the one-time setup, and one sealed call per tap.
import { useCallback, useEffect, useState } from "react";
import { node, practice } from "./node.js";
import { falcon } from "./falcon.js";
import { signTransaction, signers, message, current, playWallet } from "./wallet.js";
import { load, upsert, remove, deviceKey, keyOf } from "./tickets.js";
import { armAutoCollect } from "./autocollect.js";
import { assetOf, pubkeyHex } from "./market.js";
import { now } from "./clock.js";
import { landed, untilLanded } from "./landed.js";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export const b64 = {
  dec: (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0)),
  enc: (bytes) => {
    let s = "";
    for (const b of bytes) s += String.fromCharCode(b);
    return btoa(s);
  },
};

// The balance this device last read for a wallet, shown until the chain answers again.
const SEEN = "sealed-balance-v1";
const seenKey = (address) => `${practice() ? "practice" : "live"}:${address}`;
function recall(address) {
  try {
    const v = JSON.parse(localStorage.getItem(SEEN) || "null");
    return address && v?.key === seenKey(address) ? v.b : null;
  } catch {
    return null;
  }
}
function remember(address, b) {
  try {
    localStorage.setItem(SEEN, JSON.stringify({ key: seenKey(address), b }));
  } catch {}
}

/** The wallet's test dollars: { exists, balance, allowance, ready }, or null while not known. */
export function useBalance(wallet) {
  const address = wallet?.address;
  const [b, setB] = useState(() => recall(address));
  const refresh = useCallback(async () => {
    if (!address) return setB(null);
    try {
      const v = await node.playBalance(address);
      setB(v);
      remember(address, v);
    } catch {}
  }, [address]);
  useEffect(() => {
    setB(recall(address));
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

let warming = null;
/** The setup started by warmUp(), while it runs. A tap waits for it instead of starting its own. */
export const warmingUp = () => warming;

/**
 * For a visitor with no wallet yet: the browser wallet and its free test dollars, before any
 * tap. Quiet: when it fails, the first tap does the same work and says what went wrong.
 */
export function warmUp() {
  if (warming || practice() || current()) return;
  warming = (async () => {
    const w = await playWallet();
    const s = await node.playStart(w.address);
    if (!s.ready && s.tx) await finishSetup(s, w.address);
  })()
    .catch(() => {})
    .finally(() => (warming = null));
}

/** A top-up that needs no signature from the wallet, done quietly when test dollars run low. */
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
      const j = await node.job(r.job).catch((e) => {
        throw Object.assign(e, { sent: true }); // queued already: it may land whatever this poll says
      });
      if (j.error) throw new Error(j.error);
      if (j.stage === "done") {
        upsert({ commitment: c, state: "sealed", bet_tx: j.signature || null });
        break;
      }
      if (i > 150) throw new Error("Sealing is taking too long.");
      await sleep(300);
    }
  } catch (e) {
    // The node answered the request with a refusal: nothing was sent, forget it. Anything
    // else (no answer, a job that broke off) may still have reached the chain, so ask for a
    // while before giving the position up: its salt lives only here.
    const refused = e.code || (e.status && !e.sent);
    const fate = refused ? "no" : await untilLanded(() => node.ticket(market.market, c));
    if (fate === "no") {
      remove(c);
      throw e;
    }
    // Nobody could say: it stays on this device as "sending" and settleSending() finds out.
    if (fate === "unknown") throw Object.assign(e, { unknown: true });
    upsert({ commitment: c, state: "sealed" });
  }
  dispatchEvent(new Event("sealed-balance"));
  // The payout is armed in the background; a call never waits for it.
  arm(ticket, key, market, owner);
  return ticket;
}

/**
 * Positions left as "sending" (the tab closed mid-tap, the connection dropped): find out what
 * became of each. On chain: it is the player's, and its payout is armed. Not on chain once
 * its round has started: it never will be, forget it.
 */
export async function settleSending() {
  for (const t of load().filter((x) => x.state === "sending" && now() - (x.created || 0) > 20)) {
    let got;
    try {
      got = await node.ticket(t.market, t.commitment);
    } catch {
      continue; // still no answer: next time
    }
    if (landed(got)) {
      upsert({ commitment: t.commitment, state: "sealed" });
      const key = keyOf(t);
      if (key && t.owner && !t.auto) arm(t, key, { market: t.market, end_ts: t.end_ts }, t.owner);
    } else if (now() > (t.lock_ts || 0) + 30) remove(t.commitment);
  }
}

// A position that is not armed is only paid if the player comes back for it, so a failure
// (the ticket not yet visible to the node, the drand network not answering) is tried again.
async function arm(ticket, key, market, owner) {
  for (const wait of [0, 3000, 8000, 20000]) {
    if (wait) await sleep(wait);
    try {
      return await armAutoCollect(ticket, key, market, owner);
    } catch {}
  }
  upsert({ commitment: ticket.commitment, auto: "failed" });
}
