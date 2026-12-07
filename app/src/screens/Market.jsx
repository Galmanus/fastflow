import { PUBLIC } from "../api.js";
import { amount, duration, explorerAddr, plural, short, sideLabel, when } from "../format.js";
import { Chain, ChevronRight, Coins, Clock, Device, EyeSlash, Lock, Ticket, Wallet } from "../ui/icons.jsx";
import { Button, Row, Section, useNow } from "../ui/kit.jsx";
import Ring from "../ui/Ring.jsx";

// Screen 1: the market while it takes bets, and after it closes until the resolver signs.
export default function Market({ m, job, onBet, onOpenJob }) {
  const now = useNow();
  const open = m.phase === "open";
  const mine = m.my_tickets || [];
  const mySealed = mine.filter((t) => t.state === "sealed");
  const myPending = mine.filter((t) => t.state === "pending");

  const status = open ? (
    <>
      <span className="dot live" aria-hidden="true" />
      <span>
        Open, closes in <span className="num">{duration(m.close_ts - now)}</span>
      </span>
    </>
  ) : (
    <>
      <span className="dot" aria-hidden="true" />
      <span>Closed, waiting for the resolver</span>
    </>
  );

  return (
    <main className="page">
      <div className="hero">
        <p className="status-line">{status}</p>
        <h1 className="large-title">{m.question}</h1>

        <div className="pot" aria-label={`Sealed pot ${amount(m.pot)} test dollars`}>
          <span className="pot-label">Sealed pot</span>
          <span className="pot-figure">
            <span className="pot-value num">{amount(m.pot)}</span>
            <span className="pot-unit">test dollars</span>
          </span>
          <SealedStack count={m.sealed_count} />
          <span className="pot-sub">
            {plural(m.sealed_count, "sealed ticket", "sealed tickets")} of{" "}
            <span className="num">{amount(m.ticket_amount)}</span>
          </span>
        </div>

        {open ? (
          <p className="hero-note">
            No live odds. Every side stays sealed until the market resolves, so there is nothing to copy.
          </p>
        ) : (
          <p className="hero-note">
            The resolver signs the outcome with FN-DSA-512 (Falcon). If nobody resolves it by{" "}
            {when(m.resolve_deadline_ts)}, every sealed ticket can be refunded.
          </p>
        )}

        {!PUBLIC && open && (
          <div className="action-bar">
            <Button onClick={onBet}>Place a sealed bet</Button>
          </div>
        )}
      </div>

      <div className="detail">
        {PUBLIC && (
          <Section className="notice">
            <Row
              icon={<Chain size={20} />}
              title="Read-only view of devnet"
              subtitle="Bets are placed from a Vineland node on the bettor's own device."
            />
          </Section>
        )}

        {!PUBLIC && mine.length > 0 && (
          <Section header="Your tickets" footer="Only you can see this list. It comes from your own node.">
            {myPending.map((t) => (
              <PendingRow key={t.commitment} t={t} job={job} onOpen={onOpenJob} />
            ))}
            {mySealed.map((t) => (
              <Row
                key={t.commitment}
                icon={<Lock size={18} />}
                tone="gold"
                title={`${sideLabel(t.side)}, ${amount(m.ticket_amount)}`}
                subtitle={`Sealed as ${short(t.commitment, 6)}`}
                detail="Sealed"
              />
            ))}
          </Section>
        )}

        <div className="compare">
          <Section header="What the chain sees">
            <Row icon={<Ticket size={20} />} title="Ticket commitments" detail={<span className="num">{m.sealed_count}</span>} />
            <Row icon={<Lock size={20} />} title="Sealed pot" detail={<span className="num">{amount(m.pot)}</span>} />
            <Row icon={<Coins size={20} />} title="Amount per ticket" detail={<span className="num">{amount(m.ticket_amount)}</span>} />
            <Row icon={<EyeSlash size={20} />} title="Who bet" detail="Hidden" tone="muted" />
            <Row icon={<EyeSlash size={20} />} title="Which side" detail="Hidden" tone="muted" />
          </Section>

          {PUBLIC || mySealed.length === 0 ? (
            <Section
              header="What only each bettor knows"
              footer="Made and kept on the bettor's own device. Not even the admin running the market can see them."
            >
              <Row icon={<Device size={20} />} title="Their side" detail="On their device" tone="muted" />
              <Row icon={<Device size={20} />} title="Their secret salt" detail="On their device" tone="muted" />
              <Row icon={<Wallet size={20} />} title="Their payout wallet" detail="On their device" tone="muted" />
            </Section>
          ) : (
            <Section
              header="What only you know"
              footer="Made and kept on this device by your Vineland node. Not even the admin running the market can see them."
            >
              <Row icon={<Device size={20} />} title="Your side" detail={[...new Set(mySealed.map((t) => sideLabel(t.side)))].join(" and ")} />
              <Row icon={<Device size={20} />} title="Your secret salt" detail="32 random bytes" />
              <Row icon={<Wallet size={20} />} title="Your payout wallet" detail={short(mySealed[0].payout)} />
            </Section>
          )}
        </div>

        <Section header="Rules">
          <Row icon={<Clock size={20} />} title="Betting closes" detail={when(m.close_ts)} />
          <Row icon={<Clock size={20} />} title="Resolver deadline" detail={when(m.resolve_deadline_ts)} />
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

function SealedStack({ count }) {
  const shown = Math.min(count, 12);
  return (
    <span className="stack" aria-hidden="true">
      {Array.from({ length: shown }, (_, i) => (
        <span className="stack-ticket" key={i} style={{ "--i": i }}>
          <Lock size={12} stroke={2.2} />
        </span>
      ))}
      {count > shown && <span className="stack-more num">+{count - shown}</span>}
    </span>
  );
}

function PendingRow({ t, job, onOpen }) {
  const p = job && job.total ? job.landed / job.total : 0;
  return (
    <Row
      icon={
        <span className="mini-ring">
          <Ring progress={p} size={28} stroke={3} />
        </span>
      }
      title="Sealing your bet"
      subtitle={
        job && job.stage === "verifying" ? (
          <span className="num">
            {job.landed} of {job.total} transactions verified
          </span>
        ) : (
          "Your node is working on it"
        )
      }
      onClick={onOpen}
      accessory={<ChevronRight size={16} className="chev" />}
    />
  );
}
