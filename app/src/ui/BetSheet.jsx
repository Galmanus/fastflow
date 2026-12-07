import { useEffect, useRef, useState } from "react";
import { falcon } from "../falcon.js";
import { node } from "../node.js";
import { upsert, backup } from "../tickets.js";
import { headline, pubkeyHex, tx } from "../market.js";
import { copycat, falconFacts, sealRun } from "../run.js";
import SealRing from "./SealRing.jsx";
import { armAutoCollect } from "../autocollect.js";
import { connect, current } from "../wallet.js";
import { confetti } from "../confetti.js";

function AutoPay({ ticket, market }) {
  const [state, setState] = useState(() => (current() ? "arming" : "off"));
  const arm = async (owner) => {
    setState("arming");
    try {
      await armAutoCollect(ticket, market, owner);
      setState("armed");
    } catch {
      setState("failed");
    }
  };
  useEffect(() => {
    const w = current();
    if (w) arm(w.address);
  }, []);
  // Claims open when the reveal window ends: 10 minutes after the hour (the oracle's window).
  const at = new Date((market.close_ts + 600 + 30) * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (state === "armed")
    return (
      <p className="autopay autopay--on">
        If you win, your winnings land in your wallet on their own soon after {at}. You don't need to come back.
      </p>
    );
  if (state === "arming") return <p className="autopay">Setting up automatic payout…</p>;
  if (state === "failed")
    return <p className="autopay">Automatic payout could not be set up. You can still collect under Your bets.</p>;
  return (
    <div className="autopay">
      <p>Connect a wallet and your winnings arrive on their own. No need to come back.</p>
      <button
        className="cta cta--small"
        onClick={async () => {
          const w = await connect().catch(() => null);
          if (w) arm(w.address);
        }}
      >
        Get paid automatically
      </button>
    </div>
  );
}

const STAGE = {
  key: "Creating your private key",
  queued: "Waiting for the bet ahead of yours",
  opening: "Placing your bet",
  proving: "Hiding your wallet",
  verifying: "Solana is checking the proof",
  sealing: "Sealing",
  done: "Sealed",
};

// Replay: the measured STARK run (213 transactions in 694 s) at REPLAY_SPEED,
// with a key made on this device but nothing stored and nothing sent.
export const REPLAY_SPEED = 30;
function replayJob() {
  const t0 = Date.now();
  return async () => {
    const s = ((Date.now() - t0) / 1000) * REPLAY_SPEED;
    const total = falconFacts.verifyTxs;
    const landed = Math.min(total, Math.max(0, Math.floor(((s - 30) / (sealRun.secs - 60)) * total)));
    const stage = s < 15 ? "opening" : s < 30 ? "proving" : landed < total ? "verifying" : s < sealRun.secs ? "sealing" : "done";
    return { stage, landed, total, position: 0 };
  };
}

// Places one sealed bet. The side, salt and Falcon key are made here and stored
// on this device before anything is sent; the node receives only the commitment.
export default function BetSheet({ market, side, mode = "fast", replay = false, onClose, onSealed }) {
  const fast = mode === "fast" && !replay;
  const total0 = fast ? 1 : falconFacts.verifyTxs;
  const [stage, setStage] = useState("key");
  const [job, setJob] = useState(null);
  const [error, setError] = useState(null);
  const [ticket, setTicket] = useState(null);
  const [secs, setSecs] = useState(null);
  const started = useRef(false);
  const t0 = useRef(Date.now());
  const dialog = useRef(null);

  useEffect(() => {
    dialog.current?.focus();
    const esc = (e) => e.key === "Escape" && onClose();
    addEventListener("keydown", esc);
    return () => removeEventListener("keydown", esc);
  }, [onClose]);

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    (async () => {
      try {
        const f = await falcon();
        const k = JSON.parse(f.keygen());
        const salt = f.random_salt();
        const c = f.commitment(pubkeyHex(market.market), side === "yes" ? 1 : 0, salt, k.key_hash);
        const t = {
          commitment: c,
          market: market.market,
          question: headline(market),
          side,
          salt,
          sk: k.sk,
          vk: k.vk,
          key_hash: k.key_hash,
          mode,
          created: Math.floor(Date.now() / 1000),
          state: "sending",
        };
        setTicket(t);
        if (replay) {
          setStage("opening");
          return setJob({ landed: 0, total: total0, position: 0, id: "replay", next: replayJob() });
        }
        upsert(t); // stored before the node hears of it: the ticket can never be orphaned
        const r = await node.bet(market.market, c, mode);
        upsert({ commitment: c, job: r.job, state: "sealing" });
        setStage(r.position > 0 ? "queued" : "opening");
        setJob({ landed: 0, total: total0, position: r.position, id: r.job });
      } catch (e) {
        setError(e.message);
      }
    })();
  }, [market, side, mode, replay, total0]);

  useEffect(() => {
    if (!job?.id || stage === "done") return;
    const t = setInterval(
      async () => {
        try {
          const j = job.next ? await job.next() : await node.job(job.id);
          if (j.error) return setError(j.error);
          setJob((p) => ({ ...p, ...j }));
          const s = j.position > 0 ? "queued" : j.stage;
          setStage(s);
          if (s === "done" && !replay) {
            setSecs((Date.now() - t0.current) / 1000);
            confetti({ y: innerHeight * 0.45, count: 90 });
            upsert({ commitment: ticket.commitment, state: "sealed", bet_tx: j.signature || null });
            onSealed?.();
          }
        } catch {}
      },
      replay ? 250 : fast ? 400 : 1500,
    );
    return () => clearInterval(t);
  }, [job, stage, ticket, onSealed, replay, fast]);

  const done = stage === "done";
  const total = job?.total || total0;
  const landed = stage === "sealing" || done ? total : job?.landed ?? 0;
  return (
    <div className="sheet-wrap" onClick={(e) => e.target === e.currentTarget && onClose()}>
      <div className="sheet" role="dialog" aria-modal="true" aria-labelledby="sheet-title" tabIndex={-1} ref={dialog}>
        <button className="sheet__close" onClick={onClose} aria-label="Close">
          <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
            <circle cx="12" cy="12" r="11" />
            <path d="M8.5 8.5l7 7M15.5 8.5l-7 7" />
          </svg>
        </button>
        <p className="sheet__q">{headline(market)}</p>
        <h2 id="sheet-title" className="sheet__side">
          {replay ? "A recorded bet" : `You picked ${side === "yes" ? "Yes" : "No"}`}
        </h2>
        {replay && (
          <p className="sheet__q">
            Replay of an untraceable bet sealed on Solana on {copycat.date}, {REPLAY_SPEED} times faster.
          </p>
        )}

        {error ? (
          <div className="sheet__body">
            <p className="sheet__err">{error}</p>
            <p className="sheet__note">
              {ticket ? "Your ticket is saved on this device. Nothing was charged." : "Nothing was sent."}
            </p>
            <button className="cta" onClick={onClose}>
              Close
            </button>
          </div>
        ) : (
          <div className="sheet__body">
            <SealRing landed={landed} total={total} sealed={done} counter={!fast} />
            <p className="sheet__stage" aria-live="polite">
              {done && secs != null ? (
                <>
                  Sealed in <span className="num">{secs.toFixed(1)}</span> seconds
                </>
              ) : (
                STAGE[stage] || "Sealing"
              )}
              {stage === "queued" && job?.position ? <span className="num"> ({job.position} ahead)</span> : null}
            </p>
            {done && replay ? (
              <>
                <p className="sheet__note">
                  That bet is on Solana as a sealed ticket: nobody can tell who placed it or which side it is on.{" "}
                  <a href={tx(copycat.sealed.sealTx)} target="_blank" rel="noreferrer">
                    See it on Solana
                  </a>
                </p>
                <div className="sheet__actions">
                  <button className="cta" onClick={onClose}>
                    Done
                  </button>
                </div>
              </>
            ) : done ? (
              <>
                <p className="sheet__note">
                  {mode === "fast"
                    ? "Nobody can tell which side you picked. Only this device knows."
                    : "Nobody can tell which side you picked, or that it was you. Only this device knows."}{" "}
                  {job?.signature && (
                    <a href={tx(job.signature)} target="_blank" rel="noreferrer">
                      See it on Solana
                    </a>
                  )}
                </p>
                <AutoPay ticket={ticket} market={market} />
                <div className="sheet__actions">
                  <button className="cta" onClick={onClose}>
                    Done
                  </button>
                  <button className="link" onClick={backup}>
                    Save a backup of my bets
                  </button>
                </div>
              </>
            ) : fast ? (
              <p className="sheet__note">Placing your sealed bet on Solana. Your winnings will only move on your Falcon signature.</p>
            ) : (
              <p className="sheet__note">
                Untraceable bets take about {Math.round(sealRun.secs / 60)} minutes while Solana checks the proof. You can
                close this page; your bet keeps sealing and shows up under Your bets.
              </p>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
