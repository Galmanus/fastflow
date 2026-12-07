import { useState } from "react";
import { placeBet, rememberJob } from "../api.js";
import { FEE_BPS, VERIFY_SECS_PER_TICKET } from "../facts.js";
import { amount } from "../format.js";
import { Clock, EyeSlash, Minus, Plus, Wallet } from "../ui/icons.jsx";
import { Button, Sheet } from "../ui/kit.jsx";

const MAX_TICKETS = 5;

// Screen 2: the bet sheet. No side is preselected: the app never nudges a side.
export default function BetSheet({ open, onClose, m, onStarted }) {
  // `?side=yes|no` preselects only for screenshots; the app itself never picks a side.
  const [side, setSide] = useState(() => {
    const s = new URLSearchParams(location.search).get("side");
    return s === "yes" || s === "no" ? s : null;
  });
  const [tickets, setTickets] = useState(1);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(null);

  const minutes = Math.round((VERIFY_SECS_PER_TICKET * tickets) / 60);

  async function seal() {
    setBusy(true);
    setError(null);
    try {
      const { job } = await placeBet(m.market, { side, tickets });
      rememberJob(job);
      onStarted(job);
      setSide(null);
      setTickets(1);
    } catch (e) {
      setError(e.message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Sheet
      open={open}
      onClose={onClose}
      title="Seal a bet"
      footer={
        <>
          {error && <p className="form-error">{error}</p>}
          <Button onClick={seal} disabled={!side || busy}>
            {busy ? "Starting your node" : side ? "Seal my bet" : "Choose a side"}
          </Button>
        </>
      }
    >
      <p className="sheet-question">{m.question}</p>

      <div className="field">
        <div className="segmented" role="radiogroup" aria-label="Your side" data-side={side || "none"}>
          <span className="segmented-thumb" aria-hidden="true" />
          {["yes", "no"].map((s) => (
            <button
              key={s}
              role="radio"
              aria-checked={side === s}
              className={side === s ? "on" : ""}
              onClick={() => setSide(s)}
            >
              {s === "yes" ? "Yes" : "No"}
            </button>
          ))}
        </div>
        <p className="field-hint">Only you will know your side until the market resolves.</p>
      </div>

      <div className="group">
        <div className="group-body">
          <div className="row">
            <span className="row-text">
              <span className="row-title">Tickets</span>
              <span className="row-sub">
                <span className="num">{amount(m.ticket_amount)}</span> each goes into the pot
              </span>
            </span>
            <div className="stepper" role="group" aria-label="Number of tickets">
              <button
                aria-label="One ticket fewer"
                disabled={tickets <= 1}
                onClick={() => setTickets((n) => Math.max(1, n - 1))}
              >
                <Minus size={16} stroke={2.4} />
              </button>
              <span className="stepper-value num" aria-live="polite">
                {tickets}
              </span>
              <button
                aria-label="One ticket more"
                disabled={tickets >= MAX_TICKETS}
                onClick={() => setTickets((n) => Math.min(MAX_TICKETS, n + 1))}
              >
                <Plus size={16} stroke={2.4} />
              </button>
            </div>
          </div>
          <div className="row">
            <span className="row-text">
              <span className="row-title">Into the pot</span>
              <span className="row-sub">Public on chain, never hidden</span>
            </span>
            <span className="row-detail strong num">{amount(m.ticket_amount * tickets)}</span>
          </div>
        </div>
      </div>

      <ul className="facts">
        <li>
          <span className="facts-icon">
            <EyeSlash size={18} />
          </span>
          <span>
            Your side is sealed inside a commitment. Nobody sees who bet or which side, not even the admin.
          </span>
        </li>
        <li>
          <span className="facts-icon">
            <Wallet size={18} />
          </span>
          <span>
            Payout wallet: <strong>fresh address, never linked to you.</strong> Your node makes it for this bet.
          </span>
        </li>
        <li>
          <span className="facts-icon">
            <Clock size={18} />
          </span>
          <span>
            Solana verifies the proof in about {minutes} minutes on devnet. Each ticket is one Vineland note;{" "}
            <span className="num">{amount(m.ticket_amount)}</span> reaches the pot after the{" "}
            <span className="num">{(FEE_BPS / 100).toFixed(2)}%</span> privacy layer fee.
          </span>
        </li>
      </ul>
    </Sheet>
  );
}
