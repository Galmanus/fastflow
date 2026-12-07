// The Vineland node relays a bet: it proves that a demo note belongs to the crowd
// (a post-quantum STARK, verified on Solana) and pays the fees. It only ever sees
// the ticket commitment: the side, the salt and the bettor's Falcon key stay in
// this browser until the bettor reveals a winning ticket.
//
// Where the node lives: ?node=<url>, else VITE_NODE_URL, else /node.json on the
// site (so a new tunnel URL needs no rebuild). ?mock=1 runs a local stand-in.

const params = new URLSearchParams(location.search);
export const MOCK = params.get("mock") === "1" || import.meta.env.VITE_MOCK === "1";
let base = params.get("node") || import.meta.env.VITE_NODE_URL || "";

export async function nodeUrl() {
  if (MOCK || base) return base;
  try {
    const r = await fetch("/node.json", { cache: "no-store" });
    if (r.ok) base = ((await r.json()).url || "").replace(/\/$/, "");
  } catch {}
  return base;
}

async function call(method, path, body) {
  const url = await nodeUrl();
  if (!url) throw new Error("No node is configured.");
  const res = await fetch(url + path, {
    method,
    headers: { "ngrok-skip-browser-warning": "1", ...(body ? { "content-type": "application/json" } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `The node answered ${res.status}.`);
  return data;
}

const real = {
  health: () => call("GET", "/api/health"),
  markets: () => call("GET", "/api/markets"),
  bet: (market, commitment, mode = "fast") => call("POST", `/api/market/${market}/bet`, { commitment, mode }),
  job: (id) => call("GET", `/api/jobs/${id}`),
  ticket: (market, c) => call("GET", `/api/tickets/${c}?market=${market}`),
  destination: (owner) => call("POST", "/api/destination", { owner }),
  reveal: (c, body) => call("POST", `/api/tickets/${c}/reveal`, body),
  claim: (c, body) => call("POST", `/api/tickets/${c}/claim`, body),
  autocollect: (c, body) => call("POST", `/api/tickets/${c}/autocollect`, body),
  autoStatus: (c) => call("GET", `/api/tickets/${c}/autocollect`),
  price: (asset = "SOL") => call("GET", `/api/price?asset=${asset}`),
  history: (asset, from, to) => call("GET", `/api/price/history?asset=${asset}&from=${from}&to=${to}`),
  tickets: (market) => call("GET", `/api/market/${market}/tickets`),
};

// ---- stand-in for design work: same shapes, fast clock --------------------------
function mockNode() {
  const now = () => Math.floor(Date.now() / 1000);
  const hour = Math.ceil(now() / 3600) * 3600;
  const open = {
    market: "BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N",
    question: "Will SOL/USD (CoinGecko) be above $59.63 at 21:00 BRT on Dec 7, 2026?",
    phase: "open",
    close_ts: hour,
    reveal_end_ts: null,
    resolve_sig: null,
    ticket_amount: 980300,
    pot: 3 * 980300,
    sealed_count: 3,
    winners: 0,
    outcome: null,
    price_open: 59.63,
    price_close: null,
  };
  const past = [1, 2, 3].map((k) => ({
    ...open,
    market: `Past${k}aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa`.slice(0, 44),
    question: `Will SOL/USD (CoinGecko) be above $${(59.2 + k * 0.17).toFixed(2)} at ${21 - k}:00 BRT on Dec 7, 2026?`,
    phase: "swept",
    close_ts: hour - k * 3600,
    reveal_end_ts: hour - k * 3600 + 600,
    resolve_sig: "5iB5iVafn8cLpAjGDXRLEee1BjN9J35wsEaZfJiapmdaHbDaQyfo5evs7prspN24S9AwsJQuDVysS54ZnGBe42W6",
    sealed_count: 2 + k,
    pot: (2 + k) * 980300,
    winners: 1,
    outcome: k % 2 ? "yes" : "no",
    price_open: 59.2 + k * 0.17,
    price_close: 59.2 + k * 0.17 + (k % 2 ? 0.21 : -0.13),
  }));
  const jobs = {};
  // A deterministic stand-in price path around the threshold.
  const BASE = { SOL: 59.63, BTC: 91234.5, ETH: 3012.4 };
  const walk = (t) => 59.63 + 0.18 * Math.sin(t / 420) + 0.07 * Math.sin(t / 97) + 0.03 * Math.sin(t / 23);
  return {
    health: async () => ({ ok: true, unspent_notes: 12, relayer_sol: 6.2, queue: 0 }),
    markets: async () => [
      { ...open, asset: "SOL" },
      { ...open, asset: "BTC", market: "BtcMockaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", question: "Will BTC/USD be above $91234.50 at 21:00 UTC on Dec 7, 2026?", price_open: 91234.5, sealed_count: 7, pot: 7 * 980300 },
      { ...open, asset: "ETH", market: "EthMockaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", question: "Will ETH/USD be above $3012.40 at 21:00 UTC on Dec 7, 2026?", price_open: 3012.4, sealed_count: 2, pot: 2 * 980300 },
      ...past,
    ],
    bet: async (_m, commitment, mode = "fast") => {
      const id = Math.random().toString(16).slice(2);
      jobs[id] = { t0: Date.now(), commitment, fast: mode === "fast" };
      return { job: id, position: 0 };
    },
    job: async (id) => {
      const s = (Date.now() - jobs[id].t0) / 1000;
      if (jobs[id].fast) {
        const stage = s < 2.6 ? "sealing" : "done";
        if (stage === "done" && !jobs[id].counted) {
          jobs[id].counted = true;
          open.sealed_count += 1;
          open.pot += 980300;
        }
        return { stage, landed: stage === "done" ? 1 : 0, total: 1, position: 0, signature: stage === "done" ? "2ZXZB4LEyh3ohnCExqdb5imTvbhcs6PExctVYJekhH2EtxxizABt7t6jGT3aLd3hes78BVSqaMZy5mbPkxRh7P25" : null };
      }
      const landed = Math.min(213, Math.max(0, Math.floor((s - 3) * 12)));
      const stage = s < 1.5 ? "opening" : s < 3 ? "proving" : landed < 213 ? "verifying" : s < 22 ? "sealing" : "done";
      if (stage === "done" && !jobs[id].counted) {
        jobs[id].counted = true;
        open.sealed_count += 1;
        open.pot += 980300;
      }
      return { stage, landed, total: 213, position: 0, commitment: jobs[id].commitment };
    },
    ticket: async () => ({ state: "sealed" }),
    destination: async () => ({ token_account: "C8mSmockmockmockmockmockmockmockmockmockkYrV" }),
    reveal: async () => ({ signature: "2M3taQZsjWGo2ouSW2Uzyx2iQogTcPm5AQNGFu2sVzAxR5qBHYiyD6q2P89cDwGiaPs1VZXTDERWeVaE8p2hV7GG" }),
    claim: async () => ({ signature: "48RvLKtNMdxzTUwddSUP6nZ3AwadYFR5THL8eYhHEotPvP7hqdYCPpoxjSR1w5rVCda6FGUVP26BHpLbrsv28UDv" }),
    autocollect: async () => ({ ok: true }),
    // Test hook for the win moment: commitments starting with deadbeef are paid.
    autoStatus: async (c) => (c.startsWith("deadbeef") ? { state: "paid", claim_tx: "48RvLKtNMdxzTUwddSUP6nZ3AwadYFR5THL8eYhHEotPvP7hqdYCPpoxjSR1w5rVCda6FGUVP26BHpLbrsv28UDv" } : { state: "waiting" }),
    price: async (asset = "SOL") => ({ usd: walk(now()) * BASE[asset] / 59.63, ts: now(), source: "mock" }),
    history: async (asset, from, to) => {
      const pts = [];
      for (let t = from; t <= to; t += 60) pts.push([t, (walk(t) * BASE[asset]) / 59.63]);
      return { points: pts, source: "mock" };
    },
    tickets: async () =>
      Array.from({ length: open.sealed_count }, (_, i) => ({
        commitment: (i * 2654435761 >>> 0).toString(16).padStart(8, "0").repeat(8),
        state: "sealed",
        side: null,
        ts: now() - i * 97 - 5,
        signature: "2ZXZB4LEyh3ohnCExqdb5imTvbhcs6PExctVYJekhH2EtxxizABt7t6jGT3aLd3hes78BVSqaMZy5mbPkxRh7P25",
      })),
  };
}

export const node = MOCK ? mockNode() : real;
