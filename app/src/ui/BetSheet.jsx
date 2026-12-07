import { useEffect, useRef, useState } from "react";
import { falcon } from "../falcon.js";
import { node } from "../node.js";
import { upsert, backup } from "../tickets.js";
import { headline, pubkeyHex, tx } from "../market.js";
import { copycat, falconFacts, sealRun } from "../run.js";
import SealRing from "./SealRing.jsx";

const STAGE = {
  key: "Making your key on this device",
  queued: "Waiting for the bet ahead of yours",
  opening: "Opening your ticket",
  proving: "Proving your note is part of the crowd",
  verifying: "Solana is verifying the proof",
  sealing: "Sealing",
  done: "Sealed",
};

// Places one sealed bet. The side, salt and Falcon key are made here and stored
// on this device before anything is sent; the node receives only the commitment.
// Replay: the measured run (213 transactions in 694 s) at REPLAY_SPEED, with a
// key made on this device but nothing stored and nothing sent.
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

export default function BetSheet({ market, side, replay = false, onClose, onSealed }) {
  const [stage, setStage] = useState("key");
  const [job, setJob] = useState(null);
  const [error, setError] = useState(null);
  const [ticket, setTicket] = useState(null);
  const started = useRef(false);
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
          created: Math.floor(Date.now() / 1000),
          state: "sending",
        };
        setTicket(t);
        if (replay) {
          const next = replayJob();
          setStage("opening");
          return setJob({ landed: 0, total: falconFacts.verifyTxs, position: 0, id: "replay", next });
        }
        upsert(t); // stored before the node hears of it: the ticket can never be orphaned
        const r = await node.bet(market.market, c);
        upsert({ commitment: c, job: r.job, state: "sealing" });
        setStage(r.position > 0 ? "queued" : "opening");
        setJob({ landed: 0, total: falconFacts.verifyTxs, position: r.position, id: r.job });
      } catch (e) {
        setError(e.message);
      }
    })();
  }, [market, side, replay]);

  useEffect(() => {
    if (!job?.id || stage === "done") return;
    const t = setInterval(async () => {
      try {
        const j = job.next ? await job.next() : await node.job(job.id);
        if (j.error) return setError(j.error);
        setJob((p) => ({ ...p, ...j }));
        const s = j.position > 0 ? "queued" : j.stage;
        setStage(s);
        if (s === "done" && !replay) {
          upsert({ commitment: ticket.commitment, state: "sealed" });
          onSealed?.();
        }
      } catch {}
    }, replay ? 250 : 1500);
    return () => clearInterval(t);
  }, [job, stage, ticket, onSealed, replay]);

  const done = stage === "done";
  const landed = stage === "sealing" || done ? job?.total ?? falconFacts.verifyTxs : job?.landed ?? 0;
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
          {replay ? "A recorded bet" : `You chose ${side === "yes" ? "Yes" : "No"}`}
        </h2>
        {replay && (
          <p className="sheet__q">
            Replay of a bet sealed on Solana devnet on {copycat.date}, {REPLAY_SPEED} times faster.
          </p>
        )}

        {error ? (
          <div className="sheet__body">
            <p className="sheet__err">{error}</p>
            <p className="sheet__note">
              {ticket
                ? "Your ticket and key are saved on this device. Nothing was charged until the bet seals."
                : "Nothing was sent."}
            </p>
            <button className="cta" onClick={onClose}>
              Close
            </button>
          </div>
        ) : (
          <div className="sheet__body">
            <SealRing landed={landed} total={job?.total ?? falconFacts.verifyTxs} sealed={done} />
            <p className="sheet__stage" aria-live="polite">
              {STAGE[stage] || "Sealing"}
              {stage === "queued" && job?.position ? <span className="num"> ({job.position} ahead)</span> : null}
            </p>
            {done && replay ? (
              <>
                <p className="sheet__note">
                  That bet is on chain as a sealed ticket: no wallet of the bettor's, no side.{" "}
                  <a href={tx(copycat.sealed.sealTx)} target="_blank" rel="noreferrer">See the seal</a>
                </p>
                <div className="sheet__actions">
                  <button className="cta" onClick={onClose}>Done</button>
                </div>
              </>
            ) : done ? (
              <>
                <p className="sheet__note">
                  Only this device knows your side. On Solana your bet is a sealed ticket among the crowd's: no wallet
                  of yours, no side.
                </p>
                <div className="sheet__actions">
                  <button className="cta" onClick={onClose}>
                    Done
                  </button>
                  <button className="link" onClick={backup}>
                    Save a backup of my tickets
                  </button>
                </div>
              </>
            ) : (
              <p className="sheet__note">
                A post-quantum proof is checked on Solana in {falconFacts.verifyTxs} transactions, about{" "}
                {Math.round(sealRun.secs / 60)} minutes in our last run. You can close this page: your bet keeps sealing
                and shows up under Your bets.
              </p>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

