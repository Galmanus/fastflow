import { useCallback, useEffect, useState } from "react";
import { falcon } from "../falcon.js";
import { node } from "../node.js";
import { load, upsert, backup } from "../tickets.js";
import { b58decode } from "../chain.js";
import { connect, current } from "../wallet.js";
import { clock, pubkeyHex, short, tx } from "../market.js";

// What a ticket means to its owner right now. The program's rules
// (programs/vineland-market/src/lib.rs): reveal only before the reveal window
// ends, claim only after it ends. So "Collect" reveals and signs the payout in
// one tap; the claim is sent when the window closes.
function phase(t, m, now) {
  if (t.state === "paid") return "paid";
  if (t.state === "sending" || t.state === "sealing") return "sealing";
  if (!m) return "sealed";
  if (!m.outcome) return now < m.close_ts ? "sealed" : "awaiting";
  const won = m.outcome === t.side;
  if (!won) return "lost";
  if (t.state === "revealed") return now >= m.reveal_end_ts ? "claimable" : "collected";
  return now < m.reveal_end_ts ? "won" : "expired";
}

// Winnings go to the connected wallet (Solflare first), or one the user connects now.
async function walletAddress() {
  const w = current() || (await connect());
  return w?.address || null;
}

function Ticket({ t, m, now, refresh }) {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState(null);
  const [asking, setAsking] = useState(false);
  const [addr, setAddr] = useState("");
  const p = phase(t, m, now);

  const collect = async (owner) => {
    setBusy(true);
    setErr(null);
    try {
      const f = await falcon();
      const { token_account } = await node.destination(owner);
      const sig = f.sign_payout(t.sk, pubkeyHex(t.market), t.commitment, pubkeyHex(token_account));
      const r = await node.reveal(t.commitment, { market: t.market, side: t.side === "yes" ? 1 : 0, salt: t.salt, key_hash: t.key_hash });
      upsert({ commitment: t.commitment, state: "revealed", owner, destination: token_account, payout_sig: sig, reveal_tx: r.signature || r.tx });
      refresh();
    } catch (e) {
      setErr(e.message);
    }
    setBusy(false);
  };

  const pay = useCallback(async () => {
    setBusy(true);
    try {
      const r = await node.claim(t.commitment, { market: t.market, vk: t.vk, destination: t.destination, sig: t.payout_sig });
      upsert({ commitment: t.commitment, state: "paid", claim_tx: r.signature || r.tx });
      refresh();
    } catch (e) {
      setErr(e.message);
    }
    setBusy(false);
  }, [t, refresh]);

  useEffect(() => {
    if (p === "claimable" && !busy && !err) pay();
  }, [p, busy, err, pay]);

  const useWallet = async () => {
    try {
      const a = await walletAddress();
      if (a) return collect(a);
    } catch {}
    setAsking(true);
  };

  const pasted = (() => {
    try {
      return b58decode(addr.trim()).length === 32;
    } catch {
      return false;
    }
  })();

  const line = {
    sealing: t.mode === "fast" ? "Sealing." : "Sealing. Untraceable bets take a few minutes.",
    sealed: m ? `Sealed. Resolves in ${clock(m.close_ts - now)}.` : "Sealed.",
    awaiting: "Sealed. Checking the price.",
    won: `You won. Collect within ${clock(m?.reveal_end_ts - now)}.`,
    collected: `Collected. Arrives in ${short(t.owner)} in ${clock(m?.reveal_end_ts - now)}.`,
    claimable: "Paying out now.",
    paid: `Paid to ${short(t.owner)}.`,
    lost: "Not this time. Your side stays sealed forever.",
    expired: "Won, but the window to collect has closed.",
  }[p];

  return (
    <li className={`ticket ticket--${p}`}>
      <div className="ticket__main">
        <p className="ticket__q">{t.question}</p>
        <p className="ticket__line">
          You picked <strong>{t.side === "yes" ? "Yes" : "No"}</strong>. {line}
        </p>
        {err && <p className="ticket__err">{err}</p>}
        {(t.bet_tx || t.reveal_tx || t.claim_tx) && (
          <p className="ticket__links">
            {t.bet_tx && <a href={tx(t.bet_tx)} target="_blank" rel="noreferrer">Bet on Solana</a>}
            {t.reveal_tx && <a href={tx(t.reveal_tx)} target="_blank" rel="noreferrer">Reveal on Solana</a>}
            {t.claim_tx && <a href={tx(t.claim_tx)} target="_blank" rel="noreferrer">Payout on Solana</a>}
          </p>
        )}
      </div>
      {p === "won" && !asking && (
        <button className="cta cta--small" disabled={busy} onClick={useWallet}>
          {busy ? "Collecting" : current() ? `Collect to ${short(current().address)}` : "Collect to Solflare"}
        </button>
      )}
      {p === "won" && asking && (
        <form
          className="paste"
          onSubmit={(e) => {
            e.preventDefault();
            if (pasted) collect(addr.trim());
          }}
        >
          <label htmlFor={`a-${t.commitment}`}>Solana address to pay</label>
          <input id={`a-${t.commitment}`} value={addr} onChange={(e) => setAddr(e.target.value)} placeholder="Your wallet address" autoComplete="off" spellCheck="false" />
          <button className="cta cta--small" disabled={!pasted || busy}>
            Collect
          </button>
        </form>
      )}
    </li>
  );
}

export default function YourBets({ markets, tick }) {
  const [list, setList] = useState(load);
  const [now, setNow] = useState(() => Date.now() / 1000);
  const refresh = useCallback(() => setList(load()), []);

  useEffect(refresh, [tick, refresh]);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(t);
  }, []);

  // Tickets still sealing when the page closed: ask the node how far they got.
  useEffect(() => {
    const pending = list.filter((t) => t.state === "sealing" && t.job);
    if (!pending.length) return;
    const iv = setInterval(async () => {
      for (const t of pending) {
        try {
          const j = await node.job(t.job);
          if (j.stage === "done") upsert({ commitment: t.commitment, state: "sealed" });
        } catch {}
      }
      refresh();
    }, 4000);
    return () => clearInterval(iv);
  }, [list, refresh]);

  if (!list.length) return null;
  const byMarket = Object.fromEntries((markets || []).map((m) => [m.market, m]));
  return (
    <section className="band band--grey" id="your-bets">
      <div className="wrap">
        <h2 className="head">Your bets</h2>
        <p className="sub">
          Kept on this device only. Your key, your side and your salt never left it.{" "}
          <button className="link" onClick={backup}>
            Save a backup
          </button>
        </p>
        <ul className="tickets">
          {list.map((t) => (
            <Ticket key={t.commitment} t={t} m={byMarket[t.market]} now={now} refresh={refresh} />
          ))}
        </ul>
      </div>
    </section>
  );
}

