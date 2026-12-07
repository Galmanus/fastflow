import { useEffect, useState } from "react";
import { node } from "../node.js";
import { load, upsert } from "../tickets.js";
import { tx } from "../market.js";
import { confetti } from "../confetti.js";

// Watches this device's auto-collect tickets. When the node pays one, it
// celebrates once and links the payout transaction.
export default function WinToast() {
  const [win, setWin] = useState(null);
  useEffect(() => {
    let alive = true;
    const check = async () => {
      const waiting = load().filter((t) => t.auto && !["paid", "lost", "failed"].includes(t.auto));
      for (const t of waiting) {
        try {
          const s = await node.autoStatus(t.commitment);
          if (!alive || !s?.state || s.state === t.auto) continue;
          upsert({ commitment: t.commitment, auto: s.state, ...(s.claim_tx ? { state: "paid", claim_tx: s.claim_tx } : {}), ...(s.reveal_tx ? { reveal_tx: s.reveal_tx } : {}) });
          if (s.state === "paid") {
            setWin({ ...t, claim_tx: s.claim_tx });
            confetti({ count: 220, spread: 1.3 });
          }
        } catch {}
      }
    };
    check();
    const iv = setInterval(check, 10000);
    return () => {
      alive = false;
      clearInterval(iv);
    };
  }, []);
  if (!win) return null;
  return (
    <div className="win" role="status">
      <p className="win__title">You won.</p>
      <p className="win__body">
        Your {win.side === "yes" ? "Yes" : "No"} on “{win.question}” paid out. It's in your wallet.
      </p>
      <div className="win__actions">
        {win.claim_tx && (
          <a href={tx(win.claim_tx)} target="_blank" rel="noreferrer">
            See the payout on Solana
          </a>
        )}
        <button className="link" onClick={() => setWin(null)}>
          Close
        </button>
      </div>
    </div>
  );
}
