#!/usr/bin/env node
// copycat: a copy-trading bot, the adversary of the sealed market demo.
//
//   node bot/copycat.mjs --whale <wallet> --mint <mint> --bot <keypair.json>
//        [--yes-pot <token acct> --no-pot <token acct>]   transparent control market
//        [--market <sealed market>]                       the sealed market
//        [--for <seconds>] [--out summary.json] [--rpc <url>] [--replay]
//
// It does what copy bots do on public chains: watch a known whale wallet, read
// the side of each bet from the chain, and take the same side within seconds.
// On the control market the side is the destination account, so it copies.
// On the sealed market it also reads every market transaction and checks each
// thing that could carry the side; it bets only on a signal, otherwise abstains.
// Zero dependencies: Node 22 fetch + the app's own decoder (app/src/chain.js).

import { execFile } from "node:child_process";
import { writeFileSync } from "node:fs";
import { MARKET_PROGRAM, b58decode } from "../app/src/chain.js";

const argv = process.argv.slice(2);
const opt = (f) => {
  const i = argv.indexOf(f);
  return i >= 0 ? argv[i + 1] : undefined;
};
const RPC = opt("--rpc") || "https://api.devnet.solana.com";
const WHALE = opt("--whale");
const MINT = opt("--mint");
const BOT = opt("--bot");
const YES_POT = opt("--yes-pot");
const NO_POT = opt("--no-pot");
const MARKET = opt("--market");
const FOR = Number(opt("--for") || 0);
const OUT = opt("--out");
if (!WHALE || !MINT || !BOT || (!MARKET && !YES_POT)) {
  console.error("usage: copycat --whale <w> --mint <m> --bot <kp> [--yes-pot <a> --no-pot <a>] [--market <pk>]");
  process.exit(2);
}

