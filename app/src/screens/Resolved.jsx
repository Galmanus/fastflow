import { useState } from "react";
import { claim, PUBLIC, reveal } from "../api.js";
import { amount, duration, explorerAddr, explorerTx, plural, short, sideLabel } from "../format.js";
import { Chain, Check, Coins, ChevronRight, Clock, External, Lock, LockOpen, Seal, Ticket } from "../ui/icons.jsx";
import { Row, Section, useNow } from "../ui/kit.jsx";

// Screen 4: the outcome, the Falcon receipt, and what each of your tickets can do now.
export default function Resolved({ m, onChange, onClaimed, onOpenClaim }) {
  const now = useNow();
  const windowOpen = now < m.reveal_end_ts;
  const mine = m.my_tickets || [];
  const stillSealed = Math.max(0, m.sealed_count - m.winners);

  return (
    <main className="page">
      <div className="hero">
        <p className="status-line">
          <span className="dot solid" aria-hidden="true" />
          Resolved on chain
        </p>
        <h1 className="large-title small">{m.question}</h1>

        <div className="outcome">
          <span className="pot-label">Outcome</span>
          <span className="outcome-value">{sideLabel(m.outcome)}</span>
        </div>

        <a className="receipt" href={explorerTx(m.resolve_sig)} target="_blank" rel="noreferrer">
          <span className="receipt-icon">
            <Seal size={22} />
          </span>
          <span className="receipt-text">
            <span className="receipt-title">Signed with FN-DSA-512 (Falcon), verified on chain</span>
            <span className="receipt-sub">
              View transaction <span className="mono-ish">{short(m.resolve_sig, 6)}</span>
            </span>
          </span>
          <External size={16} className="chev" />
        </a>

        <p className="hero-note">
          {windowOpen ? (
            <>
              Winners reveal their tickets for the next <span className="num">{duration(m.reveal_end_ts - now)}</span>.
              Losing tickets are never revealed.
            </>
          ) : (
            <>The reveal window has ended. Revealed winners can claim their share. Losing tickets are never revealed.</>
          )}
        </p>
      </div>

      <div className="detail">
        {!PUBLIC && mine.length > 0 && (
          <Section
            header="Your tickets"
            footer={
              mine.some((t) => t.state === "sealed" && t.side === m.outcome)
                ? "Revealing shows a ticket's side and its payout wallet so the market can pay it. It never shows which member placed it."
                : mine.some((t) => t.state === "sealed")
                  ? "A losing ticket is never revealed, so nobody ever learns which side it was or who placed it."
                  : null
            }
          >
            {mine.map((t) => (
              <TicketRow
                key={t.commitment}
                t={t}
                m={m}
                now={now}
                windowOpen={windowOpen}
                onChange={onChange}
                onClaimed={onClaimed}
                onOpenClaim={onOpenClaim}
              />
            ))}
          </Section>
        )}

        <Section header="What the chain sees now">
          <Row icon={<Seal size={20} />} title="Outcome" detail={sideLabel(m.outcome)} />
          <Row icon={<Lock size={20} />} title="Sealed pot" detail={<span className="num">{amount(m.pot)}</span>} />
          <Row icon={<LockOpen size={20} />} title="Winning tickets revealed" detail={<span className="num">{m.winners}</span>} />
          <Row
            icon={<Ticket size={20} />}
            title="Tickets still sealed"
            subtitle="Unrevealed winners and every losing ticket"
            detail={<span className="num">{stillSealed}</span>}
          />
          <Row
            icon={<Clock size={20} />}
            title="Reveal window"
            detail={windowOpen ? <span className="num">{duration(m.reveal_end_ts - now)} left</span> : "Ended"}
          />
          <Row
            icon={<Coins size={20} />}
            title="Share per winner"
            detail={m.share ? <span className="num">{amount(m.share)}</span> : "Fixed at the first claim"}
            tone={m.share ? "" : "muted"}
          />
        </Section>

        <Section
          header="About the resolver"
          footer="FN-DSA-512 (Falcon), pre-FIPS 206 implementation, verified by the market program on Solana devnet."
        >
          <Row
            icon={<Seal size={20} />}
            title="One named resolver key decides the outcome"
            subtitle="An unsigned or wrongly signed outcome is refused on chain. Trusting the resolver is the one trust assumption, as in every single-oracle market."
          />
          <Row
            icon={<Chain size={20} />}
            title="Market account"
            detail={short(m.market)}
            href={explorerAddr(m.market)}
            accessory={<ChevronRight size={16} className="chev" />}
          />
        </Section>
      </div>
    </main>
  );
}

function TicketRow({ t, m, now, windowOpen, onChange, onClaimed, onOpenClaim }) {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState(null);
  const won = t.side === m.outcome;
  const title = `${sideLabel(t.side)}, ${amount(m.ticket_amount)}`;

  const act = (fn, after) => async () => {
    setBusy(true);
    setErr(null);
    try {
      await fn(t.commitment);
      await after();
    } catch (e) {
      setErr(e.message);
    } finally {
      setBusy(false);
    }
  };

  if (t.state === "sealed" && !won)
    return (
      <Row icon={<Lock size={18} />} tone="gold" title={title} subtitle="Your ticket stays sealed forever." detail="Sealed" />
    );

  if (t.state === "sealed" && won)
    return (
      <Row
        icon={<LockOpen size={18} />}
        title={title}
        subtitle={err || (windowOpen ? "Won. Reveal it to get paid." : "The reveal window has ended.")}
        accessory={
          windowOpen && (
            <button className="pill-btn gold" disabled={busy} onClick={act(reveal, onChange)}>
              {busy ? "Revealing" : "Reveal"}
            </button>
          )
        }
      />
    );

  if (t.state === "revealed")
    return (
      <Row
        icon={<Check size={18} />}
        title={title}
        subtitle={
          err ||
          (windowOpen ? (
            <>
              Revealed. Claim opens in <span className="num">{duration(m.reveal_end_ts - now)}</span>.
            </>
          ) : (
            "Revealed. Your share is ready."
          ))
        }
        accessory={
          !windowOpen && (
            <button className="pill-btn gold" disabled={busy} onClick={act(claim, () => onClaimed(t.commitment))}>
              {busy ? "Claiming" : "Claim"}
            </button>
          )
        }
      />
    );

  if (t.state === "claimed")
    return (
      <Row
        icon={<Check size={18} />}
        title={title}
        subtitle={
          <>
            Paid <span className="num">{amount(m.share)}</span> to {short(t.payout)}
          </>
        }
        onClick={() => onOpenClaim(t.commitment)}
        accessory={<ChevronRight size={16} className="chev" />}
      />
    );

  if (t.state === "refunded") return <Row icon={<Check size={18} />} title={title} subtitle="Refunded to your payout wallet." />;

  return <Row icon={<Clock size={18} />} title={title} subtitle="Still sealing" />;
}
