import { useEffect, useRef, useState } from "react";
import { getJob, POLL_MS } from "../api.js";
import { VERIFY_SECS_PER_TICKET, VERIFY_TX_PER_TICKET } from "../facts.js";
import { Check, ChevronDown, Lock } from "../ui/icons.jsx";
import { Button } from "../ui/kit.jsx";
import Ring from "../ui/Ring.jsx";

const STAGES = [
  { id: "opening", title: "Open a ticket", detail: "A commitment goes on chain. Your side stays inside it." },
  { id: "proving", title: "Prove on this device", detail: "Your node builds a post-quantum STARK. No trusted setup." },
  { id: "verifying", title: "Verify on Solana", detail: null },
  { id: "sealing", title: "Seal into the pot", detail: "The money moves into the pot and the ticket is sealed." },
];
const ORDER = ["opening", "proving", "verifying", "sealing", "done"];

// Screen 3: the signature moment. Every number on it is the node's live count.
export default function Sealing({ jobId, onHide, onDone }) {
  const [job, setJob] = useState(null);
  const [error, setError] = useState(null);
  const rate = useRef(null);

  useEffect(() => {
    let alive = true;
    let timer;
    const tick = async () => {
      try {
        const j = await getJob(jobId);
        if (!alive) return;
        setJob(j);
        if (j.stage === "verifying") {
          const t = performance.now();
          if (!rate.current) rate.current = { t0: t, l0: j.landed };
          rate.current.t = t;
          rate.current.l = j.landed;
        }
        if (j.stage === "done" || j.stage === "failed") return;
      } catch (e) {
        if (alive) setError(e.message);
      }
      timer = setTimeout(tick, POLL_MS);
    };
    tick();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [jobId]);

  const stage = job?.stage || "opening";
  const total = job?.total || 0;
  const landed = job?.landed || 0;
  const done = stage === "done";
  const failed = stage === "failed" || !!error;
  const idx = ORDER.indexOf(stage);
  const progress = total ? landed / total : 0;

  return (
    <main className={`sealing ${done ? "is-done" : ""}`}>
      <div className="sealing-top">
        <button className="text-btn" onClick={onHide}>
          <ChevronDown size={18} stroke={2.2} />
          {done ? "Market" : "Hide"}
        </button>
        <span className="pill">Devnet</span>
      </div>

      <div className="sealing-stage">
        <Ring
          progress={done || stage === "sealing" ? 1 : progress}
          sealed={done}
          busy={stage === "opening" || stage === "proving"}
          pulseKey={stage === "verifying" ? landed : 0}
        >
          {done ? (
            <SealDrop />
          ) : stage === "verifying" || stage === "sealing" ? (
            <div className="counter">
              <span className="counter-value num">{landed}</span>
              <span className="counter-label num">of {total} verified</span>
            </div>
          ) : (
            <div className="counter">
              <span className="counter-word">{stage === "proving" ? "Proving" : "Opening"}</span>
              <span className="counter-label">on your device</span>
            </div>
          )}
        </Ring>
      </div>

      <div className="sealing-copy" aria-live="polite">
        {failed ? (
          <>
            <h1 className="title1">Sealing stopped</h1>
            <p className="body-2">{job?.error || error}</p>
          </>
        ) : done ? (
          <>
            <h1 className="title1 reveal-in">Sealed</h1>
            <p className="body-2 reveal-in d1">
              Your bet is in the pot. Until the market resolves, nobody can see who placed it or which side it is on.
            </p>
          </>
        ) : (
          <>
            <h1 className="title1">Sealing your bet</h1>
            <p className="body-2">
              Solana is verifying a post-quantum proof that you are in the crowd. Nobody learns which member you are.
            </p>
          </>
        )}
      </div>

      {!done && !failed && (
        <ol className="steps">
          {STAGES.map((s, i) => {
            const st = i < idx ? "done" : i === idx ? "active" : "todo";
            return (
              <li key={s.id} className={`step ${st}`}>
                <span className="step-mark" aria-hidden="true">
                  {st === "done" && <Check size={14} stroke={3} />}
                </span>
                <span className="step-text">
                  <span className="step-title">{s.title}</span>
                  <span className="step-detail">
                    {s.id === "verifying" ? <VerifyDetail stage={stage} landed={landed} total={total} rate={rate.current} /> : s.detail}
                  </span>
                </span>
              </li>
            );
          })}
        </ol>
      )}

      <div className="sealing-foot">
        {done ? (
          <Button onClick={onDone}>Done</Button>
        ) : failed ? (
          <Button kind="secondary" onClick={onHide}>
            Back to the market
          </Button>
        ) : (
          <p className="footnote">You can leave this page. Your Vineland node keeps going.</p>
        )}
      </div>
    </main>
  );
}

function VerifyDetail({ stage, landed, total, rate }) {
  const tickets = total ? total / VERIFY_TX_PER_TICKET : 1;
  if (stage === "opening" || stage === "proving") {
    const n = total || VERIFY_TX_PER_TICKET;
    return (
      <>
        <span className="num">{n}</span> transactions, about {Math.round((VERIFY_SECS_PER_TICKET * tickets) / 60)} minutes
      </>
    );
  }
  if (stage !== "verifying") return <span className="num">{total} of {total} transactions</span>;
  let eta = null;
  if (rate && rate.l - rate.l0 >= 3) {
    const perTx = (rate.t - rate.t0) / 1000 / (rate.l - rate.l0);
    const left = (total - landed) * perTx;
    eta = left < 60 ? "under a minute left" : `about ${Math.round(left / 60)} min left`;
  }
  return (
    <>
      <span className="num">
        {landed} of {total} transactions
      </span>
      {eta && <>, {eta}</>}
    </>
  );
}

// The ticket folds shut, drops into the pot, and the pot closes over it with a seal.
function SealDrop() {
  return (
    <div className="drop" aria-label="Ticket sealed into the pot">
      <div className="fold">
        <div className="fold-top">
          <div className="face front">
            <span className="tk-label">Ticket</span>
            <span className="tk-line" />
          </div>
          <div className="face back">
            <Lock size={18} stroke={2.2} />
          </div>
        </div>
        <div className="fold-bottom">
          <span className="tk-line short" />
          <span className="tk-line shorter" />
        </div>
      </div>
      <div className="seal">
        <Lock size={34} stroke={2.2} />
      </div>
    </div>
  );
}