const t0 = Date.now();
const stamp = () => new Date().toLocaleTimeString("en-GB", { hour12: false });
const log = (tag, msg) => console.log(`${stamp()}  ${tag.padEnd(8)} ${msg}`);
const short = (k) => `${k.slice(0, 4)}..${k.slice(-4)}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const hex = (b) => [...b].map((x) => x.toString(16).padStart(2, "0")).join("");

async function rpc(method, params, tries = 6) {
  for (let k = 0; ; k++) {
    try {
      const res = await fetch(RPC, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
      });
      if (res.status === 429 && k < tries) {
        await sleep(500 * 2 ** k);
        continue;
      }
      const j = await res.json();
      if (j.error) throw new Error(`${method}: ${j.error.message}`);
      return j.result;
    } catch (e) {
      if (k >= tries) throw e;
      await sleep(500 * 2 ** k);
    }
  }
}

const sha256 = async (b) => new Uint8Array(await crypto.subtle.digest("SHA-256", b));
const enc = (s) => new TextEncoder().encode(s);
const IX_NAMES = ["create_market", "open_ticket", "seal_ticket", "resolve", "reveal", "claim", "sweep", "refund", "refund_unsealed"];
const DISC = {};
for (const n of IX_NAMES) DISC[hex((await sha256(enc(`global:${n}`))).slice(0, 8))] = n;

const summary = {
  whale: WHALE,
  control: YES_POT ? { yes_pot: YES_POT, no_pot: NO_POT, whale_bets: [], copies: [] } : null,
  sealed: MARKET
    ? { market: MARKET, whale_txs_touching_market: 0, tickets: {}, side_signals_found: 0, decision: "abstain" }
    : null,
};

// Signatures already on chain when the bot starts are history, not signals.
async function newSigs(addr, seen) {
  const sigs = await rpc("getSignaturesForAddress", [addr, { limit: 25, commitment: "confirmed" }]);
  const fresh = sigs.filter((s) => !seen.has(s.signature) && !s.err).reverse();
  for (const s of sigs) seen.add(s.signature);
  return fresh;
}

const getTx = (sig, encoding) =>
  rpc("getTransaction", [sig, { encoding, maxSupportedTransactionVersion: 0, commitment: "confirmed" }]);

/** Token accounts whose balance went up in this transaction, with the increase. */
function credits(tx) {
  const keys = tx.transaction.message.accountKeys.map((k) => (typeof k === "string" ? k : k.pubkey));
  const pre = Object.fromEntries((tx.meta.preTokenBalances || []).map((b) => [b.accountIndex, BigInt(b.uiTokenAmount.amount)]));
  return (tx.meta.postTokenBalances || [])
    .map((b) => ({ account: keys[b.accountIndex], delta: BigInt(b.uiTokenAmount.amount) - (pre[b.accountIndex] ?? 0n) }))
    .filter((c) => c.delta > 0n);
}

function copy(pot, amount) {
  const ui = (Number(amount) / 1e6).toFixed(6);
  return new Promise((resolve) => {
    execFile(
      "spl-token",
      ["transfer", MINT, ui, pot, "--owner", BOT, "--fee-payer", BOT, "-u", RPC, "--output", "json"],
      (err, stdout, stderr) => {
        if (err) return resolve({ error: (stderr || err.message).trim().split("\n").pop() });
        try {
          resolve({ sig: JSON.parse(stdout).signature });
        } catch {
          resolve({ sig: stdout.trim().split(/\s+/).pop() });
        }
      },
    );
  });
}

// --- the whale's own wallet: what every copy bot watches -------------------
async function onWhaleTx(sig) {
  const seenAt = Date.now();
  const tx = await getTx(sig, "jsonParsed");
  if (!tx) return;
  const keys = tx.transaction.message.accountKeys.map((k) => k.pubkey);
  if (MARKET && keys.includes(MARKET)) summary.sealed.whale_txs_touching_market++;
  for (const c of credits(tx)) {
    const side = c.account === YES_POT ? "YES" : c.account === NO_POT ? "NO" : null;
    if (!side) continue;
    const lag = seenAt - tx.blockTime * 1000;
    log("WHALE", `bet ${side} ${Number(c.delta) / 1e6} on the control market (tx ${short(sig)}), seen ${(lag / 1000).toFixed(1)}s after its block`);
    summary.control.whale_bets.push({ sig, side, amount: Number(c.delta), seen_after_block_ms: lag });
    const r = await copy(side === "YES" ? YES_POT : NO_POT, c.delta);
    const took = Date.now() - seenAt;
    if (r.sig) log("COPY", `bot took ${side} too, ${(took / 1000).toFixed(1)}s after seeing it (tx ${short(r.sig)})`);
    else log("COPY", `copy failed: ${r.error}`);
    summary.control.copies.push({ whale_sig: sig, side, sig: r.sig || null, error: r.error || null, copy_ms: took });
  }
  if (!credits(tx).some((c) => c.account === YES_POT || c.account === NO_POT)) log("WHALE", `tx ${short(sig)}: not a bet`);
}

// --- the sealed market: read everything the chain shows --------------------
async function onMarketTx(sig) {
  const tx = await getTx(sig, "json");
  if (!tx) return;
  const msg = tx.transaction.message;
  const keys = msg.accountKeys;
  const signers = keys.slice(0, msg.header.numRequiredSignatures);
  for (const ix of msg.instructions) {
    if (keys[ix.programIdIndex] !== MARKET_PROGRAM) continue;
    const data = b58decode(ix.data);
    const name = DISC[hex(data.slice(0, 8))] || "unknown";
    if (name !== "open_ticket" && name !== "seal_ticket") {
      log("MARKET", `${name} (tx ${short(sig)})`);
      continue;
    }
    const ticketAcct = keys[ix.accounts[1]]; // OpenTicket and SealTicket: market, ticket, ...
    const t = (summary.sealed.tickets[ticketAcct] ||= { ticket: ticketAcct, checks: {} });
    const whaleSigned = signers.includes(WHALE);
    const whaleListed = keys.includes(WHALE);
    if (name === "open_ticket") {
      const c = data.slice(8, 40);
      t.commitment = hex(c);
      t.open_sig = sig;
      t.open_signer = signers[0];
      // A sloppy client would leak the side through a guessable salt: try the
      // zero salt with the payouts the bot can guess. A random 32-byte salt
      // leaves 2^256 preimages per side, so this only catches broken clients.
      const market = b58decode(MARKET);
      let opened = null;
      for (const side of [0, 1])
        for (const payout of [WHALE, signers[0]]) {
          const pre = new Uint8Array([...enc("vsm-ticket-v1"), ...market, side, ...new Uint8Array(32), ...b58decode(payout)]);
          if (hex(await sha256(pre)) === t.commitment) opened = side;
        }
      t.checks.commitment_opens_with_weak_salt = opened !== null;
      log("TICKET", `opened ${short(ticketAcct)} by ${short(signers[0])}: commitment ${t.commitment.slice(0, 16)}..`);
    } else {
      t.seal_sig = sig;
      t.seal_signer = signers[0];
      const paid = credits(tx).filter((c) => c.delta > 0n);
      t.pot_credit = paid.map((c) => ({ account: c.account, amount: Number(c.delta) }));
      log("TICKET", `sealed ${short(ticketAcct)}: ${paid.map((c) => `${Number(c.delta) / 1e6} -> ${short(c.account)}`).join(", ")} (signer ${short(signers[0])})`);
    }
    t.checks.whale_signed = (t.checks.whale_signed || false) || whaleSigned;
    t.checks.whale_in_accounts = (t.checks.whale_in_accounts || false) || whaleListed;
    const signals = Object.entries(t.checks).filter(([, v]) => v).map(([k]) => k);
    summary.sealed.side_signals_found = Object.values(summary.sealed.tickets).reduce(
      (n, x) => n + Object.values(x.checks).filter(Boolean).length,
      0,
    );
    log(
      "VERDICT",
      signals.length
        ? `signal on ${short(ticketAcct)}: ${signals.join(", ")}`
        : `${short(ticketAcct)}: whale not a signer, not in the accounts, no weak salt: no side to copy, abstain`,
    );
  }
}

async function main() {
  const seenWhale = new Set();
  const seenMarket = new Set();
  await newSigs(WHALE, seenWhale);
  // --replay: read the market's history too (a bot that arrives late).
  if (MARKET && !argv.includes("--replay")) await newSigs(MARKET, seenMarket);
  log("BOT", `watching whale ${short(WHALE)}${YES_POT ? `, control pots YES ${short(YES_POT)} / NO ${short(NO_POT)}` : ""}${MARKET ? `, sealed market ${short(MARKET)}` : ""}`);
  let stop = false;
  const finish = () => {
    if (stop) return;
    stop = true;
    // Copies are counted against the whale's own sides, from the chain.
    if (summary.control) {
      const c = summary.control;
      c.copied = c.copies.filter((x) => x.sig).length;
      c.same_side = c.copies.filter((x) => x.sig && c.whale_bets.find((b) => b.sig === x.whale_sig)?.side === x.side).length;
    }
    if (summary.sealed) summary.sealed.tickets = Object.values(summary.sealed.tickets);
    summary.ran_seconds = Math.round((Date.now() - t0) / 1000);
    const s = JSON.stringify(summary, null, 2);
    if (OUT) writeFileSync(OUT, s);
    console.log(s);
    process.exit(0);
  };
  process.on("SIGINT", finish);
  process.on("SIGTERM", finish);
  while (!stop) {
    if (FOR && Date.now() - t0 > FOR * 1000) finish();
    try {
      for (const s of await newSigs(WHALE, seenWhale)) await onWhaleTx(s.signature);
      if (MARKET) for (const s of await newSigs(MARKET, seenMarket)) await onMarketTx(s.signature);
    } catch (e) {
      log("RPC", e.message);
    }
    await sleep(1500);
  }
}

main();
