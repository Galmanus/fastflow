import { useCallback, useEffect, useRef, useState } from "react";
import { getJob, getMarket, MARKET_POLL_MS, PUBLIC, rememberedJob } from "./api.js";
import BetSheet from "./screens/BetSheet.jsx";
import Claim from "./screens/Claim.jsx";
import Market from "./screens/Market.jsx";
import Resolved from "./screens/Resolved.jsx";
import Sealing from "./screens/Sealing.jsx";
import { NavBar } from "./ui/kit.jsx";
import Ring from "./ui/Ring.jsx";

const params = new URLSearchParams(location.search);
const START = params.get("state");

function initialRoute() {
  if (START === "sealing" && !PUBLIC) {
    const j = rememberedJob();
    if (j) return { name: "sealing", job: j.id };
  }
  return { name: "market" };
}

export default function App() {
  const [m, setM] = useState(null);
  const [error, setError] = useState(null);
  const [route, setRoute] = useState(initialRoute);
  const [sheet, setSheet] = useState(params.get("sheet") === "1" && !PUBLIC);
  const [job, setJob] = useState(null);
  const routedClaim = useRef(false);

  const refresh = useCallback(async () => {
    try {
      setM(await getMarket());
      setError(null);
    } catch (e) {
      setError(e.message);
    }
  }, []);

  useEffect(() => {
    refresh();
    const t = setInterval(refresh, MARKET_POLL_MS);
    return () => clearInterval(t);
  }, [refresh]);

  // `?state=claimed` opens straight on the payout, for screenshots and the video.
  useEffect(() => {
    if (!m || routedClaim.current || START !== "claimed" || PUBLIC) return;
    routedClaim.current = true;
    const t = m.my_tickets?.find((x) => x.state === "claimed");
    if (t) setRoute({ name: "claim", commitment: t.commitment });
  }, [m]);

  // A ticket still sealing shows its live count on the market screen too.
  const pending = !PUBLIC && m?.my_tickets?.some((t) => t.state === "pending");
  useEffect(() => {
    if (!pending || route.name === "sealing") return;
    const id = rememberedJob()?.id;
    if (!id) return;
    let alive = true;
    const tick = () =>
      getJob(id)
        .then((j) => {
          if (!alive) return;
          setJob(j);
          if (j.stage === "done") refresh();
        })
        .catch(() => {});
    tick();
    const t = setInterval(tick, 1000);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [pending, route.name, refresh]);

  const toMarket = () => {
    setRoute({ name: "market" });
    refresh();
    window.scrollTo(0, 0);
  };

  if (!m)
    return (
      <div className="app">
        <NavBar />
        <div className="loading">
          {error ? (
            <>
              <p className="title3">Could not load the market</p>
              <p className="body-2">{error}</p>
              <button className="pill-btn" onClick={refresh}>
                Try again
              </button>
            </>
          ) : (
            <Ring progress={0} size={40} stroke={4} busy />
          )}
        </div>
      </div>
    );

  if (route.name === "sealing")
    return (
      <div className="app screen-enter" key="sealing">
        <Sealing jobId={route.job} onHide={toMarket} onDone={toMarket} />
      </div>
    );

  if (route.name === "claim")
    return (
      <div className="app screen-enter" key="claim">
        <Claim m={m} commitment={route.commitment} onDone={toMarket} />
      </div>
    );

  const resolved = m.phase === "resolved" || m.phase === "swept";
  return (
    <div className={`app ${!PUBLIC && m.phase === "open" ? "has-action" : ""}`} key="market">
      <NavBar />
      <div className="screen-enter">
        {resolved ? (
          <Resolved
            m={m}
            onChange={refresh}
            onClaimed={async (c) => {
              await refresh();
              setRoute({ name: "claim", commitment: c });
            }}
            onOpenClaim={(c) => setRoute({ name: "claim", commitment: c })}
          />
        ) : (
          <Market
            m={m}
            job={job}
            onBet={() => setSheet(true)}
            onOpenJob={() => {
              const id = rememberedJob()?.id;
              if (id) setRoute({ name: "sealing", job: id });
            }}
          />
        )}
      </div>
      {!PUBLIC && (
        <BetSheet
          open={sheet}
          m={m}
          onClose={() => setSheet(false)}
          onStarted={(id) => {
            setSheet(false);
            setTimeout(() => setRoute({ name: "sealing", job: id }), 260);
          }}
        />
      )}
    </div>
  );
}
