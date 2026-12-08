import { useCallback, useEffect, useState } from "react";
import { falcon } from "../falcon.js";
import { node } from "../node.js";
import { useNow } from "../clock.js";
import { useTickets, upsert, backup, keyOf } from "../tickets.js";
import { current, playWallet } from "../wallet.js";
import { hhmm, pubkeyHex, sideName, onChain, tx, calledOff } from "../market.js";
import { Arrow } from "./icons.jsx";

// What a position means to its owner right now. The program's rules
// (programs/vineland-market/src/lib.rs): a winner opens the position before the opening window
// ends and is paid after it. The node does both on its own; "Collect" is the way by hand.
function status(t, m, now) {
  if (t.state === "sending") return ["Sealing.", null];
  if (t.state === "paid" || t.auto === "paid") return ["Paid.", null];
  if (t.state === "refunded") return ["Called off. Your position is back in your wallet.", null];
  if (!m) return [t.result === "won" ? "Correct side." : t.result === "lost" ? "Expired. It stays sealed for good." : "Sealed.", null];
  if (calledOff(m, now)) return ["Called off: no price arrived in time. Your position is refunded on its own.", null];
  const lock = m.lock_ts ?? m.close_ts;
  const end = m.end_ts ?? m.close_ts;
  if (!m.outcome) return [now < lock ? "Sealed. Waiting for the start." : now < end ? "Live." : "Waiting for the final price.", null];
  if (t.side !== m.outcome) return ["Expired. It stays sealed for good.", null];
  if (t.state === "revealed") return [now < m.reveal_end_ts ? "Correct side. Opened, and paid when the pool settles." : "Correct side. Paying out now.", now >= m.reveal_end_ts ? "pay" : null];
  if (t.auto === "waiting" || t.auto === "revealed") return ["Correct side. Your share is on its way.", null];
  return now < m.reveal_end_ts ? ["Correct side. Collect it before the pool settles.", "collect"] : ["Correct side, but the time to collect ran out.", null];
}

function Call({ t, m, now }) {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState(null);
  const [line, act] = status(t, m, now);

  const collect = async () => {
    setBusy(true);
    setErr(null);
    try {
      const key = keyOf(t);
      if (!key) throw new Error("The key for this position is not on this device.");
      const owner = (current() || (await playWallet())).address;
      const f = await falcon();
      const { token_account } = await node.destination(owner);
      const sig = f.sign_payout(key.sk, pubkeyHex(t.market), t.commitment, pubkeyHex(token_account));
      const r = await node.reveal(t.commitment, { market: t.market, side: t.side === "yes" ? 1 : 0, salt: t.salt, key_hash: t.key_hash });
      upsert({ commitment: t.commitment, state: "revealed", owner, destination: token_account, payout_sig: sig, reveal_tx: r.signature || r.tx });
    } catch (e) {
      setErr(e.message);
    }
    setBusy(false);
  };

  const pay = useCallback(async () => {
    setBusy(true);
    try {
      const key = keyOf(t);
      const r = await node.claim(t.commitment, { market: t.market, vk: key.vk, destination: t.destination, sig: t.payout_sig });
      upsert({ commitment: t.commitment, state: "paid", claim_tx: r.signature || r.tx });
      dispatchEvent(new Event("sealed-balance"));
    } catch (e) {
      setErr(e.message);
    }
    setBusy(false);
  }, [t]);

  useEffect(() => {
    if (act === "pay" && !busy && !err && t.payout_sig) pay();
  }, [act, busy, err, pay, t.payout_sig]);

  const when = t.end_ts || t.created;
  return (
    <li className="mycall">
      <span className={`chip chip--${t.side} chip--mine`}>
        <Arrow side={t.side} />
      </span>
      <div>
        <p>
          <strong>
            {t.asset || "SOL"} {sideName(t.side)}
          </strong>
          {when ? `, the ${hhmm(when)} round. ` : ". "}
          {line}
        </p>
        {err && <p className="mycall__err">{err}</p>}
        <p className="mycall__links">
          {onChain(t.bet_tx) && (
            <a href={tx(t.bet_tx)} target="_blank" rel="noreferrer">
              The position
            </a>
          )}
          {onChain(t.reveal_tx) && (
            <a href={tx(t.reveal_tx)} target="_blank" rel="noreferrer">
              The opening
            </a>
          )}
          {onChain(t.claim_tx) && (
            <a href={tx(t.claim_tx)} target="_blank" rel="noreferrer">
              The payout
            </a>
          )}
        </p>
      </div>
      {act === "collect" && (
        <button className="btn btn--go" disabled={busy} onClick={collect}>
          {busy ? "Collecting" : "Collect"}
        </button>
      )}
    </li>
  );
}

export default function YourCalls({ markets }) {
  const list = useTickets();
  const now = useNow(1000);
  if (!list.length) return null;
  const by = Object.fromEntries((markets || []).map((m) => [m.market, m]));
  return (
    <section className="sheet__part" id="your-calls">
      <h2>Your positions</h2>
      <p className="lede">
        Kept on this device only. Your side, your salt and your key never left it.{" "}
        <button className="link" onClick={backup}>
          Save a backup
        </button>
      </p>
      <ul className="mycalls">
        {list.slice(0, 12).map((t) => (
          <Call key={t.commitment} t={t} m={by[t.market]} now={now} />
        ))}
      </ul>
    </section>
  );
}
