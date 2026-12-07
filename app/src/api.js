// The node API surface (Task 7 interfaces). Backed by the fixture unless VITE_FIXTURE=0.
//   GET  /api/market/:pk          -> status --json shape
//   POST /api/market/:pk/bet      {side, tickets} -> {job}
//   GET  /api/jobs/:id            -> {stage, landed, total, error?}
//   POST /api/tickets/:c/reveal
//   POST /api/tickets/:c/claim
import * as fx from "./fixtures/index.js";
import base from "./fixtures/status.json";
import * as chain from "./chain.js";

export const FIXTURE = import.meta.env.VITE_FIXTURE !== "0";
const API = import.meta.env.VITE_API_BASE || "";

const params = new URLSearchParams(location.search);
const stateParam = params.get("state") || "open";

// Public read-only mode: no node, so no bets, no tickets. The Vercel build sets VITE_PUBLIC=1.
export const PUBLIC =
  import.meta.env.VITE_PUBLIC === "1" || params.get("public") === "1" || stateParam.startsWith("public");

export const MARKET = params.get("market") || import.meta.env.VITE_MARKET || base.market;

if (FIXTURE) {
  fx.configure({
    state: stateParam,
    speed: Number(params.get("speed")) || 1,
    at: Number(params.get("at")) || 0,
    fresh: params.get("fresh") === "1",
  });
}

async function call(method, path, body) {
  const res = await fetch(API + path, {
    method,
    headers: body ? { "content-type": "application/json" } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `${method} ${path} failed with ${res.status}`);
  return data;
}

export async function getMarket(pk = MARKET) {
  // Public deployment without a node: read the market account straight from devnet.
  const m = FIXTURE
    ? await fx.getMarket(pk)
    : PUBLIC && !API
      ? await chain.getMarket(pk, import.meta.env.VITE_QUESTION)
      : await call("GET", `/api/market/${pk}`);
  if (PUBLIC) delete m.my_tickets;
  return m;
}

export const placeBet = (pk, { side, tickets }) =>
  FIXTURE ? fx.placeBet(pk, { side, tickets }) : call("POST", `/api/market/${pk}/bet`, { side, tickets });

export const getJob = (id) => (FIXTURE ? fx.getJob(id) : call("GET", `/api/jobs/${id}`));

export const reveal = (c) => (FIXTURE ? fx.reveal(c) : call("POST", `/api/tickets/${c}/reveal`));

export const claim = (c) => (FIXTURE ? fx.claim(c) : call("POST", `/api/tickets/${c}/claim`));

// The job of a ticket still being sealed survives a reload: the node owns the state,
// the browser only remembers which job to ask about.
const JOB_KEY = "vsm-job";
export function rememberJob(id, commitment) {
  try {
    localStorage.setItem(JOB_KEY, JSON.stringify({ id, commitment }));
  } catch {}
}
export function rememberedJob() {
  if (FIXTURE) {
    const id = fx.lastJob();
    return id ? { id } : null;
  }
  try {
    return JSON.parse(localStorage.getItem(JOB_KEY));
  } catch {
    return null;
  }
}

export const POLL_MS = FIXTURE ? 200 : 1500;
export const MARKET_POLL_MS = FIXTURE ? 2000 : 10000;
