import { amount, explorerAddr, explorerTx, short } from "../format.js";
import { Check, ChevronDown, ChevronRight, External, Wallet } from "../ui/icons.jsx";
import { Button, Row, Section } from "../ui/kit.jsx";

// Screen 5: the payout landing on the fresh address.
export default function Claim({ m, commitment, onDone }) {
  const t = (m.my_tickets || []).find((x) => x.commitment === commitment);
  if (!t) return null;
  return (
    <main className="claim">
      <div className="sealing-top">
        <button className="text-btn" onClick={onDone}>
          <ChevronDown size={18} stroke={2.2} />
          Market
        </button>
        <span className="pill">Devnet</span>
      </div>

      <div className="claim-hero">
        <div className="paid-mark" aria-hidden="true">
          <svg viewBox="0 0 120 120" width="120" height="120">
            <circle className="paid-ring" cx="60" cy="60" r="54" />
            <path className="paid-check" d="M39 61.5l14 14 29-30" />
          </svg>
        </div>
        <p className="claim-label">Paid</p>
        <p className="claim-amount num">{amount(m.share)}</p>
        <p className="claim-unit">test dollars</p>
        <p className="body-2 claim-copy">
          Your share landed on a fresh address made for this ticket. It has never been linked to the member who bet.
        </p>
      </div>

      <div className="claim-detail">
        <Section>
          <Row
            icon={<Wallet size={20} />}
            title="Payout wallet"
            subtitle={<span className="addr">{t.payout}</span>}
            href={explorerAddr(t.payout)}
            accessory={<ChevronRight size={16} className="chev" />}
          />
          <Row
            icon={<Check size={20} />}
            title="Transaction"
            detail={short(t.claim_sig, 5)}
            href={explorerTx(t.claim_sig)}
            accessory={<External size={16} className="chev" />}
          />
        </Section>
        <Button onClick={onDone}>Done</Button>
      </div>
    </main>
  );
}
