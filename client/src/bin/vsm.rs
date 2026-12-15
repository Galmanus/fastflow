//! `vsm`: drive the Vineland sealed forecast market (v2) on devnet.
//!
//!   vsm setup [--members N]                         fresh test dollar, pool, N deposited notes
//!   vsm add-members --n N                           N more deposited notes in the same pool
//!   vsm resolver                                    FN-DSA-512 resolver key for this program (key reused from disk)
//!   vsm create --question <q> (--close-in <min> | --close-at <unix>) [--deadline-in <min> | --deadline-secs <s>]
//!              [--window <min> | --window-secs <s>] [--price-open <P>] [--asset A] [--round <secs>] [--source binance-1s]
//!   vsm bet --market <pk> (--side yes|no | --commitment <C>) [--fast [--owner <wallet> [--ticket-amount <units>]]] [--progress-json]
//!           --ticket-amount: the caller (the node) read the market and the wallet a moment ago and
//!           hands over what a ticket costs; nothing is then read before the transaction is sent
//!   vsm seed --market <pk> [--n N]                  N house tickets on each side (one house FN-DSA-512 key)
//!   vsm resolve --market <pk> --outcome yes|no [--price-close <x>] [--close-obs-ts <unix>]
//!   vsm reveal --market <pk> [--ticket <C> | --commitment <C> --side yes|no --salt <hex> --key-hash <hex>]
//!   vsm destination --owner <wallet>                the owner's token account of the pool mint (created if missing)
//!   vsm claim --market <pk> [--ticket <C>] [--to <wallet>] | --commitment <C> --destination <ta> --vk <hex> --sig <hex>
//!   vsm refund --market <pk> [--ticket <C>] [--to <wallet>] | --commitment <C> --side --salt --key-hash --destination --vk --sig
//!   vsm sweep --market <pk>
//!   vsm status --market <pk> [--json] [--public]
//!   vsm markets [--recent N]                        every v2 market made here, public view (JSON);
//!                                                   --recent: the unfinished ones and the N last finished of each
//!                                                   (asset, round length) pair
//!   vsm ticket --market <pk> --commitment <C>       {state, key_hash} read from chain (JSON)
//!   vsm tickets --market <pk>                       every ticket of a market, newest first (JSON)
//!   vsm price [--asset A] | vsm price-history [--asset A] --from <unix> --to <unix>   A/USD, A = SOL|BTC|ETH (JSON)
//!   vsm candles [--asset A] [--from <unix>]         the closed 1-second candles of Binance spot from that second on (JSON)
//!   vsm oracle [--once] [--round <secs> | --rounds <secs,secs,..>] [--reveal <secs>] [--assets SOL,BTC,ETH] [--seed N]
//!              [--tick <secs>] [--on-demand <secs> [--warmup <secs>] [--gap <secs>]] [--dry-run]
//!                                                   rounds: open, seed, lock, resolve with Falcon, pay the house, sweep.
//!                                                   --tick: seconds between two looks at the price (5).
//!                                                   --on-demand: rounds only while the node saw a player in the last
//!                                                   <secs> (GET /api/markets?active=1); the first one locks --warmup
//!                                                   (75) s later, the next ones back to back. Without it: the fixed grid.
//!                                                   --rounds 10,60,300,3600: one chain of rounds per (asset, length), each
//!                                                   only while the node saw a player on that very pair (demand.json), each
//!                                                   length with its own warm-up and gap (`tier`). Under 300 s a round settles
//!                                                   on Binance's 1-second candles, and the loop ticks every 2 s meanwhile.
//!   vsm play-start --owner <wallet>                 what a wallet needs to bet from its own token account (JSON, maybe a tx to sign)
//!   vsm play-transfer --owner <wallet> --to <wallet> --amount <base units>   a transfer of play dollars for the wallet to sign (JSON)
//!   vsm play-submit --tx <base64> [--owner <wallet>]   send a play-start or play-transfer transaction once the wallet signed it
//!   vsm play-balance --owner <wallet>               {token_account, exists, balance, allowance, ready}
//!   vsm play-sign --keypair <file> --tx <base64>    test helper: add a local keypair's signature to a transaction
//!   vsm play-ticket --market <pk> --side yes|no --owner <wallet> [--key <file>]
//!                                                   test helper: what a browser makes for one bet (--key: one FN-DSA-512 key for many)
//!   vsm close-buffer --buffer <pk>                  rent back from a bet interrupted mid-verification
//!
//! Two ways to bet. `--side` keeps the side, the salt and a fresh FN-DSA-512 key
//! on this machine. `--commitment` relays a bet made elsewhere (the browser): this
//! machine sees only C, and the program moves that ticket's money only on a
//! signature by the key inside C, so reveal/claim/refund here are relays too.
//!
//! State (keys, notes, ticket secrets) lives in ~/.vineland/devnet/sealed/,
//! never in the repo. Devnet only: the RPC is refused if it is mainnet.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use solana_client::client_error::Result as ClientResult;
use solana_client::nonblocking::rpc_client::RpcClient as AsyncRpcClient;
use solana_client::rpc_client::{RpcClient, RpcClientConfig};
use solana_client::rpc_request::RpcRequest;
use solana_client::rpc_sender::{RpcSender, RpcTransportStats};
use solana_sdk::commitment_config::CommitmentConfig;
use solana_sdk::program_option::COption;
use solana_sdk::program_pack::Pack;
use solana_sdk::{
    instruction::Instruction,
    pubkey::Pubkey,
    signature::{read_keypair_file, write_keypair_file, Keypair, Signature, Signer},
    system_instruction,
    transaction::Transaction,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vineland_client::market::{self as mk, MarketState, MyTicket, TicketSecret, TicketState};
use vineland_client::v2::{self, allow_ix, deposit_ix, insert_ixs, token_account_ixs, withdraw_ix, Rpc, VERIFIER_ID};
use vineland_client::{prove_withdraw_bound, staged_withdraw_txs, tree_from_deposits, Note};
use riverrun_m31_verifier::client as staged_client;

const NOTE: u64 = 1_000_000;
const FEE_BPS: u16 = 197;
const K_MIN: u32 = 3;
/// The hourly markets made before rounds: their reveal window and resolve deadline.
const ORACLE_WINDOW_MIN: i64 = 10;
const ORACLE_DEADLINE_MIN: i64 = 24 * 60;
/// Rounds: bets lock when a round starts; it is live for `round` seconds.
const ROUND_SECS: i64 = 300;
const ROUND_REVEAL_SECS: i64 = 75;
/// The resolver may answer until this long after a round ends; after that the market is void.
const ROUND_DEADLINE_SECS: i64 = 900;
/// A round is only opened while bets still have this long to land.
const ROUND_MIN_OPEN_SECS: i64 = 20;
const ORACLE_TICK_SECS: u64 = 5;
/// Binance stands in for a round's price only once CoinGecko has been silent this long past the boundary.
const FALLBACK_AFTER_SECS: i64 = 60;
/// A missed open is taken from the price history only if a point lies this close to the lock.
const BACKFILL_MAX_GAP_SECS: i64 = 150;
/// The price history has one point every five minutes: it can date a lock only on that grid.
const HISTORY_STEP_SECS: i64 = 300;
/// On demand, the first round after an idle spell locks this long after it is asked for,
/// and every lock time is a multiple of DEMAND_STEP_SECS.
const ROUND_WARMUP_SECS: i64 = 75;
const DEMAND_STEP_SECS: i64 = 5;
/// A round settled strictly (on demand, or locked off the history's grid) takes for its lock
/// or its end only a price the source dated within this long after that moment. A moment
/// the oracle did not see is never guessed: the round stays unresolved and refunds.
const OBSERVE_WITHIN_SECS: i64 = 90;
/// How long past that the oracle still waits for a price already dated in time to show up.
const SHOWS_UP_WITHIN_SECS: i64 = 30;
/// For this long after a lock or an end, while the round is still owed that price, a tick
/// only reads the price: the transactions that can wait (claims, sweeps, new rounds) do.
const READING_FIRST_SECS: i64 = 90;
/// How long after its end the oracle keeps settling a round (house claim, sweep).
const ROUND_SETTLE_SECS: i64 = 3600;
/// The relayer pays the rent of every house ticket; below this it stops seeding.
const SEED_MIN_RELAYER_LAMPORTS: u64 = 50_000_000;
/// Playing from a wallet: the node tops a low balance up to PLAY_GRANT_TO play dollars, and the
/// wallet approves the relayer for PLAY_APPROVE once (again when under PLAY_MIN_ALLOWANCE).
const PLAY_GRANT_TO: u64 = 20_000_000;
const PLAY_APPROVE: u64 = 1_000_000_000;
const PLAY_MIN_ALLOWANCE: u64 = 100_000_000;
/// The same three amounts for a pool whose ticket costs `ticket`: unchanged while a ticket is
/// about a dollar, and a hundred tickets of play dollars (ten thousand approved, twenty kept
/// approved) once the pool's note is larger.
fn play_grant_to(ticket: u64) -> u64 {
    if 2 * ticket <= PLAY_GRANT_TO { PLAY_GRANT_TO } else { 100 * ticket }
}
fn play_approve(ticket: u64) -> u64 {
    if 100 * ticket <= PLAY_APPROVE { PLAY_APPROVE } else { 10_000 * ticket }
}
fn play_min_allowance(ticket: u64) -> u64 {
    if 20 * ticket <= PLAY_MIN_ALLOWANCE { PLAY_MIN_ALLOWANCE } else { 20 * ticket }
}

#[derive(Serialize, Deserialize, Clone)]
struct Member {
    keypair: String,
    token: String,
    note: Note,
    commitment: String,
    spent: bool,
}

#[derive(Serialize, Deserialize, Clone)]
struct MarketEntry {
    market: String,
    market_id: u64,
    question: String,
    resolve_sig: Option<String>,
    #[serde(default)]
    close_ts: Option<i64>,
    /// Made by `vsm oracle`: P is the threshold, price_close what it observed at close.
    #[serde(default)]
    oracle: bool,
    #[serde(default)]
    price_open: Option<f64>,
    #[serde(default)]
    price_close: Option<f64>,
    /// SOL | BTC | ETH; markets made before assets existed are SOL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asset: Option<String>,
    /// A round (`vsm oracle`): bets lock at close_ts, the round is live until end_ts, and
    /// price_open is what the source showed first at or after the lock (null until then).
    /// Entries without it are the hourly threshold markets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    round_secs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end_ts: Option<i64>,
    /// When the price source last updated the open / close price it gave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open_obs_ts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    close_obs_ts: Option<i64>,
    /// House tickets on each side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seeds: Option<u32>,
    /// The reveal window asked at creation (the chain holds the one that counts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reveal_secs: Option<i64>,
    /// What the round settles on when that is not CoinGecko: "binance-1s", set at creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    /// A swept market's last numbers, so listing it costs no RPC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fin: Option<Final>,
}

impl MarketEntry {
    fn asset(&self) -> &str {
        self.asset.as_deref().unwrap_or("SOL")
    }
    /// When the price that decides the market is read: a round's end, an hourly market's close.
    fn end(&self) -> Option<i64> {
        self.end_ts.or(self.close_ts)
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct Final {
    close_ts: i64,
    resolve_deadline_ts: i64,
    reveal_end_ts: i64,
    ticket_amount: u64,
    pot: u64,
    sealed_count: u32,
    outcome: u8,
    winners: u32,
    share: u64,
}

/// The house seeds every round with this one FN-DSA-512 key (hex).
#[derive(Serialize, Deserialize, Clone)]
struct HouseKey {
    sk: String,
    vk: String,
    key_hash: String,
}

/// (symbol, CoinGecko id, Binance USDT pair) for every asset the oracle lists. The long tail
/// (BONK, WIF, JUP) has no pair here: CoinGecko alone prices it to every digit, so it runs only
/// the rounds CoinGecko settles and nothing stands in when CoinGecko is silent.
const ASSETS: [(&str, &str, &str); 6] = [
    ("SOL", "solana", "SOLUSDT"),
    ("BTC", "bitcoin", "BTCUSDT"),
    ("ETH", "ethereum", "ETHUSDT"),
    ("BONK", "bonk", ""),
    ("WIF", "dogwifcoin", ""),
    ("JUP", "jupiter-exchange-solana", ""),
];
/// The oracle opens no new market while the operator (who pays market rent) holds less.
const ORACLE_MIN_OPERATOR_LAMPORTS: u64 = 30_000_000;

/// Rounds shorter than this settle on Binance's 1-second candles; the others on CoinGecko.
const CANDLE_BELOW_SECS: i64 = 300;
/// The `source` of a round that settles on those candles, and of their points in prices.jsonl.
const BINANCE_1S: &str = "binance-1s";
/// A candle counts only if it is in hand within this many seconds of the second it opens at.
const CANDLE_WITHIN_SECS: i64 = 30;
/// A finish equal to the start walks forward at most this many seconds.
const TIE_WALK_SECS: i64 = 10;
/// Seconds between two ticks while a round settles on candles, or a player waits for one.
const FAST_TICK_SECS: u64 = 2;
/// How far back the chart's feed starts when an asset's candles are read for the first time.
const CANDLE_FEED_BACK_SECS: i64 = 60;

fn asset_info(sym: &str) -> (&'static str, &'static str, &'static str) {
    ASSETS
        .iter()
        .copied()
        .find(|(s, _, _)| s.eq_ignore_ascii_case(sym))
        .unwrap_or_else(|| die(&format!("unknown asset {sym}: one of SOL, BTC, ETH, BONK, WIF, JUP")))
}

/// Whether the asset has Binance 1-second candles to settle a short round on.
fn has_candles(sym: &str) -> bool {
    ASSETS.iter().any(|(s, _, pair)| s.eq_ignore_ascii_case(sym) && !pair.is_empty())
}

#[derive(Serialize, Deserialize, Default)]
struct State {
    pool: String,
    mint: String,
    treasury: String,
    operator: String,
    relayer: String,
    oracle: Option<String>,
    resolver: Option<String>,
    members: Vec<Member>,
    markets: Vec<MarketEntry>,
    tickets: Vec<TicketSecret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    house: Option<HouseKey>,
    /// The pool the engine was set up with, once `stake-pool` put a larger one in `pool`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pool_small: Option<String>,
}

fn dir() -> PathBuf {
    let d = PathBuf::from(std::env::var("HOME").unwrap()).join(".vineland/devnet/sealed");
    std::fs::create_dir_all(&d).expect("state dir");
    d
}
fn load() -> State {
    let p = dir().join("state.json");
    std::fs::read(&p).ok().map(|b| serde_json::from_slice(&b).expect("state.json")).unwrap_or_default()
}
fn save(s: &State) {
    let p = dir().join("state.json");
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s).unwrap()).expect("write state");
    std::fs::rename(tmp, p).expect("rename state");
}
/// An exclusive advisory lock on a file in the state dir, released on drop.
fn file_lock(name: &str) -> std::fs::File {
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir().join(name)).expect("lock file");
    f.lock().expect("lock");
    f
}
/// Read-modify-write of state.json under a lock. The node's bets, the oracle and
/// the CLI run as separate processes; a long bet must never write back a stale
/// copy over a market the oracle created meanwhile.
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let _held = file_lock("state.lock");
    let mut s = load();
    let out = f(&mut s);
    save(&s);
    out
}
fn new_key(name: &str) -> (Keypair, String) {
    let path = dir().join(format!("{name}.json"));
    assert!(!path.exists(), "refusing to overwrite {}", path.display());
    let k = Keypair::new();
    write_keypair_file(&k, &path).expect("write keypair");
    (k, path.to_string_lossy().into_owned())
}
fn key(path: &str) -> Keypair {
    read_keypair_file(path).unwrap_or_else(|e| panic!("{path}: {e}"))
}
fn pkey(s: &str) -> Pubkey {
    s.parse().unwrap_or_else(|_| die(&format!("not a pubkey: {s}")))
}
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}
fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1)
}
/// An RPC call slower than this says so on stderr.
const SLOW_RPC_SECS: f64 = 2.0;
/// How long a stamp in the state directory stands for the mainnet check (see `rpc`).
const CLUSTER_STAMP_SECS: i64 = 300;

/// What a slow RPC call leaves on stderr. `vsm-node` keeps the last one of a bet in its job.
fn slow_line(method: &str, took: Duration) -> Option<String> {
    (took.as_secs_f64() > SLOW_RPC_SECS).then(|| format!("slow rpc: {method} took {:.1} s", took.as_secs_f64()))
}

/// The RPC transport, with every call timed. The Solana client sleeps inside a call
/// when the RPC answers 429 (for as long as its Retry-After says, up to five times),
/// and nothing else shows that wait. Wraps a whole client only to reach its
/// transport, which `solana-client` does not export by itself.
struct TimedSender(AsyncRpcClient);

impl RpcSender for TimedSender {
    // `async fn send`, written the way #[async_trait] expands it: no new dependency.
    fn send<'a, 't>(
        &'a self,
        request: RpcRequest,
        params: serde_json::Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ClientResult<serde_json::Value>> + Send + 't>>
    where
        'a: 't,
        Self: 't,
    {
        Box::pin(async move {
            let started = Instant::now();
            let out = self.0.send::<serde_json::Value>(request, params).await;
            if let Some(line) = slow_line(&request.to_string(), started.elapsed()) {
                eprintln!("{line}");
            }
            out
        })
    }
    fn get_transport_stats(&self) -> RpcTransportStats {
        self.0.get_transport_stats()
    }
    fn url(&self) -> String {
        self.0.url()
    }
}

/// A `confirmed` client over `inner`'s transport, timed.
fn timed_client(inner: AsyncRpcClient) -> RpcClient {
    RpcClient::new_sender(TimedSender(inner), RpcClientConfig::with_commitment(CommitmentConfig::confirmed()))
}

/// `Rpc::new(url)` with every call timed.
fn rpc_at(url: String) -> Rpc {
    Rpc { client: timed_client(AsyncRpcClient::new_with_commitment(url.clone(), CommitmentConfig::confirmed())), url }
}

/// The stamp a process leaves after the RPC at `url` proved not to be mainnet:
/// sha256 of the URL (it may carry an API key) and when.
fn cluster_stamp(url: &str, at: i64) -> String {
    serde_json::json!({"rpc": hex::encode(Sha256::digest(url.as_bytes())), "at": at}).to_string()
}

/// Whether `stamp` says that this very `url` passed the mainnet check less than
/// CLUSTER_STAMP_SECS before `t`. Never for a URL that names mainnet.
fn cluster_stamp_holds(stamp: &str, url: &str, t: i64) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(stamp) else { return false };
    !url.to_ascii_lowercase().contains("mainnet")
        && v["rpc"].as_str() == Some(hex::encode(Sha256::digest(url.as_bytes())).as_str())
        && v["at"].as_i64().is_some_and(|at| (0..CLUSTER_STAMP_SECS).contains(&(t - at)))
}

/// Every process asks the cluster for its genesis hash before anything else and
/// refuses mainnet. Under VINELAND_CLUSTER_STAMP=1 (off unless the operator sets it,
/// for a node that starts a `vsm` per request on a rate-limited RPC) a process that
/// got the answer leaves a stamp in the state directory, and for CLUSTER_STAMP_SECS
/// the next ones take it instead of asking again: same URL only, and a URL that
/// names mainnet is refused whatever the stamp says.
fn rpc() -> Rpc {
    let r = rpc_at(std::env::var("VINELAND_RPC").unwrap_or_else(|_| "https://api.devnet.solana.com".into()));
    let stamp = std::env::var("VINELAND_CLUSTER_STAMP").is_ok_and(|v| v == "1").then(|| dir().join("cluster.ok"));
    if stamp.as_ref().is_some_and(|p| std::fs::read_to_string(p).is_ok_and(|text| cluster_stamp_holds(&text, &r.url, now()))) {
        return r;
    }
    if let Err(e) = r.refuse_mainnet() {
        die(&format!("devnet only: {}", e.lines().next().unwrap_or("")));
    }
    if let Some(p) = stamp {
        // Best effort: without a stamp the next process asks for itself.
        let tmp = p.with_extension(format!("ok.{}", std::process::id()));
        let _ = std::fs::write(&tmp, cluster_stamp(&r.url, now())).and_then(|_| std::fs::rename(&tmp, &p));
    }
    r
}
fn land(r: &Rpc, label: &str, ixs: &[Instruction], payer: &Keypair, extra: &[&Keypair]) -> Signature {
    match r.land(ixs, payer, extra) {
        Ok((sig, _)) => {
            eprintln!("  {label:<44} {sig}");
            sig
        }
        Err(e) => die(&format!("  {label:<44} FAIL {}", v2::explain(e.lines().next().unwrap_or("")))),
    }
}
fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}
fn need(args: &[String], flag: &str) -> String {
    arg(args, flag).unwrap_or_else(|| {
        eprintln!("missing {flag}");
        std::process::exit(2)
    })
}
fn flag(args: &[String], f: &str) -> bool {
    args.iter().any(|a| a == f)
}
fn side_arg(s: &str) -> u8 {
    match s {
        "yes" | "1" => 1,
        "no" | "0" => 0,
        _ => {
            eprintln!("side/outcome must be yes or no");
            std::process::exit(2)
        }
    }
}
fn hex_arg(s: &str, len: usize, what: &str) -> Vec<u8> {
    match hex::decode(s) {
        Ok(b) if b.len() == len => b,
        _ => {
            eprintln!("{what} must be {len} bytes of hex");
            std::process::exit(2)
        }
    }
}
fn h32(s: &str, what: &str) -> [u8; 32] {
    hex_arg(s, 32, what).try_into().unwrap()
}
fn progress(json: bool, stage: &str, landed: usize, total: usize) {
    if json {
        println!("{}", serde_json::json!({"stage": stage, "landed": landed, "total": total}));
    }
}
fn market_state(r: &Rpc, m: &Pubkey) -> MarketState {
    match r.client.get_account(m) {
        Ok(a) if a.owner == mk::MARKET_ID => MarketState::parse(&a.data).unwrap_or_else(|| die("not a sealed market")),
        Ok(_) => die("that market belongs to another program version"),
        Err(_) => die("no such market account"),
    }
}
fn entry<'a>(s: &'a State, m: &Pubkey) -> &'a MarketEntry {
    s.markets.iter().find(|e| e.market == m.to_string()).unwrap_or_else(|| die("market not created from this machine"))
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cmd = a.get(1).map(String::as_str).unwrap_or("help");
    let cmd = if flag(&a, "--help") || flag(&a, "-h") { "help" } else { cmd };
    let market = || pkey(&need(&a, "--market"));
    match cmd {
        "setup" => setup(arg(&a, "--members").map(|n| n.parse().unwrap()).unwrap_or(4)),
        "add-members" => add_members(need(&a, "--n").parse().unwrap()),
        "stake-pool" => stake_pool(need(&a, "--note").parse().unwrap_or_else(|_| die("--note must be a number of base units")), flag(&a, "--dry")),
        "resolver" => resolver(),
        "create" => {
            let close_at = match (arg(&a, "--close-at"), arg(&a, "--close-in")) {
                (Some(t), _) => t.parse().unwrap(),
                (None, Some(m)) => now() + m.parse::<i64>().unwrap() * 60,
                _ => die("--close-at <unix> or --close-in <min>"),
            };
            // Seconds when given (rounds), minutes otherwise.
            let secs = |in_secs: &str, in_min: &str, default_min: i64| match arg(&a, in_secs) {
                Some(n) => n.parse::<i64>().unwrap_or_else(|_| die(&format!("{in_secs} must be seconds"))),
                None => arg(&a, in_min).map(|n| n.parse::<i64>().unwrap()).unwrap_or(default_min) * 60,
            };
            create(
                &need(&a, "--question"),
                close_at,
                secs("--deadline-secs", "--deadline-in", 24 * 60),
                secs("--window-secs", "--window", 60),
                arg(&a, "--price-open").map(|p| p.parse().unwrap()),
                arg(&a, "--asset").map(|x| asset_info(&x).0.to_string()),
                arg(&a, "--round").map(|n| n.parse().unwrap_or_else(|_| die("--round must be seconds"))),
                arg(&a, "--source").map(|x| if x == BINANCE_1S { x } else { die("--source must be binance-1s") }),
            );
        }
        "bet" => {
            let how = match (arg(&a, "--side"), arg(&a, "--commitment")) {
                (Some(s), None) => Bet::Local(side_arg(&s)),
                (None, Some(c)) => Bet::Relay(h32(&c, "commitment")),
                _ => die("exactly one of --side or --commitment"),
            };
            let owner = arg(&a, "--owner").map(|o| pkey(&o));
            let checked = arg(&a, "--ticket-amount").map(|n| n.parse::<u64>().unwrap_or_else(|_| die("--ticket-amount must be a number of base units")));
            if checked.is_some() && !(flag(&a, "--fast") && owner.is_some()) {
                die("--ticket-amount needs --fast --owner")
            }
            if flag(&a, "--fast") {
                bet_fast(&market(), how, flag(&a, "--progress-json"), owner, checked)
            } else if owner.is_some() {
                die("--owner needs --fast")
            } else {
                bet(&market(), how, flag(&a, "--progress-json"))
            }
        }
        "seed" => seed(&market(), arg(&a, "--n").map(|n| n.parse().unwrap_or_else(|_| die("--n must be a number"))).unwrap_or(1)),
        "resolve" => resolve(
            &market(),
            side_arg(&need(&a, "--outcome")),
            arg(&a, "--price-close").map(|p| p.parse().unwrap()),
            arg(&a, "--close-obs-ts").map(|p| p.parse().unwrap_or_else(|_| die("--close-obs-ts must be unix seconds"))),
        ),
        "reveal" => match arg(&a, "--commitment") {
            Some(c) => reveal_relay(
                &market(),
                &h32(&c, "commitment"),
                side_arg(&need(&a, "--side")),
                &h32(&need(&a, "--salt"), "salt"),
                &h32(&need(&a, "--key-hash"), "key hash"),
            ),
            None => reveal(&market(), arg(&a, "--ticket")),
        },
        "destination" => println!("{}", destination(&rpc(), &load(), &pkey(&need(&a, "--owner")))),
        "claim" | "refund" => match arg(&a, "--commitment") {
            Some(c) => {
                let open = (cmd == "refund").then(|| {
                    (side_arg(&need(&a, "--side")), h32(&need(&a, "--salt"), "salt"), h32(&need(&a, "--key-hash"), "key hash"))
                });
                pay_relay(
                    &market(),
                    &h32(&c, "commitment"),
                    open,
                    &pkey(&need(&a, "--destination")),
                    &hex_arg(&need(&a, "--vk"), mk::VK_LEN, "vk"),
                    &hex::decode(need(&a, "--sig")).unwrap_or_else(|_| die("sig must be hex")),
                )
            }
            None => pay_local(&market(), cmd == "refund", arg(&a, "--ticket"), arg(&a, "--to").map(|t| pkey(&t))),
        },
        "sweep" => sweep(&market()),
        "status" => status(&market(), flag(&a, "--json"), flag(&a, "--public")),
        "markets" => markets(arg(&a, "--recent").map(|n| n.parse().unwrap_or_else(|_| die("--recent must be a number")))),
        "ticket" => ticket(&market(), &h32(&need(&a, "--commitment"), "commitment")),
        "tickets" => tickets(&market()),
        "price" => price(asset_info(&arg(&a, "--asset").unwrap_or_else(|| "SOL".into())).0),
        "price-history" => price_history(
            asset_info(&arg(&a, "--asset").unwrap_or_else(|| "SOL".into())).0,
            need(&a, "--from").parse().unwrap_or_else(|_| die("--from must be unix seconds")),
            need(&a, "--to").parse().unwrap_or_else(|_| die("--to must be unix seconds")),
        ),
        "candles" => {
            let asset = asset_info(&arg(&a, "--asset").unwrap_or_else(|| "SOL".into())).0;
            let from = arg(&a, "--from").map(|t| t.parse().unwrap_or_else(|_| die("--from must be unix seconds"))).unwrap_or_else(|| now() - 10);
            match candles(asset, from, 30) {
                Ok(list) => println!("{}", serde_json::json!({"asset": asset, "source": BINANCE_1S, "now": now(), "candles": list})),
                Err(e) => die(&format!("candles: {e}")),
            }
        }
        "oracle" => oracle(flag(&a, "--once"), RoundCfg::from_args(&a)),
        "play-start" => play_start(&pkey(&need(&a, "--owner"))),
        "play-submit" => play_submit(&need(&a, "--tx"), arg(&a, "--owner").map(|o| pkey(&o)), flag(&a, "--cosign")),
        "play-balance" => play_balance(&pkey(&need(&a, "--owner"))),
        "play-transfer" => play_transfer(
            &pkey(&need(&a, "--owner")),
            &pkey(&need(&a, "--to")),
            need(&a, "--amount").parse().unwrap_or_else(|_| die("--amount must be a whole number of base units")),
        ),
        "play-sign" => play_sign(&need(&a, "--keypair"), &need(&a, "--tx")),
        "play-ticket" => play_ticket(&market(), side_arg(&need(&a, "--side")), &pkey(&need(&a, "--owner")), arg(&a, "--key")),
        "close-buffer" => close_buffer(&pkey(&need(&a, "--buffer"))),
        _ => {
            let usage = include_str!("vsm.rs").lines().skip(2).map(|l| l.trim_start_matches("//!")).take_while(|l| !l.trim().is_empty());
            eprintln!("{}", usage.collect::<Vec<_>>().join("\n"));
            std::process::exit(if cmd == "help" { 0 } else { 2 })
        }
    }
}

/// A fresh test dollar, treasury and pool, and `n` members who each deposit one note.
fn setup(n: usize) {
    let r = rpc();
    assert!(load().pool.is_empty(), "already set up (state.json has a pool)");
    let home = std::env::var("HOME").unwrap();
    let payer = key(&format!("{home}/.config/solana/id.json"));
    let (operator, op_path) = new_key("operator");
    let (relayer, rl_path) = new_key("relayer");
    let mint = Keypair::new();
    let treasury = Keypair::new();
    let pool = v2::pool_address(&operator.pubkey(), &mint.pubkey());
    let ta_rent = r.client.get_minimum_balance_for_rent_exemption(165).unwrap();
    let mint_rent = r.client.get_minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN).unwrap();
    let fund = vec![
        system_instruction::transfer(&payer.pubkey(), &operator.pubkey(), 150_000_000),
        system_instruction::transfer(&payer.pubkey(), &relayer.pubkey(), 1_700_000_000),
    ];
    land(&r, "fund operator, relayer", &fund, &payer, &[]);
    let mut ixs = vec![
        system_instruction::create_account(&operator.pubkey(), &mint.pubkey(), mint_rent, spl_token::state::Mint::LEN as u64, &spl_token::id()),
        spl_token::instruction::initialize_mint2(&spl_token::id(), &mint.pubkey(), &operator.pubkey(), None, 6).unwrap(),
    ];
    ixs.extend(token_account_ixs(&operator.pubkey(), &treasury.pubkey(), &mint.pubkey(), &operator.pubkey(), ta_rent));
    land(&r, "create test dollar + treasury", &ixs, &operator, &[&mint, &treasury]);
    land(&r, "initialize pool", &[v2::initialize_ix(&operator.pubkey(), &mint.pubkey(), &treasury.pubkey(), NOTE, FEE_BPS, K_MIN)], &operator, &[]);
    with_state(|s| {
        s.pool = pool.to_string();
        s.mint = mint.pubkey().to_string();
        s.treasury = treasury.pubkey().to_string();
        s.operator = op_path;
        s.relayer = rl_path;
    });
    add_members(n);
    println!("pool {pool}\nmint {}\nmembers {n}", mint.pubkey());
}

/// A second pool on the same test dollar, with a larger note and no fee, under an authority
/// of its own (a pool's address is its authority and its mint). A market takes its ticket
/// from the pool in state.json when it is created, so from here on a position costs `note`;
/// markets already open keep theirs. The first pool stays in state as `pool_small`.
/// `--dry` only says what the new pool's accounts cost in rent.
fn stake_pool(note: u64, dry: bool) {
    let r = rpc();
    let s = load();
    assert!(!s.pool.is_empty(), "run `vsm setup` first");
    let relayer = key(&s.relayer);
    let (mint, treasury) = (pkey(&s.mint), pkey(&s.treasury));
    let first = pkey(s.pool_small.as_deref().unwrap_or(&s.pool));
    // what the first pool's three accounts hold in rent is what the new one's will
    let rent: u64 = [first, v2::tree_address(&first), v2::vault_address(&first)]
        .iter()
        .map(|a| r.client.get_account(a).map(|x| x.lamports).unwrap_or_else(|e| die(&format!("{a}: {e}"))))
        .sum();
    let relayer_lamports = r.client.get_balance(&relayer.pubkey()).unwrap_or(0);
    if dry {
        println!("{}", serde_json::json!({"dry_run": true, "rent_lamports": rent, "relayer_lamports": relayer_lamports, "note": note}));
        return;
    }
    let path = dir().join("stakes.json");
    let authority = if path.exists() { key(&path.to_string_lossy()) } else { new_key("stakes").0 };
    let pool = v2::pool_address(&authority.pubkey(), &mint);
    if r.client.get_account(&pool).is_err() {
        let have = r.client.get_balance(&authority.pubkey()).unwrap_or(0);
        // and what the authority itself must keep to stay rent-exempt once the three are paid for
        let need = rent + 1_000_000;
        if have < need {
            land(&r, "fund the larger pool's authority", &[system_instruction::transfer(&relayer.pubkey(), &authority.pubkey(), need - have)], &relayer, &[]);
        }
        land(&r, "initialize the larger pool", &[v2::initialize_ix(&authority.pubkey(), &mint, &treasury, note, 0, K_MIN)], &authority, &[]);
    }
    let p = r.pool(&pool).unwrap_or_else(|e| die(&format!("the larger pool: {e}")));
    with_state(|s| {
        if s.pool != pool.to_string() {
            s.pool_small = Some(s.pool.clone());
            s.pool = pool.to_string();
        }
    });
    println!("{}", serde_json::json!({"pool": pool.to_string(), "note": p.note_amount, "ticket": p.note_amount - p.fee(), "rent_lamports": rent}));
}

/// `n` new members in the existing pool: each gets one test dollar, is approved,
/// deposits one note, and the relayer folds the new leaves (in deposit order).
fn add_members(n: usize) {
    let r = rpc();
    let s = load();
    assert!(!s.pool.is_empty(), "run `vsm setup` first");
    let home = std::env::var("HOME").unwrap();
    let payer = key(&format!("{home}/.config/solana/id.json"));
    let operator = key(&s.operator);
    let relayer = key(&s.relayer);
    let (pool, mint) = (pkey(&s.pool), pkey(&s.mint));
    let ta_rent = r.client.get_minimum_balance_for_rent_exemption(165).unwrap();
    let start = s.members.len();
    let members: Vec<(Keypair, String)> = (start..start + n).map(|i| new_key(&format!("member{i}"))).collect();
    let fund: Vec<Instruction> = members.iter().map(|(m, _)| system_instruction::transfer(&payer.pubkey(), &m.pubkey(), 10_000_000)).collect();
    land(&r, &format!("fund {n} members"), &fund, &payer, &[]);
    let mut leaves = vec![];
    for (k, (m, path)) in members.iter().enumerate() {
        let i = start + k;
        let note = Note::new(&pool);
        let ta = Keypair::new();
        let mut ixs = token_account_ixs(&operator.pubkey(), &ta.pubkey(), &mint, &m.pubkey(), ta_rent);
        ixs.push(spl_token::instruction::mint_to(&spl_token::id(), &mint, &ta.pubkey(), &operator.pubkey(), &[], NOTE).unwrap());
        land(&r, &format!("member {i}: token account + 1 test dollar"), &ixs, &operator, &[&ta]);
        land(&r, &format!("operator approves member {i}"), &[allow_ix(&pool, &operator.pubkey(), &m.pubkey())], &operator, &[]);
        land(&r, &format!("member {i} deposits one note"), &[deposit_ix(&pool, &mint, &m.pubkey(), &ta.pubkey(), note.commitment())], m, &[]);
        leaves.push((i, note.commitment()));
        with_state(|s| s.members.push(Member { keypair: path.clone(), token: ta.pubkey().to_string(), commitment: hex::encode(note.commitment()), note, spent: false }));
    }
    for (i, c) in leaves {
        for part in 0..3 {
            land(&r, &format!("fold leaf {i} ({}/3)", part + 1), &insert_ixs(&pool, c), &relayer, &[]);
        }
    }
    println!("members {}..{}", start, start + n);
}

/// The FN-DSA-512 resolver key for this program version. The oracle keypair and
/// the Falcon key on disk are reused; only the on-chain account is new.
fn resolver() {
    let r = rpc();
    let s = load();
    let operator = key(&s.operator);
    let (oracle, oracle_path) = match &s.oracle {
        Some(p) => (key(p), p.clone()),
        None => new_key("oracle"),
    };
    let (sk_path, vk_path) = (dir().join("resolver-fndsa512.key"), dir().join("resolver-fndsa512.pub"));
    let vk = match std::fs::read(&vk_path) {
        Ok(vk) => vk,
        Err(_) => {
            assert!(!sk_path.exists(), "refusing to overwrite {}", sk_path.display());
            let (sk, vk) = mk::falcon_keygen();
            std::fs::write(&sk_path, &sk).expect("write signing key");
            std::fs::write(&vk_path, &vk).expect("write verifying key");
            vk
        }
    };
    let resolver = mk::resolver_address(&oracle.pubkey());
    if r.client.get_account(&resolver).is_err() {
        if r.client.get_balance(&oracle.pubkey()).unwrap_or(0) < 15_000_000 {
            land(&r, "fund oracle", &[system_instruction::transfer(&operator.pubkey(), &oracle.pubkey(), 20_000_000)], &operator, &[]);
        }
        land(&r, "init resolver key", &[mk::init_resolver_key_ix(&oracle.pubkey())], &oracle, &[]);
        for (i, w) in mk::write_resolver_key_ixs(&oracle.pubkey(), &vk).into_iter().enumerate() {
            land(&r, &format!("write FN-DSA-512 key ({}/2)", i + 1), &[w], &oracle, &[]);
        }
        land(&r, "lock resolver key", &[mk::lock_resolver_key_ix(&oracle.pubkey())], &oracle, &[]);
    } else {
        eprintln!("  resolver key already on chain for this program");
    }
    with_state(|s| {
        s.oracle = Some(oracle_path);
        s.resolver = Some(resolver.to_string());
    });
    println!("resolver {resolver}");
}

#[allow(clippy::too_many_arguments)]
fn create(question: &str, close_ts: i64, deadline_secs: i64, window_secs: i64, price_open: Option<f64>, asset: Option<String>, round: Option<i64>, source: Option<String>) -> Pubkey {
    let r = rpc();
    let s = load();
    let operator = key(&s.operator);
    let oracle = key(s.oracle.as_ref().unwrap_or_else(|| die("run `vsm resolver` first")));
    let qh: [u8; 32] = Sha256::digest(question.as_bytes()).into();
    let deadline_ts = close_ts + deadline_secs;
    // The next id, unless its account is already on chain: an earlier try landed and its
    // answer was lost, so the state never heard of it. If it is this very market it is
    // recorded now; anything else is stepped over. Left alone, that one lost answer would
    // refuse every later market with "already in use".
    let mut id = with_state(|s| s.markets.iter().map(|e| e.market_id).max().unwrap_or(0) + 1);
    let mut on_chain = false;
    for _ in 0..32 {
        match r.account(&mk::market_address(&operator.pubkey(), id)).unwrap_or_else(|e| die(&format!("rpc: {e}"))) {
            None => break,
            Some(a) => {
                let found = Some(a).filter(|a| a.owner == mk::MARKET_ID).and_then(|a| MarketState::parse(&a.data));
                if found.is_some_and(|m| same_market(&m, &qh, close_ts, deadline_ts, window_secs)) {
                    on_chain = true;
                    break;
                }
                id += 1;
            }
        }
    }
    if on_chain {
        eprintln!("  market {id} is on chain from an earlier try: recording it");
    } else {
        let ix = mk::create_market_ix(
            &operator.pubkey(),
            id,
            qh,
            close_ts,
            deadline_ts,
            window_secs,
            &pkey(&s.pool),
            &pkey(&s.mint),
            &pkey(&s.treasury),
            &mk::resolver_address(&oracle.pubkey()),
        );
        land(&r, "create market", &[ix], &operator, &[]);
    }
    let m = mk::market_address(&operator.pubkey(), id);
    with_state(|s| {
        s.markets.push(MarketEntry {
            market: m.to_string(),
            market_id: id,
            question: question.into(),
            resolve_sig: None,
            close_ts: Some(close_ts),
            oracle: price_open.is_some(),
            price_open,
            price_close: None,
            asset,
            round_secs: round,
            end_ts: round.map(|x| close_ts + x),
            open_obs_ts: None,
            close_obs_ts: None,
            seeds: None,
            reveal_secs: round.map(|_| window_secs),
            source,
            fin: None,
        })
    });
    println!("market {m}");
    m
}

/// The market account found at an id is the one `create` was asked for.
fn same_market(m: &MarketState, question_hash: &[u8; 32], close_ts: i64, deadline_ts: i64, window_secs: i64) -> bool {
    m.question_hash == *question_hash && m.close_ts == close_ts && m.resolve_deadline_ts == deadline_ts && m.reveal_window_secs == window_secs
}

enum Bet {
    /// Side chosen here: salt and FN-DSA-512 key made and kept on this machine.
    Local(u8),
    /// A commitment made elsewhere; this machine never learns the side.
    Relay([u8; 32]),
}

/// The ticket commitment: made here (and its secrets stored) for a local
/// bettor, or taken as given from a browser bettor.
fn new_commitment(r: &Rpc, market: &Pubkey, how: Bet, json: bool) -> [u8; 32] {
    match how {
        Bet::Local(side) => {
            let (sk, vk) = mk::falcon_keygen();
            let kh = mk::key_hash(&vk);
            let salt = rand_bytes();
            let c = mk::commitment(market, side, &salt, &kh);
            with_state(|s| {
                s.tickets.push(TicketSecret {
                    market: market.to_string(),
                    commitment: hex::encode(c),
                    side,
                    salt,
                    sk: Some(hex::encode(&sk)),
                    vk: Some(hex::encode(&vk)),
                    key_hash: Some(hex::encode(kh)),
                    destination: None,
                    payout: None,
                    payout_keypair: None,
                    claim_sig: None,
                })
            });
            c
        }
        Bet::Relay(c) => {
            if r.client.get_account(&mk::ticket_address(market, &c)).is_ok() {
                progress(json, "failed", 0, 0);
                die("a ticket with this commitment already exists");
            }
            c
        }
    }
}

/// A bet that cannot be placed: `code` rides on the progress line so the node can say why.
fn bet_failed(json: bool, code: &str, msg: &str) -> ! {
    if json {
        println!("{}", serde_json::json!({"stage": "failed", "landed": 0, "total": 0, "code": code}));
    }
    die(msg)
}

/// "0x1770" out of "... custom program error: 0x1770".
fn program_error(line: &str) -> Option<&str> {
    line.split("custom program error: ").nth(1).map(|c| c.split([';', ' ', '"']).next().unwrap_or(c).trim())
}

/// Why a wallet cannot pay for a ticket, if it cannot.
fn why_not(acct: &PlayAccount, ticket: u64) -> Option<(&'static str, &'static str)> {
    if acct.allowance < ticket {
        Some(("approve", "Approve play in your wallet to bet"))
    } else if acct.balance < ticket {
        Some(("funds", "You are out of play dollars"))
    } else {
        None
    }
}

/// The fast path: one transaction, sealed under the commitment. No STARK, so the
/// funding account is visible; the side is not, and the payout still needs the
/// bettor's Falcon signature. Two ways to fund it:
/// - `owner`: the wallet's own token account pays, moved by the relayer as the
///   delegate the wallet approved once (`vsm play-start`);
/// - no owner (the house, the CLI): the operator mints the ticket's play money to
///   the relayer, who pays.
///
/// `checked` (only with `owner`) is what a ticket costs, from a caller that read the
/// market and the wallet a moment ago: then no account is read before the send. The
/// program has the last word either way. A round that locked, an approval or a
/// balance that ran out and a commitment that already has a ticket all fail the
/// transaction itself, normally in the RPC's simulation, before any fee is paid.
fn bet_fast(market: &Pubkey, how: Bet, json: bool, owner: Option<Pubkey>, checked: Option<u64>) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let mint = pkey(&s.mint);
    let Some(owner) = owner else {
        let m = market_state(&r, market);
        if m.phase != 0 || now() >= m.close_ts {
            bet_failed(json, "locked", "this market is closed for bets");
        }
        progress(json, "opening", 0, 0);
        let c = new_commitment(&r, market, how, json);
        progress(json, "sealing", 0, 1);
        let operator = key(&s.operator);
        let funding = destination(&r, &s, &relayer.pubkey());
        let ixs = [
            spl_token::instruction::mint_to(&spl_token::id(), &mint, &funding, &operator.pubkey(), &[], m.ticket_amount).unwrap(),
            mk::bet_direct_ix(&relayer.pubkey(), market, &mint, &c, &funding, &relayer.pubkey()),
        ];
        return bet_sealed(json, &c, land(&r, "sealed bet (one transaction)", &ixs, &relayer, &[&operator]));
    };
    let ticket = checked.unwrap_or_else(|| {
        let m = market_state(&r, market);
        if m.phase != 0 || now() >= m.close_ts {
            bet_failed(json, "locked", "This round just locked");
        }
        // Checked before anything is sent, so a refusal costs the relayer no fee.
        if let Some((code, msg)) = why_not(&play_account(&r, &s, &owner), m.ticket_amount) {
            bet_failed(json, code, msg);
        }
        m.ticket_amount
    });
    progress(json, "opening", 0, 0);
    // A commitment made in the browser is not looked up first: the ticket is created
    // by the transaction, and the program refuses one that exists.
    let c = match how {
        Bet::Relay(c) => c,
        local => new_commitment(&r, market, local, json),
    };
    progress(json, "sealing", 0, 1);
    let ix = mk::bet_direct_ix(&relayer.pubkey(), market, &mint, &c, &v2::ata(&owner, &mint), &relayer.pubkey());
    match r.land(&[ix], &relayer, &[]) {
        Ok((sig, _)) => {
            eprintln!("  {:<44} {sig}", "sealed bet (from the wallet, one transaction)");
            bet_sealed(json, &c, sig)
        }
        Err(e) => {
            let line = e.lines().next().unwrap_or("");
            eprintln!("  sealed bet FAIL {line}");
            // 0x1770 is the market's AfterClose; the token program refuses a transfer
            // over the balance or the approval with 0x1, a foreign delegate with 0x4;
            // the system program refuses to create an account that exists with 0x0.
            match program_error(line) {
                Some("0x1770") => bet_failed(json, "locked", "This round just locked"),
                Some("0x1") | Some("0x4") => match why_not(&play_account(&r, &s, &owner), ticket) {
                    Some((code, msg)) => bet_failed(json, code, msg),
                    None => bet_failed(json, "failed", "The bet did not go through. Try again."),
                },
                Some("0x0") if r.client.get_account(&mk::ticket_address(market, &c)).is_ok() => {
                    progress(json, "failed", 0, 0);
                    die("a ticket with this commitment already exists")
                }
                _ => bet_failed(json, "failed", "The bet did not go through. Try again."),
            }
        }
    }
}

fn bet_sealed(json: bool, c: &[u8; 32], sig: Signature) {
    if json {
        println!("{}", serde_json::json!({"stage": "done", "landed": 1, "total": 1, "signature": sig.to_string()}));
    }
    println!("ticket {}", hex::encode(c));
}

/// The house key: one FN-DSA-512 pair for every seed, made once and kept in the state.
fn house_key() -> HouseKey {
    with_state(|s| {
        if s.house.is_none() {
            let (sk, vk) = mk::falcon_keygen();
            s.house = Some(HouseKey { key_hash: hex::encode(mk::key_hash(&vk)), sk: hex::encode(sk), vk: hex::encode(vk) });
        }
        s.house.clone().unwrap()
    })
}

/// `n` house tickets on each side of an open market, through the relayer-funded
/// fast path, so a lone bettor always has someone on the other side. The secrets
/// are recorded before anything is sent; a ticket that never lands is ignored later.
fn seed(market: &Pubkey, n: u32) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let operator = key(&s.operator);
    let mint = pkey(&s.mint);
    let m = market_state(&r, market);
    if m.phase != 0 || now() >= m.close_ts {
        die("this market is closed for bets");
    }
    if n == 0 || n > 8 {
        die("--n must be between 1 and 8");
    }
    let house = house_key();
    let kh = h32(&house.key_hash, "house key hash");
    let made: Vec<(u8, [u8; 32], [u8; 32])> = [1u8, 0]
        .into_iter()
        .flat_map(|side| std::iter::repeat_n(side, n as usize))
        .map(|side| {
            let salt = rand_bytes();
            (side, salt, mk::commitment(market, side, &salt, &kh))
        })
        .collect();
    with_state(|s| {
        for (side, salt, c) in &made {
            s.tickets.push(TicketSecret {
                market: market.to_string(),
                commitment: hex::encode(c),
                side: *side,
                salt: *salt,
                sk: None,
                vk: None,
                key_hash: Some(house.key_hash.clone()),
                destination: None,
                payout: None,
                payout_keypair: None,
                claim_sig: None,
            })
        }
    });
    let funding = destination(&r, &s, &relayer.pubkey());
    let mut last = None;
    // Four bets fit one transaction with room to spare (each adds its ticket account).
    for chunk in made.chunks(4) {
        let mut ixs = vec![spl_token::instruction::mint_to(&spl_token::id(), &mint, &funding, &operator.pubkey(), &[], m.ticket_amount * chunk.len() as u64).unwrap()];
        ixs.extend(chunk.iter().map(|(_, _, c)| mk::bet_direct_ix(&relayer.pubkey(), market, &mint, c, &funding, &relayer.pubkey())));
        last = Some(land(&r, &format!("house seeds ({} tickets)", chunk.len()), &ixs, &relayer, &[&operator]));
    }
    with_state(|s| {
        if let Some(e) = s.markets.iter_mut().find(|e| e.market == market.to_string()) {
            e.seeds = Some(e.seeds.unwrap_or(0) + n);
        }
    });
    println!("{}", serde_json::json!({"market": market.to_string(), "seed_per_side": n, "tickets": made.len(), "signature": last.map(|s| s.to_string())}));
}

/// One sealed bet: open the ticket, prove on this machine (bound to the
/// ticket's escrow), verify on Solana, withdraw + seal in one transaction.
fn bet(market: &Pubkey, how: Bet, json: bool) {
    // One bet at a time per machine: one note each, and one verifier buffer of relayer rent.
    let _bet = file_lock("bet.lock");
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let pool = pkey(&s.pool);
    let mint = pkey(&s.mint);
    let treasury = pkey(&s.treasury);
    let m = market_state(&r, market);
    if m.phase != 0 || now() >= m.close_ts {
        progress(json, "failed", 0, 0);
        die("this market is closed for bets");
    }
    // A verifier buffer holds ~1.3655 SOL of rent until it is closed (measured
    // on devnet, 07/12). Refuse before opening a ticket or spending a note.
    const BUFFER_LAMPORTS: u64 = 1_400_000_000;
    if r.client.get_balance(&relayer.pubkey()).unwrap_or(0) < BUFFER_LAMPORTS {
        progress(json, "failed", 0, 0);
        die("untraceable bets are paused right now (the relay is low on SOL); place a Sealed bet instead");
    }
    let Some(mi) = s.members.iter().position(|m| !m.spent) else {
        progress(json, "failed", 0, 0);
        die("no unspent note left: run `vsm add-members`");
    };

    progress(json, "opening", 0, 0);
    let c = new_commitment(&r, market, how, json);
    land(&r, "open ticket (commitment on chain)", &[mk::open_ticket_ix(&relayer.pubkey(), market, &mint, &c)], &relayer, &[]);

    progress(json, "proving", 0, 0);
    let escrow = mk::escrow_address(market, &c);
    // Prove against the root the program already folded, not every deposit record.
    let deposits = r.deposits(&pool).expect("deposit records");
    let (_, covered) = r.tree_state(&pool).expect("tree account").latest().expect("no root folded yet");
    let tree = tree_from_deposits(&deposits, covered).expect("canonical leaves");
    let note = s.members[mi].note.clone();
    let index = deposits.iter().find(|d| d.commitment == note.commitment()).expect("note not deposited").index;
    assert!(index < covered, "note {index} is not folded into the tree yet (covered {covered})");
    let bundle = prove_withdraw_bound(&note, &tree, index, &escrow);
    let nullifier = bundle.nullifier_bytes();
    // A bet killed after its withdraw leaves the note spent on chain but not in
    // state.json; catch it here, before 200+ verification transactions.
    if r.client.get_account(&v2::nullifier_address(&pool, &nullifier)).is_ok() {
        with_state(|s| s.members[mi].spent = true);
        progress(json, "failed", 0, 0);
        die("this note was already spent on chain (marked now); retry the bet");
    }

    let buffer = Keypair::new();
    // Printed first so an interrupted bet can be cleaned up with `vsm close-buffer`.
    eprintln!("  verifier buffer {}", buffer.pubkey());
    let plan = staged_withdraw_txs(&VERIFIER_ID, &relayer.pubkey(), &buffer.pubkey(), &bundle);
    let total = plan.len();
    progress(json, "verifying", 0, total);
    for (k, step) in plan.iter().enumerate() {
        let extra: Vec<&Keypair> = if step.buffer_signs { vec![&buffer] } else { vec![] };
        if let Err(e) = r.land(&step.instructions, &relayer, &extra) {
            eprintln!("  {} FAIL {}", step.label, e.lines().next().unwrap_or(""));
            progress(json, "failed", k, total);
            std::process::exit(1);
        }
        progress(json, "verifying", k + 1, total);
        if !json && (k % 25 == 0 || k + 1 == total) {
            eprintln!("  verifier {:>3}/{total} {}", k + 1, step.label);
        }
    }

    progress(json, "sealing", total, total);
    let w = withdraw_ix(&pool, &mint, &treasury, &buffer.pubkey(), &escrow, &relayer.pubkey(), nullifier);
    let seal = mk::seal_ticket_ix(&relayer.pubkey(), market, &pool, &mint, &treasury, &c, &buffer.pubkey(), nullifier);
    // One transaction when it fits; otherwise the withdraw lands first and the
    // seal follows (seal_ticket only needs the nullifier record to exist).
    if let Err(e) = r.land(&[w.clone(), seal.clone()], &relayer, &[]) {
        eprintln!("  withdraw + seal in one tx failed ({}), sending separately", e.lines().next().unwrap_or(""));
        land(&r, "withdraw into escrow", &[w], &relayer, &[]);
        with_state(|s| s.members[mi].spent = true);
        land(&r, "seal ticket", &[seal], &relayer, &[]);
    } else {
        eprintln!("  withdraw into escrow + seal ticket (one tx)");
    }
    with_state(|s| s.members[mi].spent = true);
    land(&r, "close verifier buffer (rent back)", &[staged_client::close(&VERIFIER_ID, &buffer.pubkey(), &relayer.pubkey(), &relayer.pubkey())], &relayer, &[]);
    progress(json, "done", total, total);
    if !json {
        println!("sealed ticket {}", hex::encode(c));
    }
}

/// A bet killed mid-verification leaves its buffer behind, and the buffer's own
/// key died with the process. Closing needs only the relayer (the authority).
fn close_buffer(buffer: &Pubkey) {
    let r = rpc();
    let relayer = key(&load().relayer);
    let ix = staged_client::close(&VERIFIER_ID, buffer, &relayer.pubkey(), &relayer.pubkey());
    land(&r, "close verifier buffer (rent back)", &[ix], &relayer, &[]);
}

fn rand_bytes() -> [u8; 32] {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("os randomness");
    b
}

fn resolve(market: &Pubkey, outcome: u8, price_close: Option<f64>, close_obs_ts: Option<i64>) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let oracle = key(s.oracle.as_ref().unwrap_or_else(|| die("no oracle")));
    let sk = std::fs::read(dir().join("resolver-fndsa512.key")).expect("resolver signing key");
    let sig = mk::falcon_sign_resolution(&sk, market, outcome).expect("sign");
    let resolver = mk::resolver_address(&oracle.pubkey());
    let tx = land(&r, &format!("resolve {} (FN-DSA-512 verified on chain)", mk::side_name(outcome)), &mk::resolve_ixs(market, &resolver, outcome, &sig), &relayer, &[]);
    with_state(|s| {
        if let Some(e) = s.markets.iter_mut().find(|e| e.market == market.to_string()) {
            e.resolve_sig = Some(tx.to_string());
            e.price_close = price_close.or(e.price_close);
            e.close_obs_ts = close_obs_ts.or(e.close_obs_ts);
        }
    });
    println!("{tx}");
}

/// A ticket this machine can sign for: with its own FN-DSA-512 key, or a house
/// seed (recorded with the house key's hash and no key of its own).
fn is_mine(s: &State, t: &TicketSecret) -> bool {
    t.is_v2() || s.house.as_ref().is_some_and(|h| t.sk.is_none() && t.key_hash.as_deref() == Some(h.key_hash.as_str()))
}
/// The (signing, verifying) key behind such a ticket.
fn ticket_keys(s: &State, t: &TicketSecret) -> (Vec<u8>, Vec<u8>) {
    let (sk, vk) = match (&t.sk, &t.vk, &s.house) {
        (Some(sk), Some(vk), _) => (sk, vk),
        (_, _, Some(h)) => (&h.sk, &h.vk),
        _ => die("no key for this ticket on this machine"),
    };
    (hex::decode(sk).expect("signing key hex"), hex::decode(vk).expect("verifying key hex"))
}
fn my_tickets<'a>(s: &'a State, market: &Pubkey) -> Vec<(usize, &'a TicketSecret)> {
    let market = market.to_string();
    s.tickets.iter().enumerate().filter(|(_, t)| t.market == market && is_mine(s, t)).collect()
}
/// `--ticket <C hex prefix>` narrows reveal/claim to one ticket.
fn picked<'a>(s: &'a State, market: &Pubkey, only: &Option<String>) -> Vec<(usize, &'a TicketSecret)> {
    my_tickets(s, market).into_iter().filter(|(_, t)| only.as_ref().is_none_or(|p| t.commitment.starts_with(p.as_str()))).collect()
}
fn c_of(t: &TicketSecret) -> [u8; 32] {
    hex::decode(&t.commitment).unwrap().try_into().unwrap()
}
fn kh_of(t: &TicketSecret) -> [u8; 32] {
    hex::decode(t.key_hash.as_ref().unwrap()).unwrap().try_into().unwrap()
}
fn ticket_state(r: &Rpc, market: &Pubkey, c: &[u8; 32]) -> Option<TicketState> {
    r.client.get_account_data(&mk::ticket_address(market, c)).ok().and_then(|d| TicketState::parse(&d))
}

fn reveal(market: &Pubkey, only: Option<String>) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let m = market_state(&r, market);
    if m.phase == 0 || now() >= m.reveal_end_ts() {
        return;
    }
    for (_, t) in picked(&s, market, &only) {
        let c = c_of(t);
        match ticket_state(&r, market, &c) {
            Some(ts) if ts.state == 1 && t.side == m.outcome => {
                land(&r, &format!("reveal winning ticket {}", &t.commitment[..12]), &[mk::reveal_ix(market, &c, t.side, &t.salt, &kh_of(t))], &relayer, &[]);
            }
            Some(ts) if ts.state == 1 => eprintln!("  ticket {} lost: stays sealed forever", &t.commitment[..12]),
            _ => {}
        }
    }
}

/// A browser's reveal, relayed. Everything the program would refuse is refused
/// here first, so nobody can spend the relayer's fees on a doomed transaction.
fn reveal_relay(market: &Pubkey, c: &[u8; 32], side: u8, salt: &[u8; 32], kh: &[u8; 32]) {
    let r = rpc();
    let relayer = key(&load().relayer);
    let m = market_state(&r, market);
    if mk::commitment(market, side, salt, kh) != *c {
        die("side, salt and key hash do not open this ticket");
    }
    if m.phase == 0 {
        die("the market is not resolved yet");
    }
    if now() >= m.reveal_end_ts() {
        die("the reveal window has closed");
    }
    if side != m.outcome {
        die("this ticket is on the losing side");
    }
    match ticket_state(&r, market, c).map(|t| t.state) {
        Some(1) => {}
        Some(2) => die("already revealed"),
        Some(_) => die("this ticket is not sealed"),
        None => die("no such ticket"),
    }
    println!("{}", land(&r, &format!("reveal ticket {}", &hex::encode(c)[..12]), &[mk::reveal_ix(market, c, side, salt, kh)], &relayer, &[]));
}

/// `owner`'s associated token account of the pool mint, created (relayer pays) if missing.
fn destination(r: &Rpc, s: &State, owner: &Pubkey) -> Pubkey {
    let mint = pkey(&s.mint);
    let ata = v2::ata(owner, &mint);
    if r.client.get_account(&ata).is_err() {
        let relayer = key(&s.relayer);
        land(r, "open destination token account", &[v2::create_ata_ix(&relayer.pubkey(), owner, &mint)], &relayer, &[]);
    }
    ata
}

/// The bettor's FN-DSA-512 key goes on chain (one transaction) the first time it is paid,
/// and never again: a device, or the house, reuses one key across bets. A failed read is
/// retried, not taken for "missing": registering a key that exists would fail the payout.
fn ensure_bettor_key(r: &Rpc, relayer: &Keypair, vk: &[u8]) {
    let addr = mk::bettor_key_address(&mk::key_hash(vk));
    let mut read = r.exists(&addr);
    for _ in 0..3 {
        if read.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(700));
        read = r.exists(&addr);
    }
    match read {
        Ok(true) => {}
        Ok(false) => {
            land(r, "register bettor FN-DSA-512 key", &[mk::register_bettor_key_ix(&relayer.pubkey(), vk)], relayer, &[]);
        }
        Err(e) => die(&format!("cannot read the bettor key account: {e}")),
    }
}

/// What the program pays a ticket in its current state, or why it would refuse.
enum Pay {
    Claim,
    Refund,
    RefundUnsealed,
}
fn payable(m: &MarketState, ticket: Option<u8>) -> Result<Pay, &'static str> {
    let t = now();
    match ticket {
        None => Err("no such ticket"),
        Some(2) if m.phase == 1 && t >= m.reveal_end_ts() => Ok(Pay::Claim),
        Some(2) if m.phase == 1 => Err("the reveal window is still open; claims start when it ends"),
        Some(1) if m.phase == 0 && t > m.resolve_deadline_ts => Ok(Pay::Refund),
        Some(0) if m.phase != 0 || t > m.resolve_deadline_ts => Ok(Pay::RefundUnsealed),
        Some(3) => Err("already claimed"),
        Some(4) => Err("already refunded"),
        Some(_) => Err("nothing to pay for this ticket now"),
    }
}

fn pay_ixs(relayer: &Pubkey, market: &Pubkey, m: &MarketState, how: &Pay, c: &[u8; 32], open: (u8, [u8; 32], [u8; 32]), dest: &Pubkey, sig: &[u8]) -> Vec<Instruction> {
    let (side, salt, kh) = open;
    match how {
        Pay::Claim => mk::claim_ixs(market, &m.mint, c, &kh, dest, sig),
        Pay::Refund => mk::refund_ixs(market, &m.mint, c, side, &salt, &kh, dest, sig),
        Pay::RefundUnsealed => mk::refund_unsealed_ixs(relayer, market, &m.mint, c, side, &salt, &kh, dest, sig),
    }
}

/// Claim (or refund) this machine's tickets, signed with their own Falcon keys,
/// to `--to`'s token account, or to a fresh wallet per ticket.
fn pay_local(market: &Pubkey, refund: bool, only: Option<String>, to: Option<Pubkey>) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let m = market_state(&r, market);
    for (i, t) in picked(&s, market, &only).into_iter().map(|(i, t)| (i, t.clone())).collect::<Vec<_>>() {
        let c = c_of(&t);
        let how = match payable(&m, ticket_state(&r, market, &c).map(|ts| ts.state)) {
            Ok(Pay::Claim) if !refund => Pay::Claim,
            Ok(p @ (Pay::Refund | Pay::RefundUnsealed)) if refund => p,
            _ => continue,
        };
        let owner = to.unwrap_or_else(|| new_key(&format!("payout-{}", &t.commitment[..12])).0.pubkey());
        let dest = destination(&r, &s, &owner);
        let (sk, vk) = ticket_keys(&s, &t);
        let sig = mk::falcon_sign_payout(&sk, market, &c, &dest).expect("sign payout");
        ensure_bettor_key(&r, &relayer, &vk);
        let label = format!("{} ticket {} (FN-DSA-512 verified on chain)", if refund { "refund" } else { "claim" }, &t.commitment[..12]);
        let tx = land(&r, &label, &pay_ixs(&relayer.pubkey(), market, &m, &how, &c, (t.side, t.salt, kh_of(&t)), &dest, &sig), &relayer, &[]);
        with_state(|s| {
            s.tickets[i].claim_sig = Some(tx.to_string());
            s.tickets[i].destination = Some(dest.to_string());
        });
        println!("{tx}");
    }
}

/// A browser's claim or refund, relayed. The signature is checked here exactly
/// as the program checks it, so a bad one costs the relayer nothing.
fn pay_relay(market: &Pubkey, c: &[u8; 32], open: Option<(u8, [u8; 32], [u8; 32])>, dest: &Pubkey, vk: &[u8], sig: &[u8]) {
    let r = rpc();
    let relayer = key(&load().relayer);
    let m = market_state(&r, market);
    let ts = ticket_state(&r, market, c);
    let how = payable(&m, ts.as_ref().map(|t| t.state)).unwrap_or_else(|e| die(e));
    let kh = mk::key_hash(vk);
    let open = match (&how, open) {
        (Pay::Claim, _) => {
            if ts.unwrap().key_hash != kh {
                die("this key is not the one the ticket was revealed with");
            }
            (0, [0; 32], kh)
        }
        (_, Some((side, salt, okh))) => {
            if okh != kh || mk::commitment(market, side, &salt, &kh) != *c {
                die("side, salt and key do not open this ticket");
            }
            (side, salt, kh)
        }
        (_, None) => die("this ticket is refundable, not claimable: use refund"),
    };
    match r.client.get_account(dest) {
        Ok(a) if a.owner == spl_token::id() && spl_token::state::Account::unpack(&a.data).is_ok_and(|ta| ta.mint == m.mint) => {}
        _ => die("the destination is not a token account of the market's mint (use /api/destination)"),
    }
    if !mk::falcon_verify_payout(vk, market, c, dest, sig) {
        die("the FN-DSA-512 signature does not cover this ticket and destination");
    }
    ensure_bettor_key(&r, &relayer, vk);
    let tx = land(&r, &format!("pay ticket {} (FN-DSA-512 verified on chain)", &hex::encode(c)[..12]), &pay_ixs(&relayer.pubkey(), market, &m, &how, c, open, dest, sig), &relayer, &[]);
    println!("{tx}");
}

fn sweep(market: &Pubkey) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let m = market_state(&r, market);
    land(&r, "sweep (dust / unclaimed pot to treasury)", &[mk::sweep_ix(market, &m.mint, &m.treasury)], &relayer, &[]);
}

fn status(market: &Pubkey, json: bool, public: bool) {
    let r = rpc();
    let s = load();
    let m = market_state(&r, market);
    let e = entry(&s, market);
    let mine = (!public).then(|| {
        my_tickets(&s, market)
            .into_iter()
            .map(|(_, t)| {
                let st = ticket_state(&r, market, &c_of(t)).map(|ts| ts.state).unwrap_or(0);
                MyTicket {
                    commitment: t.commitment.clone(),
                    side: mk::side_name(t.side).into(),
                    state: mk::TICKET_STATES[st as usize].into(),
                    destination: t.destination.clone(),
                    claim_sig: t.claim_sig.clone(),
                }
            })
            .collect()
    });
    let t = now();
    let st = mk::status(market, &m, &e.question, e.resolve_sig.clone(), (e.price_open, e.price_close), t, mine);
    if json {
        println!("{}", serde_json::to_string_pretty(&public_view(&st, e, t)).unwrap());
    } else {
        let mut view: BTreeMap<&str, String> = BTreeMap::new();
        view.insert("phase", st.phase.clone());
        view.insert("pot", st.pot.to_string());
        view.insert("sealed tickets", st.sealed_count.to_string());
        view.insert("outcome", st.outcome.clone().unwrap_or_else(|| "sealed".into()));
        view.insert("winners revealed", st.winners.to_string());
        println!("{}\n{}", st.question, view.iter().map(|(k, v)| format!("  {k:<18} {v}")).collect::<Vec<_>>().join("\n"));
    }
}

/// Where a market is in its life, for the app. `phase` is the chain's: 0 open, 1 resolved, 2 swept.
/// "open": bets land. "live": locked, the outcome not signed yet. "opening": resolved, winners
/// reveal. "settled": claims are paying or paid. "void": never resolved, tickets refund.
fn stage(phase: u8, now: i64, lock_ts: i64, resolve_deadline_ts: i64, reveal_end_ts: i64) -> &'static str {
    match phase {
        0 if now < lock_ts => "open",
        0 if now > resolve_deadline_ts => "void",
        0 => "live",
        1 if now < reveal_end_ts => "opening",
        _ => "settled",
    }
}

/// The chain's view plus what only this machine knows: the asset, the round's
/// times, when each price was observed, the house seeds, and the stage at `t`.
fn public_view(st: &mk::Status, e: &MarketEntry, t: i64) -> serde_json::Value {
    let phase = match st.phase.as_str() {
        "resolved" => 1,
        "swept" => 2,
        _ => 0,
    };
    let mut v = serde_json::to_value(st).unwrap();
    v["asset"] = e.asset().into();
    v["round_secs"] = e.round_secs.into();
    v["lock_ts"] = st.close_ts.into();
    v["end_ts"] = (st.close_ts + e.round_secs.unwrap_or(0)).into();
    v["stage"] = stage(phase, t, st.close_ts, st.resolve_deadline_ts, st.reveal_end_ts.unwrap_or(i64::MAX)).into();
    v["seed_per_side"] = e.seeds.unwrap_or(0).into();
    v["open_obs_ts"] = e.open_obs_ts.into();
    v["close_obs_ts"] = e.close_obs_ts.into();
    v["source"] = e.source.clone().into();
    v
}

/// A swept market from the numbers kept when the oracle saw it swept.
fn final_status(e: &MarketEntry, f: &Final) -> mk::Status {
    mk::Status {
        market: e.market.clone(),
        question: e.question.clone(),
        phase: "swept".into(),
        close_ts: f.close_ts,
        resolve_deadline_ts: f.resolve_deadline_ts,
        reveal_end_ts: Some(f.reveal_end_ts),
        ticket_amount: f.ticket_amount,
        pot: f.pot,
        sealed_count: f.sealed_count,
        outcome: Some(mk::side_name(f.outcome).into()),
        resolve_sig: e.resolve_sig.clone(),
        winners: f.winners,
        share: f.share,
        price_open: e.price_open,
        price_close: e.price_close,
        my_tickets: None,
    }
}

/// Going by its own clock, could this market still change on chain at `t`? A market
/// the oracle saw swept carries `fin` and never changes again.
fn may_be_unfinished(e: &MarketEntry, t: i64) -> bool {
    let Some(end) = e.end() else { return false };
    let deadline = if e.round_secs.is_some() { ROUND_DEADLINE_SECS } else { ORACLE_DEADLINE_MIN * 60 };
    e.fin.is_none() && t <= end + deadline + e.reveal_secs.unwrap_or(ORACLE_WINDOW_MIN * 60)
}

/// The accounts of `keys` as markets of this program version, in order (one RPC per 100).
fn market_states(r: &Rpc, keys: &[Pubkey]) -> Result<Vec<Option<MarketState>>, String> {
    let mut out = Vec::with_capacity(keys.len());
    for chunk in keys.chunks(100) {
        let accts = r.client.get_multiple_accounts(chunk).map_err(|e| e.to_string())?;
        out.extend(accts.into_iter().map(|a| a.filter(|a| a.owner == mk::MARKET_ID).and_then(|a| MarketState::parse(&a.data))));
    }
    Ok(out)
}

/// What the list keeps N finished markets of: an asset at one round length.
fn pair_key(asset: &str, round_secs: Option<i64>) -> String {
    format!("{asset}:{}", round_secs.unwrap_or(0))
}

/// The `n` first of each key among entries already sorted newest first.
fn first_per_key<T>(items: Vec<T>, n: usize, asset: impl Fn(&T) -> String, counts: impl Fn(&T) -> bool) -> Vec<T> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    items
        .into_iter()
        .filter(|x| {
            if !counts(x) {
                return true;
            }
            let k = seen.entry(asset(x)).or_default();
            *k += 1;
            *k <= n
        })
        .collect()
}

/// Every market made here that belongs to this program version, newest close
/// first, in the public view (no side of any ticket). One RPC round trip per 100
/// markets not yet swept. `--recent N` keeps the list (and the read) short: the
/// markets still running, and the N last finished (settled or void) of each (asset,
/// round length) pair.
fn markets(recent: Option<usize>) {
    let r = rpc();
    let s = load();
    let t = now();
    let mut wanted: Vec<&MarketEntry> = s.markets.iter().collect();
    wanted.sort_by_key(|e| std::cmp::Reverse(e.close_ts.unwrap_or(0)));
    if let Some(n) = recent {
        wanted = first_per_key(wanted, n, |e| pair_key(e.asset(), e.round_secs), |e| !may_be_unfinished(e, t));
    }
    let to_read: Vec<&MarketEntry> = wanted.iter().copied().filter(|e| e.fin.is_none()).collect();
    let keys: Vec<Pubkey> = to_read.iter().map(|e| pkey(&e.market)).collect();
    let read = market_states(&r, &keys).unwrap_or_else(|e| die(&format!("rpc: {e}")));
    let chain: HashMap<&str, MarketState> = to_read.iter().zip(read).filter_map(|(e, m)| Some((e.market.as_str(), m?))).collect();
    let mut out: Vec<serde_json::Value> = wanted
        .iter()
        .filter_map(|e| {
            let st = match (&e.fin, chain.get(e.market.as_str())) {
                (Some(f), _) => final_status(e, f),
                (None, Some(m)) => mk::status(&pkey(&e.market), m, &e.question, e.resolve_sig.clone(), (e.price_open, e.price_close), t, None),
                (None, None) => return None,
            };
            Some(public_view(&st, e, t))
        })
        .collect();
    out.sort_by_key(|v| std::cmp::Reverse(v["close_ts"].as_i64().unwrap_or(0)));
    if let Some(n) = recent {
        out = first_per_key(out, n, |v| pair_key(v["asset"].as_str().unwrap_or(""), v["round_secs"].as_i64()), |v| matches!(v["stage"].as_str(), Some("settled" | "void")));
    }
    println!("{}", serde_json::to_string(&out).unwrap());
}

/// A ticket as the chain sees it. `key_hash` is null until a reveal or refund opens it.
fn ticket(market: &Pubkey, c: &[u8; 32]) {
    let r = rpc();
    let v = match ticket_state(&r, market, c) {
        Some(t) => serde_json::json!({
            "state": mk::TICKET_STATES.get(t.state as usize).copied().unwrap_or("unknown"),
            "key_hash": (t.key_hash != [0; 32]).then(|| hex::encode(t.key_hash)),
        }),
        None => serde_json::json!({"state": "none", "key_hash": null}),
    };
    println!("{v}");
}

/// Every ticket of `market` (one getProgramAccounts, memcmp on the market at
/// offset 8), with the transaction that created it. Creation times are cached
/// for good in ticket-times.json, so each ticket costs one signature lookup ever.
/// The side is never on chain: the program checks a reveal against the
/// commitment and keeps only the state, so `side` is always null.
fn tickets(market: &Pubkey) {
    use solana_client::rpc_client::GetConfirmedSignaturesForAddress2Config;
    use solana_client::rpc_config::{RpcAccountInfoConfig, RpcProgramAccountsConfig};
    use solana_client::rpc_filter::{Memcmp, RpcFilterType};
    use solana_sdk::commitment_config::CommitmentConfig;
    let r = rpc();
    let cfg = RpcProgramAccountsConfig {
        filters: Some(vec![
            RpcFilterType::Memcmp(Memcmp::new_base58_encoded(0, &mk::account_disc("Ticket"))),
            RpcFilterType::Memcmp(Memcmp::new_base58_encoded(8, market.as_ref())),
        ]),
        account_config: RpcAccountInfoConfig { commitment: Some(CommitmentConfig::confirmed()), ..Default::default() },
        ..Default::default()
    };
    let accounts = r.client.get_program_accounts_with_config(&mk::MARKET_ID, cfg).unwrap_or_else(|e| die(&format!("ticket accounts: {e}")));
    // The house says which tickets are its seeds; their sides stay sealed like any other.
    let s = load();
    let market_str = market.to_string();
    let seeds: HashSet<&str> = s.tickets.iter().filter(|t| t.market == market_str && !t.is_v2() && is_mine(&s, t)).map(|t| t.commitment.as_str()).collect();
    let cache_path = dir().join("ticket-times.json");
    let mut cache: BTreeMap<String, serde_json::Value> =
        std::fs::read_to_string(&cache_path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut dirty = false;
    let mut out: Vec<serde_json::Value> = Vec::new();
    for (addr, acct) in accounts {
        let Some(t) = TicketState::parse(&acct.data) else { continue };
        if t.market != *market {
            continue;
        }
        let k = addr.to_string();
        if !cache.contains_key(&k) {
            let cfg = GetConfirmedSignaturesForAddress2Config { limit: Some(1000), commitment: Some(CommitmentConfig::confirmed()), ..Default::default() };
            if let Some(first) = r.client.get_signatures_for_address_with_config(&addr, cfg).ok().and_then(|v| v.into_iter().last()) {
                cache.insert(k.clone(), serde_json::json!({"signature": first.signature, "slot": first.slot, "ts": first.block_time}));
                dirty = true;
            }
        }
        let c = cache.get(&k);
        let commitment = hex::encode(t.commitment);
        out.push(serde_json::json!({
            "house": seeds.contains(commitment.as_str()),
            "commitment": commitment,
            "state": mk::TICKET_STATES.get(t.state as usize).copied().unwrap_or("unknown"),
            "side": null,
            "slot": c.map(|c| c["slot"].clone()),
            "signature": c.map(|c| c["signature"].clone()),
            "ts": c.map(|c| c["ts"].clone()),
        }));
    }
    if dirty {
        let _ = std::fs::write(&cache_path, serde_json::to_string(&cache).unwrap());
    }
    out.sort_by_key(|v| std::cmp::Reverse(v["slot"].as_u64().unwrap_or(0)));
    out.truncate(200);
    println!("{}", serde_json::Value::Array(out));
}

// ---- playing from a wallet ------------------------------------------------------

/// A wallet's token account of the pool mint as the game sees it.
struct PlayAccount {
    token_account: Pubkey,
    exists: bool,
    balance: u64,
    /// How much of the balance the relayer may still move: the wallet's approval.
    allowance: u64,
}

fn play_account(r: &Rpc, s: &State, owner: &Pubkey) -> PlayAccount {
    let token_account = v2::ata(owner, &pkey(&s.mint));
    let relayer = key(&s.relayer).pubkey();
    match r.account(&token_account).unwrap_or_else(|e| die(&format!("rpc: {e}"))) {
        Some(a) if a.owner == spl_token::id() => {
            let ta = spl_token::state::Account::unpack(&a.data).unwrap_or_else(|_| die("the wallet's play account is not a token account"));
            let allowance = if ta.delegate == COption::Some(relayer) { ta.delegated_amount } else { 0 };
            PlayAccount { token_account, exists: true, balance: ta.amount, allowance }
        }
        Some(_) => die("the wallet's play account is not a token account"),
        None => PlayAccount { token_account, exists: false, balance: 0, allowance: 0 },
    }
}

/// What one ticket costs: the pool's note less its fee (the program's `read_pool`).
fn ticket_amount(r: &Rpc, s: &State) -> u64 {
    let p = r.pool(&pkey(&s.pool)).unwrap_or_else(|e| die(&format!("pool: {e}")));
    p.note_amount - p.fee()
}

/// Nothing left to set up: the account exists, holds two tickets or more, and the
/// relayer's allowance is not running out.
fn play_ready(a: &PlayAccount, ticket: u64) -> bool {
    a.exists && a.balance >= 2 * ticket && a.allowance >= play_min_allowance(ticket)
}

fn play_json(a: &PlayAccount, ticket: u64) -> serde_json::Value {
    serde_json::json!({
        "token_account": a.token_account.to_string(), "exists": a.exists, "balance": a.balance,
        "allowance": a.allowance, "ready": play_ready(a, ticket),
    })
}

fn play_balance(owner: &Pubkey) {
    let r = rpc();
    let s = load();
    println!("{}", play_json(&play_account(&r, &s, owner), ticket_amount(&r, &s)));
}

fn tx_from_b64(b64: &str) -> Transaction {
    use base64::Engine;
    let wire = base64::engine::general_purpose::STANDARD.decode(b64.trim()).unwrap_or_else(|_| die("tx must be base64"));
    let tx: Transaction = bincode::deserialize(&wire).unwrap_or_else(|_| die("tx is not a transaction"));
    let n = tx.message.header.num_required_signatures as usize;
    if n == 0 || tx.signatures.len() != n || tx.message.account_keys.len() < n {
        die("tx is not a transaction");
    }
    tx
}
fn tx_to_b64(tx: &Transaction) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bincode::serialize(tx).expect("serialize transaction"))
}
/// Puts `k`'s signature in its slot, if it is one of the transaction's signers.
fn sign_slot(tx: &mut Transaction, k: &Keypair) -> bool {
    let n = tx.message.header.num_required_signatures as usize;
    let Some(i) = tx.message.account_keys[..n].iter().position(|a| *a == k.pubkey()) else { return false };
    tx.signatures[i] = k.sign_message(&tx.message.serialize());
    true
}

/// Everything a wallet needs to bet from its own token account, in one legacy
/// transaction the relayer pays for:
/// - its token account of the pool mint, if it has none;
/// - play dollars up to PLAY_GRANT_TO when it holds under two tickets (the operator mints);
/// - its approval of the relayer for PLAY_APPROVE, when the allowance is under
///   PLAY_MIN_ALLOWANCE. Only this needs the wallet's signature.
/// With no approval to give, the rest is landed here and the wallet signs nothing.
/// Otherwise the transaction comes back signed by the relayer (and the operator)
/// for the wallet to sign and return through `play-submit`.
/// `grant` says what the transaction does: {mint, approve}, in base units.
fn play_start(owner: &Pubkey) {
    let r = rpc();
    let s = load();
    let (relayer, operator) = (key(&s.relayer), key(&s.operator));
    let mint = pkey(&s.mint);
    let ticket = ticket_amount(&r, &s);
    let a = play_account(&r, &s, owner);
    let to_mint = if a.balance < 2 * ticket { play_grant_to(ticket).saturating_sub(a.balance) } else { 0 };
    let to_approve = if a.allowance < play_min_allowance(ticket) { play_approve(ticket) } else { 0 };
    let mut ixs = vec![];
    if !a.exists {
        ixs.push(v2::create_ata_ix(&relayer.pubkey(), owner, &mint));
    }
    if to_mint > 0 {
        ixs.push(spl_token::instruction::mint_to(&spl_token::id(), &mint, &a.token_account, &operator.pubkey(), &[], to_mint).unwrap());
    }
    if to_approve > 0 {
        ixs.push(spl_token::instruction::approve(&spl_token::id(), &a.token_account, &relayer.pubkey(), owner, &[], to_approve).unwrap());
    }
    let grant = serde_json::json!({"mint": to_mint, "approve": to_approve});
    let mut out = play_json(&a, ticket);
    out["grant"] = grant;
    if to_approve == 0 {
        if !ixs.is_empty() {
            let extra: Vec<&Keypair> = if to_mint > 0 { vec![&operator] } else { vec![] };
            land(&r, "play dollars for the wallet", &ixs, &relayer, &extra);
            let after = play_account(&r, &s, owner);
            let grant = out["grant"].take();
            out = play_json(&after, ticket);
            out["grant"] = grant;
        }
        out["ready"] = true.into();
        println!("{out}");
        return;
    }
    let bh = r.client.get_latest_blockhash().unwrap_or_else(|e| die(&format!("rpc: {e}")));
    let mut tx = Transaction::new_with_payer(&ixs, Some(&relayer.pubkey()));
    tx.message.recent_blockhash = bh;
    sign_slot(&mut tx, &relayer);
    if to_mint > 0 {
        sign_slot(&mut tx, &operator);
    }
    out["ready"] = false.into();
    out["tx"] = tx_to_b64(&tx).into();
    println!("{out}");
}

/// A transfer of the owner's play dollars to `to`'s token account, as one legacy
/// transaction for the wallet to sign: the relayer pays the fee and, if `to` has no
/// token account of the pool mint yet, for making it. The authority of the transfer
/// is the owner, never the relayer's allowance: without the wallet's signature this
/// moves nothing. It goes out through `play-submit`, like `play-start`'s.
fn play_transfer(owner: &Pubkey, to: &Pubkey, amount: u64) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let mint = pkey(&s.mint);
    if amount == 0 {
        die("the amount must be more than zero");
    }
    if to == owner {
        die("that wallet already holds these play dollars");
    }
    let rpc_err = |e: String| -> ! { die(&format!("rpc: {e}")) };
    // A token account given as the wallet would get an account of its own that nobody can spend from.
    if r.account(to).unwrap_or_else(|e| rpc_err(e)).is_some_and(|a| a.owner == spl_token::id()) {
        die("the destination must be a wallet address, not a token account");
    }
    let from = play_account(&r, &s, owner);
    if from.balance < amount {
        die("You do not have that many play dollars");
    }
    let decimals = match r.account(&mint).unwrap_or_else(|e| rpc_err(e)).map(|a| spl_token::state::Mint::unpack(&a.data)) {
        Some(Ok(m)) => m.decimals,
        _ => die("the pool mint is not a token mint"),
    };
    let to_account = v2::ata(to, &mint);
    let creates_account = !r.exists(&to_account).unwrap_or_else(|e| rpc_err(e));
    let mut ixs = vec![];
    if creates_account {
        ixs.push(v2::create_ata_ix(&relayer.pubkey(), to, &mint));
    }
    ixs.push(spl_token::instruction::transfer_checked(&spl_token::id(), &from.token_account, &mint, &to_account, owner, &[], amount, decimals).unwrap());
    let bh = r.client.get_latest_blockhash().unwrap_or_else(|e| die(&format!("rpc: {e}")));
    let mut tx = Transaction::new_with_payer(&ixs, Some(&relayer.pubkey()));
    tx.message.recent_blockhash = bh;
    sign_slot(&mut tx, &relayer);
    println!(
        "{}",
        serde_json::json!({
            "tx": tx_to_b64(&tx), "token_account": from.token_account.to_string(), "to_account": to_account.to_string(),
            "amount": amount, "balance": from.balance, "creates_account": creates_account,
        })
    );
}

/// Send an already signed transaction and wait for it. It cannot be signed again
/// with a fresh blockhash, so through a rate limit the same bytes are resent until
/// it lands or the blockhash it carries expires.
fn land_signed(r: &Rpc, tx: &Transaction) -> Result<Signature, String> {
    let sig = tx.signatures[0];
    let mut last = String::from("not sent");
    for attempt in 0..8u64 {
        match r.client.send_and_confirm_transaction(tx) {
            Ok(sig) => return Ok(sig),
            Err(e) => {
                last = e.to_string();
                if let Ok(Some(status)) = r.client.get_signature_status(&sig) {
                    return status.map(|_| sig).map_err(|err| format!("{err}: {last}"));
                }
                if last.contains("Blockhash not found") || last.contains("block height exceeded") {
                    return Err("this transaction expired before it was sent; start again".into());
                }
                let transient = ["429", "Too Many", "timed out", "unable to confirm", "error sending request"].iter().any(|m| last.contains(m));
                if !transient {
                    return Err(last);
                }
                std::thread::sleep(Duration::from_millis(1500 * (attempt + 1)));
            }
        }
    }
    Err(last)
}

/// Sends a `play-start` transaction once the wallet signed it. Every signature must
/// be there and valid. `--cosign` puts the relayer's and the operator's back first,
/// for a wallet that returns only its own: the node passes it only for a message it
/// issued itself, so nothing is signed here that `play-start` did not build.
fn play_submit(tx_b64: &str, owner: Option<Pubkey>, cosign: bool) {
    let mut tx = tx_from_b64(tx_b64);
    let r = rpc();
    let s = load();
    if cosign {
        for k in [key(&s.relayer), key(&s.operator)] {
            sign_slot(&mut tx, &k);
        }
    }
    if tx.signatures.iter().any(|g| *g == Signature::default()) {
        die("the wallet has not signed this transaction");
    }
    if tx.verify().is_err() {
        die("a signature does not match this transaction");
    }
    let sig = land_signed(&r, &tx).unwrap_or_else(|e| die(&format!("play-submit: {}", v2::explain(e.lines().next().unwrap_or("")))));
    let mut out = match owner {
        Some(owner) => play_json(&play_account(&r, &s, &owner), ticket_amount(&r, &s)),
        None => serde_json::json!({}),
    };
    out["signature"] = sig.to_string().into();
    println!("{out}");
}

/// Test helper: what a wallet does to a `play-start` transaction.
fn play_sign(keypair: &str, tx_b64: &str) {
    let mut tx = tx_from_b64(tx_b64);
    if !sign_slot(&mut tx, &key(keypair)) {
        die("this keypair is not a signer of the transaction");
    }
    println!("{}", tx_to_b64(&tx));
}

/// Test helper: what a browser makes for one bet, kept nowhere. A fresh FN-DSA-512
/// key, a salt, the commitment to bet with, and the payout to `owner`'s token
/// account already signed: the auto-collect bundle before it is timelocked.
fn play_ticket(market: &Pubkey, side: u8, owner: &Pubkey, key_file: Option<String>) {
    // `--key`: the device's one key, made on first use and kept in that file (a
    // browser keeps one key for all its bets, as the house does).
    let (sk, vk) = match key_file {
        None => mk::falcon_keygen(),
        Some(f) => match std::fs::read_to_string(&f) {
            Ok(text) => {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| die("--key: not a key file"));
                let part = |k: &str| v[k].as_str().and_then(|h| hex::decode(h).ok()).unwrap_or_else(|| die("--key: not a key file"));
                (part("sk"), part("vk"))
            }
            Err(_) => {
                let (sk, vk) = mk::falcon_keygen();
                let text = serde_json::json!({"sk": hex::encode(&sk), "vk": hex::encode(&vk)}).to_string();
                std::fs::write(&f, text).unwrap_or_else(|e| die(&format!("--key: {e}")));
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600));
                }
                (sk, vk)
            }
        },
    };
    let kh = mk::key_hash(&vk);
    let salt = rand_bytes();
    let c = mk::commitment(market, side, &salt, &kh);
    let destination = v2::ata(owner, &pkey(&load().mint));
    let sig = mk::falcon_sign_payout(&sk, market, &c, &destination).unwrap_or_else(|e| die(&e));
    println!(
        "{}",
        serde_json::json!({
            "v": 1, "commitment": hex::encode(c), "market": market.to_string(), "side": side, "salt": hex::encode(salt),
            "key_hash": hex::encode(kh), "vk": hex::encode(&vk), "destination": destination.to_string(), "sig": hex::encode(&sig),
        })
    );
}

/// A/USD now, from the oracle's own source chain.
fn price(asset: &str) {
    match usd_prices().map(|(px, src)| (px.into_iter().find(|(a, _)| *a == asset), src)) {
        Ok((Some((_, usd)), source)) => println!("{}", serde_json::json!({"asset": asset, "usd": usd, "ts": now(), "source": source})),
        Ok((None, _)) => die(&format!("price: no {asset} price")),
        Err(e) => die(&format!("price: {e}")),
    }
}

fn http_client(secs: u64) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(secs))
        .user_agent("vineland-sealed-oracle")
        .build()
        .unwrap_or_else(|e| die(&e.to_string()))
}

/// The CoinGecko Pro key, read from outside the repo; sent only as a header, never printed.
fn coingecko_key() -> Option<String> {
    std::fs::read_to_string(dir().join("coingecko.key")).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

/// A/USD points between `from` and `to`, CoinGecko Pro when its key is on this
/// machine, the public API otherwise. Under a day back, CoinGecko gives one point
/// every five minutes.
fn history_points(asset: &str, from: i64, to: i64) -> Result<(Vec<(i64, f64)>, &'static str), String> {
    let (_, cg_id, _) = asset_info(asset);
    let http = http_client(15);
    let pro_key = coingecko_key();
    let path = format!("coins/{cg_id}/market_chart/range?vs_currency=usd&from={from}&to={to}");
    let (req, source) = match &pro_key {
        Some(k) => (http.get(format!("https://pro-api.coingecko.com/api/v3/{path}")).header("x-cg-pro-api-key", k), "coingecko-pro"),
        None => (http.get(format!("https://api.coingecko.com/api/v3/{path}")), "coingecko"),
    };
    let v: serde_json::Value =
        req.send().and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| e.without_url().to_string())?;
    let points = v["prices"]
        .as_array()
        .map(|a| a.iter().filter_map(|p| Some((p[0].as_f64()? as i64 / 1000, p[1].as_f64()?))).collect())
        .unwrap_or_default();
    Ok((points, source))
}

/// `vsm price-history`: at most two hours of points, as JSON.
fn price_history(asset: &str, from: i64, to: i64) {
    if from >= to || to - from > 7200 || from <= 0 {
        die("need 0 < from < to and a window of at most 7200 s");
    }
    let (points, source) = history_points(asset, from, to).unwrap_or_else(|e| die(&format!("price history: {e}")));
    println!("{}", serde_json::json!({"asset": asset, "points": points, "source": source}));
}

/// The point nearest to `ts`, if one lies within `max_gap` seconds of it: (price, its time).
fn nearest(points: &[(i64, f64)], ts: i64, max_gap: i64) -> Option<(f64, i64)> {
    points.iter().min_by_key(|(t, _)| (t - ts).abs()).filter(|(t, _)| (t - ts).abs() <= max_gap).map(|(t, p)| (*p, *t))
}

// ---- prices ---------------------------------------------------------------------

/// USD spot for every listed asset in one CoinGecko call (Pro when the key is on
/// this machine). `full`: every digit, and the time CoinGecko last updated each
/// price (what a round settles on); otherwise two decimals and no time. When
/// CoinGecko fails and `fallback` allows it, Binance's USDT pairs stand in; a
/// Binance price carries no time of its own. Never fails silently: an asset
/// missing from both sources is left out.
#[allow(clippy::type_complexity)]
fn spot(full: bool, fallback: bool) -> Result<(Vec<(&'static str, f64, Option<i64>)>, &'static str), String> {
    let http = http_client(10);
    let ids = ASSETS.iter().map(|a| a.1).collect::<Vec<_>>().join(",");
    let url = if full {
        format!("simple/price?ids={ids}&vs_currencies=usd&precision=full&include_last_updated_at=true")
    } else {
        format!("simple/price?ids={ids}&vs_currencies=usd&precision=2")
    };
    let pro_key = coingecko_key();
    let cg = match &pro_key {
        Some(k) => http.get(format!("https://pro-api.coingecko.com/api/v3/{url}")).header("x-cg-pro-api-key", k),
        None => http.get(format!("https://api.coingecko.com/api/v3/{url}")),
    }
    .send()
    .and_then(|r| r.error_for_status())
    .and_then(|r| r.json::<serde_json::Value>())
    .map_err(|e| e.without_url().to_string());
    let source = if pro_key.is_some() { "coingecko-pro" } else { "coingecko" };
    if let Ok(v) = &cg {
        let px: Vec<(&str, f64, Option<i64>)> = ASSETS
            .iter()
            .filter_map(|(sym, id, _)| {
                let at = v[*id]["last_updated_at"].as_i64();
                (!full || at.is_some()).then_some((*sym, v[*id]["usd"].as_f64()?, at))
            })
            .collect();
        if px.len() == ASSETS.len() {
            return Ok((px, source));
        }
    }
    let cg_err = cg.err().unwrap_or_else(|| "incomplete".into());
    if !fallback {
        return Err(format!("coingecko: {cg_err}"));
    }
    let mut px = vec![];
    let mut errs = vec![];
    for &(sym, _, pair) in ASSETS.iter().filter(|a| !a.2.is_empty()) {
        match http
            .get(format!("https://api.binance.com/api/v3/ticker/price?symbol={pair}"))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json::<serde_json::Value>())
        {
            Ok(v) => match v["price"].as_str().and_then(|p| p.parse::<f64>().ok()) {
                Some(p) => px.push((sym, p, None)),
                None => errs.push(format!("{sym}: no price")),
            },
            Err(e) => errs.push(format!("{sym}: {}", e.without_url())),
        }
    }
    if px.is_empty() {
        return Err(format!("coingecko: {cg_err}; binance: {}", errs.join(", ")));
    }
    Ok((px, "binance"))
}

/// Spot to every digit, what `vsm price` prints: two decimals would read BONK as 0.
fn usd_prices() -> Result<(Vec<(&'static str, f64)>, &'static str), String> {
    spot(true, true).map(|(px, source)| (px.into_iter().map(|(a, p, _)| (a, p)).collect(), source))
}

/// One reading of an asset's USD price. `ts` is when the source says it last
/// updated it; a stand-in price (`primary` false) has only the time it was fetched.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Obs {
    usd: f64,
    ts: i64,
    primary: bool,
}

/// Full-precision readings with their times, what the rounds settle on.
#[allow(clippy::type_complexity)]
fn usd_observations(fallback: bool) -> Result<(Vec<(&'static str, Obs)>, &'static str), String> {
    let t = now();
    spot(true, fallback)
        .map(|(px, source)| (px.into_iter().map(|(a, usd, at)| (a, Obs { usd, ts: at.unwrap_or(t), primary: at.is_some() })).collect(), source))
}

/// A closed 1-second candle of Binance spot: (the second it opens at, its close).
type Candle = (i64, f64);

/// The closed candles in a klines answer ([openTimeMs, open, high, low, close, ..] a
/// row, oldest first): every row but the newest, which may still be trading. A second
/// with no trade has its candle all the same (the close before it, carried).
fn closed_candles(rows: &serde_json::Value) -> Vec<Candle> {
    let mut out: Vec<Candle> = rows
        .as_array()
        .map(|a| a.iter().filter_map(|r| Some((r[0].as_i64()? / 1000, r[4].as_str()?.parse::<f64>().ok()?))).collect())
        .unwrap_or_default();
    out.pop();
    out.retain(|(_, usd)| usd.is_finite() && *usd > 0.0);
    out
}

/// One connection kept for the candle reads: a tick every 2 s must not pay a handshake each.
fn candle_http() -> &'static reqwest::blocking::Client {
    static HTTP: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| http_client(4))
}

/// The closed 1-second candles of `asset` from the second `from` on (`limit` rows asked).
fn candles(asset: &str, from: i64, limit: i64) -> Result<Vec<Candle>, String> {
    let pair = asset_info(asset).2;
    let url = format!("https://data-api.binance.vision/api/v3/klines?symbol={pair}&interval=1s&startTime={}&limit={limit}", from * 1000);
    let rows: serde_json::Value =
        candle_http().get(url).send().and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| e.without_url().to_string())?;
    Ok(closed_candles(&rows))
}

/// "Dec 7, 2026 21:00" for a unix time, UTC (days-from-civil, Hinnant).
fn utc_label(ts: i64) -> String {
    let (days, secs) = (ts.div_euclid(86_400), ts.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {d}, {y} {:02}:{:02}", M[(mo - 1) as usize], secs / 3600, secs % 3600 / 60)
}

fn log_oracle(v: serde_json::Value) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir().join("oracle.jsonl")).expect("oracle.jsonl");
    writeln!(f, "{v}").expect("write oracle.jsonl");
    eprintln!("oracle {v}");
}

/// Runs a `vsm` subcommand as a child process: a failed step is logged and the
/// loop goes on (every in-process step exits on failure, which a loop cannot).
fn sub(args: &[&str]) -> Result<String, String> {
    // A rebuild replaces this binary while the loop runs; Linux then reports
    // "<path> (deleted)". The path itself holds the new build.
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let me = PathBuf::from(me.to_string_lossy().trim_end_matches(" (deleted)").to_string());
    let out = std::process::Command::new(me).args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("failed").trim().to_string())
    }
}

// ---- the oracle: rounds ---------------------------------------------------------

/// The next two lock times after `t`: multiples of `round`, strictly ahead.
fn next_locks(t: i64, round: i64) -> [i64; 2] {
    let next = (t.div_euclid(round) + 1) * round;
    [next, next + round]
}

/// The lock times a market should still be opened for at `t`: the next two, each
/// only while bets have ROUND_MIN_OPEN_SECS left to land.
fn locks_to_open(t: i64, round: i64) -> Vec<i64> {
    next_locks(t, round).into_iter().filter(|lock| lock - t >= ROUND_MIN_OPEN_SECS).collect()
}

/// On demand: the lock times that should have a market at `t`, soonest first. `rounds`
/// are the (lock, end) of every round not over yet. Without demand nothing is opened.
/// Idle, one round is: it locks at `start` (a warm-up from now, chosen by the caller).
/// From then on `keep` rounds are kept ahead, each locking when the one before it ends.
/// If all that is left is a round already playing with less than `warmup` to go, the
/// next one would lock too soon to be picked: the chain starts again at `start`.
fn demand_locks(t: i64, demand: bool, warmup: i64, start: i64, rounds: &[(i64, i64)], keep: usize) -> Vec<i64> {
    if !demand {
        return vec![];
    }
    let mut ahead: Vec<i64> = rounds.iter().filter(|(lock, end)| *lock > t && *end > t).map(|(lock, _)| *lock).collect();
    ahead.sort_unstable();
    ahead.dedup();
    if ahead.len() < keep {
        let last_end = rounds.iter().map(|(_, end)| *end).filter(|end| *end > t).max();
        ahead.push(match last_end {
            Some(end) if !ahead.is_empty() || end - t >= warmup => end,
            _ => start,
        });
    }
    ahead.retain(|lock| lock - t >= ROUND_MIN_OPEN_SECS);
    ahead
}

/// The rounds as `demand_locks` should see them when `gap` seconds are kept between a
/// finish and the next start: each holds its place until `gap` after its end.
fn held_until(rounds: &[(i64, i64)], gap: i64) -> Vec<(i64, i64)> {
    rounds.iter().map(|(lock, end)| (*lock, *end + gap)).collect()
}

/// `t` or the next multiple of `step` after it.
fn up_to_step(t: i64, step: i64) -> i64 {
    t.div_euclid(step) * step + if t.rem_euclid(step) == 0 { 0 } else { step }
}

/// "Will SOL/USD be higher at 00:10 UTC than at 00:05 UTC on Dec 8, 2026?": the
/// end first, then the lock; the date is the end's. A round that does not start
/// and end on the minute (on demand) names its seconds: "at 00:10:25 UTC than at
/// 00:05:25 UTC".
fn round_question(asset: &str, lock_ts: i64, end_ts: i64) -> String {
    let end = utc_label(end_ts);
    let date = end.rsplit_once(' ').unwrap().0;
    let seconds = lock_ts.rem_euclid(60) != 0 || end_ts.rem_euclid(60) != 0;
    let time = |ts: i64| {
        let s = ts.rem_euclid(86_400);
        let hm = format!("{:02}:{:02}", s / 3600, s % 3600 / 60);
        if seconds { format!("{hm}:{:02}", s % 60) } else { hm }
    };
    format!("Will {asset}/USD be higher at {} UTC than at {} UTC on {date}?", time(end_ts), time(lock_ts))
}

/// One round length and its rhythm on demand: the first round of a chain locks `warmup`
/// seconds after it is asked for, each next one `gap` after the one before it ends, and
/// `ahead` rounds are kept open for bets.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tier {
    secs: i64,
    warmup: i64,
    gap: i64,
    ahead: usize,
}

/// The rhythm of a round length under `--rounds`. Under 300 s the next two locks are
/// kept open, from there on the next one.
fn tier(secs: i64) -> Tier {
    let (warmup, gap) = match secs {
        ..=59 => (25, 20),
        60..=299 => (40, 30),
        300..=3599 => (60, 60),
        _ => (120, 300),
    };
    Tier { secs, warmup, gap, ahead: if secs < 300 { 2 } else { 1 } }
}

/// What a new round of this length settles on, when that is not CoinGecko.
fn tier_source(secs: i64) -> Option<&'static str> {
    (secs < CANDLE_BELOW_SECS).then_some(BINANCE_1S)
}

/// Whether this round settles on the 1-second candles: said by the entry, as written
/// at creation. A round made before there were tiers says nothing and stays on CoinGecko.
fn on_candles(e: &MarketEntry) -> bool {
    e.source.as_deref() == Some(BINANCE_1S)
}

/// A round on candles that can still get its start or its finish at `t`.
fn candle_round_open(e: &MarketEntry, missed: &HashSet<String>, t: i64) -> bool {
    on_candles(e)
        && e.resolve_sig.is_none()
        && e.fin.is_none()
        && !missed.contains(&e.market)
        && e.end().is_some_and(|end| t <= end + CANDLE_WITHIN_SECS + TIE_WALK_SECS)
}

/// The assets whose 1-second candles a tick reads at `t`: those with a round on candles
/// open, playing or waiting for its result, and those a player asked a round on candles
/// of within the demand window. While there is one the loop ticks every FAST_TICK_SECS.
fn candle_assets(cfg: &RoundCfg, markets: &[MarketEntry], missed: &HashSet<String>, demand: &HashMap<String, i64>, t: i64) -> Vec<&'static str> {
    let asked = |a: &str| {
        cfg.assets.iter().any(|x| *x == a)
            && cfg.on_demand.is_some_and(|window| {
                cfg.tiers.iter().any(|x| tier_source(x.secs).is_some() && demand.get(&pair_key(a, Some(x.secs))).is_some_and(|at| t - at <= window))
            })
    };
    ASSETS
        .iter()
        .map(|(sym, _, _)| *sym)
        .filter(|a| has_candles(a) && (asked(a) || markets.iter().any(|e| e.asset() == *a && candle_round_open(e, missed, t))))
        .collect()
}

/// The second a candle read of `asset` starts at: the earliest lock or end one of its
/// rounds still waits for, and where the chart's feed stopped (a minute back at first).
fn candles_from(asset: &str, markets: &[MarketEntry], missed: &HashSet<String>, logged: Option<i64>, t: i64) -> i64 {
    let due = markets
        .iter()
        .filter(|e| e.asset() == asset && candle_round_open(e, missed, t))
        .filter_map(|e| if e.price_open.is_none() { e.close_ts } else { e.end() })
        .filter(|moment| *moment <= t)
        .min();
    let feed = logged.map_or(0, |last| last + 1).max(t - CANDLE_FEED_BACK_SECS);
    due.map_or(feed, |d| d.min(feed)).max(t - 120)
}

/// The rule a round settles by on 1-second candles. The start is the close of the
/// candle that opens at the lock second, the finish the close of the one that opens at
/// the end second. A finish equal to the start walks forward one second at a time, at
/// most TIE_WALK_SECS, until the close differs; still equal is Down ("no"). `candles`
/// are closed ones and `now` is when they were read: a candle counts only within
/// CANDLE_WITHIN_SECS of its second. Later than that the round is Missed: it stays
/// unresolved and, past its deadline, void.
fn candle_step(lock: i64, end: i64, deadline: i64, open: Option<f64>, now: i64, candles: &[Candle]) -> Step {
    if now > deadline {
        return Step::Void;
    }
    let at = |sec: i64| candles.iter().find(|(ts, _)| *ts == sec).map(|(_, usd)| *usd);
    let late = |sec: i64| now - sec > CANDLE_WITHIN_SECS;
    let Some(open) = open else {
        return match at(lock) {
            _ if now < lock => Step::Wait,
            _ if late(lock) => Step::Missed,
            Some(usd) => Step::Lock { usd, ts: lock },
            None => Step::Wait,
        };
    };
    if now < end {
        return Step::Wait;
    }
    for sec in end..=end + TIE_WALK_SECS {
        if late(sec) {
            return Step::Missed;
        }
        match at(sec) {
            None => return Step::Wait,
            Some(usd) if usd != open || sec == end + TIE_WALK_SECS => return Step::Resolve { yes: usd > open, usd, ts: sec },
            Some(_) => {}
        }
    }
    Step::Wait
}

/// What the oracle does next for one unresolved round.
#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    /// This reading is the round's open.
    Lock { usd: f64, ts: i64 },
    /// The round ended with no open on record: take it from the price history at the lock.
    Backfill,
    /// Sign the outcome: Up ("yes") only if the close is above the open; a tie is "no".
    Resolve { yes: bool, usd: f64, ts: i64 },
    /// Strict settling only: the lock or the end went by and the source gave no price
    /// for it in time. Nothing stands in: the round stays unresolved and, past its
    /// deadline, void.
    Missed,
    /// Past the resolve deadline: the market is void and its tickets refund.
    Void,
}

/// The rule every round settles by: the open is the first reading the source dates
/// at or after the lock, the close the first it dates at or after the end. A
/// stand-in reading (no time of its own) counts only once the boundary is
/// FALLBACK_AFTER_SECS behind. `within` makes it strict: the reading must also be
/// dated no later than that many seconds after the boundary, and a boundary the
/// source has left behind is Missed, with no backfill from the price history.
fn round_step(lock: i64, end: i64, deadline: i64, open: Option<f64>, now: i64, obs: Option<Obs>, within: Option<i64>) -> Step {
    if now > deadline {
        return Step::Void;
    }
    let at_or_after = |boundary: i64| {
        obs.filter(|o| o.ts >= boundary && (o.primary || now - boundary >= FALLBACK_AFTER_SECS) && within.is_none_or(|w| o.ts - boundary <= w))
    };
    // Strict only: the source already dates its price past the window, or the window and
    // the time a late answer takes to show up are both over.
    let missed = |boundary: i64| {
        within.is_some_and(|w| now - boundary > w + SHOWS_UP_WITHIN_SECS || obs.is_some_and(|o| o.primary && o.ts - boundary > w))
    };
    match open {
        None if now < lock => Step::Wait,
        None if now >= end && within.is_some() => Step::Missed,
        None if now >= end => Step::Backfill,
        None => match at_or_after(lock) {
            Some(o) if o.ts < end => Step::Lock { usd: o.usd, ts: o.ts },
            _ if missed(lock) => Step::Missed,
            _ => Step::Wait,
        },
        Some(_) if now < end => Step::Wait,
        Some(open) => match at_or_after(end) {
            Some(o) => Step::Resolve { yes: o.usd > open, usd: o.usd, ts: o.ts },
            None if missed(end) => Step::Missed,
            None => Step::Wait,
        },
    }
}

/// Whether a tick reads the price. On the fixed grid, always. On demand, only while a
/// round can still use one: it is open, playing, or over and not resolved yet. With
/// nobody playing there is nothing to settle and no chart to draw, and the key is metered.
fn wants_price(on_demand: bool, missed: &HashSet<String>, markets: &[MarketEntry], t: i64) -> bool {
    !on_demand
        || markets.iter().any(|e| {
            e.resolve_sig.is_none()
                && e.fin.is_none()
                && !on_candles(e)
                && !missed.contains(&e.market)
                && e.end().is_some_and(|end| t <= end + OBSERVE_WITHIN_SECS + SHOWS_UP_WITHIN_SECS)
        })
}

/// Whether a round is still owed a price it may get any second: its open from the lock,
/// its close from the end, for READING_FIRST_SECS (or the round's length, if shorter).
fn reading_owed(lock: i64, end: i64, open: Option<f64>, t: i64) -> bool {
    let since = t - if open.is_none() { lock } else { end };
    (0..READING_FIRST_SECS.min(end - lock)).contains(&since)
}

/// Markets the loop still works on at `t`: a round from its lock until an hour
/// past its end, an hourly market from its close for two days. A market it saw
/// swept (`fin`) is done.
fn oracle_active(e: &MarketEntry, t: i64) -> bool {
    if e.fin.is_some() {
        return false;
    }
    match (e.round_secs, e.close_ts) {
        (Some(_), Some(lock)) => t >= lock && t <= e.end().unwrap_or(lock) + ROUND_SETTLE_SECS,
        (None, Some(close)) => e.oracle && t >= close && t - close < 48 * 3600,
        _ => false,
    }
}

struct RoundCfg {
    /// The round length a page gets when it names none: a minute if offered, the first otherwise.
    round: i64,
    /// Every round length offered, each with its rhythm.
    tiers: Vec<Tier>,
    reveal: i64,
    assets: Vec<&'static str>,
    seed: u32,
    /// Seconds the loop rests between two ticks.
    tick: u64,
    /// Rounds only while the node saw a player within this many seconds. None: the fixed grid.
    on_demand: Option<i64>,
    /// On demand, how long after it is asked for the first round of a chain locks, at
    /// the default length (every length has its own, and its own gap: `tiers`).
    warmup: i64,
    /// Print what would be done; send and write nothing.
    dry: bool,
}

impl RoundCfg {
    fn from_args(a: &[String]) -> Self {
        let num = |f: &str, d: i64| arg(a, f).map(|n| n.parse::<i64>().unwrap_or_else(|_| die(&format!("{f} must be a number")))).unwrap_or(d);
        let (reveal, seed) = (num("--reveal", ROUND_REVEAL_SECS), num("--seed", 1));
        let given = |f: &str| arg(a, f).map(|_| num(f, 0));
        // `--rounds 10,60,300,3600`: every length with its own rhythm (`tier`), unless
        // --warmup or --gap says one for all. `--round N`: one length, as before.
        let tiers: Vec<Tier> = match arg(a, "--rounds") {
            Some(list) => {
                if arg(a, "--round").is_some() {
                    die("--round or --rounds, not both");
                }
                let mut tiers: Vec<Tier> = vec![];
                for x in list.split(',').map(str::trim).filter(|x| !x.is_empty()) {
                    let d = tier(x.parse().unwrap_or_else(|_| die("--rounds must be seconds, comma separated")));
                    if !tiers.iter().any(|t| t.secs == d.secs) {
                        tiers.push(Tier { warmup: given("--warmup").unwrap_or(d.warmup), gap: given("--gap").unwrap_or(d.gap), ..d });
                    }
                }
                tiers
            }
            None => vec![Tier { secs: num("--round", ROUND_SECS), warmup: num("--warmup", ROUND_WARMUP_SECS), gap: num("--gap", 0), ahead: 2 }],
        };
        if tiers.is_empty() || tiers.iter().any(|t| t.secs < 10) || reveal < 10 || !(0..=8).contains(&seed) {
            die("a round must be at least 10 s, --reveal at least 10 s, --seed between 0 and 8");
        }
        let tick = num("--tick", ORACLE_TICK_SECS as i64);
        if tiers.iter().any(|t| !(0..=600).contains(&t.gap)) {
            die("--gap must be 0 to 600 s");
        }
        // A bare `--on-demand` must not fall back to the fixed grid without a word.
        let on_demand = flag(a, "--on-demand").then(|| num("--on-demand", 0));
        if !(1..=60).contains(&tick) || tiers.iter().any(|t| t.warmup < ROUND_MIN_OPEN_SECS) || on_demand.is_some_and(|secs| secs < 10) {
            die("--tick must be 1 to 60 s, --warmup at least 20 s, --on-demand at least 10 s");
        }
        // The fixed grid opens a round twenty seconds before its lock at the latest.
        if on_demand.is_none() && tiers.iter().any(|t| t.secs < 60) {
            die("rounds under 60 s need --on-demand");
        }
        let mut assets: Vec<&'static str> = vec![];
        for x in arg(a, "--assets").unwrap_or_else(|| "SOL".into()).split(',').map(str::trim).filter(|x| !x.is_empty()) {
            let sym = asset_info(x).0;
            if !assets.contains(&sym) {
                assets.push(sym);
            }
        }
        if assets.is_empty() {
            die("--assets needs at least one of SOL, BTC, ETH, BONK, WIF, JUP");
        }
        let main = *tiers.iter().find(|t| t.secs == 60).unwrap_or(&tiers[0]);
        RoundCfg { round: main.secs, tiers, reveal, assets, seed: seed as u32, tick: tick as u64, on_demand, warmup: main.warmup, dry: flag(a, "--dry-run") }
    }
}

/// What the loop remembers between ticks. Nothing a restart cannot rebuild.
#[derive(Default)]
struct Loop {
    balances_at: i64,
    /// The cluster answered that it is not mainnet (asked until it answers).
    devnet: bool,
    /// When CoinGecko last answered; Binance stands in only after a silence.
    primary_at: i64,
    /// The newest reading already in prices.jsonl, per asset.
    logged: HashMap<&'static str, i64>,
    /// Skips already logged, so each is said once.
    said: HashSet<String>,
    /// Markets whose house winners were revealed by this process.
    revealed: HashSet<String>,
    /// "what:market" -> tries made.
    tries: HashMap<String, u32>,
    backfill_at: HashMap<String, i64>,
    /// Rounds whose lock or end went by unseen (strict settling): no price can resolve them.
    missed: HashSet<String>,
    /// On demand: the last tick read no price, nobody was playing.
    asleep: bool,
    /// The lane's last step was a payout or a sweep: its next turn is offered to a
    /// round the schedule lacks first, so a queue of those never keeps a market waiting.
    cleaned: bool,
    /// On demand: the lock chosen for the first round of a pair's chain, kept until that
    /// round is made, so every retry asks for the same market.
    start_locks: HashMap<(&'static str, i64), i64>,
    /// The newest 1-second candle already in prices.jsonl, per asset.
    candle_logged: HashMap<&'static str, i64>,
    /// The last tick read candles: the next one comes FAST_TICK_SECS later.
    fast: bool,
    /// When CoinGecko was last asked: once every `--tick` seconds at most.
    read_at: i64,
    /// When a failed candle read was last said.
    candle_err_at: i64,
    /// The step that can wait which is running in the background now (`start`).
    lane: Option<Running>,
}

/// A `vsm` subcommand running in the background, and the event to log once it is done.
struct Running {
    what: &'static str,
    args: Vec<String>,
    event: serde_json::Value,
    child: std::thread::JoinHandle<Result<String, String>>,
}

impl Loop {
    fn tried(&self, what: &str, market: &str) -> u32 {
        self.tries.get(&format!("{what}:{market}")).copied().unwrap_or(0)
    }
    /// Counts one more try; false once `max` were made.
    fn may_try(&mut self, what: &str, market: &str, max: u32) -> bool {
        let n = self.tries.entry(format!("{what}:{market}")).or_default();
        *n += 1;
        *n <= max
    }
}

/// An oracle event: appended to oracle.jsonl, or only printed in a dry run.
fn note(cfg: &RoundCfg, v: serde_json::Value) {
    if cfg.dry {
        println!("{}", serde_json::json!({ "dry_run": v }));
    } else {
        log_oracle(v);
    }
}

/// A `vsm` subcommand with effects, as a child process; a dry run only prints what
/// would run. A failure is logged here and the loop goes on.
fn act(cfg: &RoundCfg, what: &str, args: &[&str]) -> Option<String> {
    if cfg.dry {
        println!("{}", serde_json::json!({"dry_run": {"run": args}}));
        return None;
    }
    match sub(args) {
        Ok(out) => Some(out),
        Err(err) => {
            eprintln!("oracle: {what} failed: {err} ({})", args.join(" "));
            None
        }
    }
}

/// Whether a step that can wait may start now: one runs at a time (a dry run only prints).
fn lane_free(cfg: &RoundCfg, lp: &Loop) -> bool {
    cfg.dry || lp.lane.is_none()
}

/// Starts a step that can wait (a new round, its seeds, a payout, a sweep) as a child
/// process in the background: each is a transaction or two and takes seconds, and a
/// 10 s round's lock or end must not wait for it. The caller asked `lane_free` first.
/// `finish_job` logs `event` once the child is done; a dry run only prints what would run.
fn start(cfg: &RoundCfg, lp: &mut Loop, what: &'static str, args: &[&str], event: serde_json::Value) {
    if cfg.dry {
        println!("{}", serde_json::json!({"dry_run": {"run": args}}));
        return;
    }
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let run = args.clone();
    let child = std::thread::spawn(move || sub(&run.iter().map(String::as_str).collect::<Vec<_>>()));
    lp.cleaned = matches!(what, "claim" | "sweep");
    lp.lane = Some(Running { what, args, event, child });
}

/// The background step, once it is done (`wait`: however long it takes): a failure is
/// logged and the loop goes on, as with any other step; a success logs its event with
/// what the child answered (the new market, the seeds' signature).
fn finish_job(cfg: &RoundCfg, lp: &mut Loop, wait: bool) {
    if !lp.lane.as_ref().is_some_and(|job| wait || job.child.is_finished()) {
        return;
    }
    let Some(job) = lp.lane.take() else { return };
    let out = match job.child.join() {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => return eprintln!("oracle: {} failed: {err} ({})", job.what, job.args.join(" ")),
        Err(_) => return eprintln!("oracle: {} panicked ({})", job.what, job.args.join(" ")),
    };
    let mut event = job.event;
    match job.what {
        "create" => event["market"] = out.trim_start_matches("market ").trim().into(),
        "seed" => event["signature"] = serde_json::from_str::<serde_json::Value>(&out).unwrap_or_default()["signature"].clone(),
        _ => {}
    }
    if !event.is_null() {
        note(cfg, event);
    }
}

/// The newest reading already in prices.jsonl per asset, so a restart repeats none:
/// of the 1-second candles (`candles`) or of every other source.
fn logged_prices(candles: bool) -> HashMap<&'static str, i64> {
    let mut last = HashMap::new();
    let Ok(text) = std::fs::read_to_string(dir().join("prices.jsonl")) else { return last };
    for line in text.lines().rev().take(2000) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let (Some(asset), Some(ts)) = (v["asset"].as_str(), v["ts"].as_i64()) else { continue };
        if (v["src"] == BINANCE_1S) != candles {
            continue;
        }
        if let Some((sym, _, _)) = ASSETS.iter().find(|(sym, _, _)| *sym == asset) {
            let newest = last.entry(*sym).or_insert(ts);
            *newest = (*newest).max(ts);
        }
    }
    last
}

/// One line per new reading: the chart's feed. The node serves prices from this
/// file, so the page draws exactly the readings the rounds settle on.
fn log_price(cfg: &RoundCfg, asset: &str, usd: f64, ts: i64, src: &str) {
    let line = price_line(asset, usd, ts, src);
    if cfg.dry {
        println!("{{\"dry_run\":{{\"prices.jsonl\":{line}}}}}");
        return;
    }
    let wrote = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir().join("prices.jsonl"))
        .and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
    if let Err(e) = wrote {
        eprintln!("oracle: prices.jsonl: {e}");
    }
}

/// {"asset":"SOL","ts":1796686030,"usd":59.53,"src":"coingecko"}: `ts` is when the
/// source dated the price (the fetch time for a stand-in), `usd` every digit it gave.
fn price_line(asset: &str, usd: f64, ts: i64, src: &str) -> String {
    format!("{{\"asset\":\"{asset}\",\"ts\":{ts},\"usd\":{},\"src\":\"{src}\"}}", serde_json::to_string(&usd).unwrap())
}

/// Rounds. For every asset there is a market for each of the next two lock
/// times. Bets land until the lock; the round is then live for `round` seconds.
/// The open is the first price the source dates at or after the lock, the close
/// the first it dates at or after the end; Up ("yes") wins only if the close is
/// above the open. The oracle signs the outcome with its FN-DSA-512 key and the
/// program verifies it. The house puts tickets on both sides of every round
/// with one key of its own, opens its winners as soon as the outcome is signed,
/// claims after the reveal window and sweeps once every revealed winner is paid.
/// Hourly threshold markets made before rounds are still resolved as they were.
///
/// `--on-demand <secs>`: the lock times are not a fixed grid. A round is opened only
/// while the node saw a player in the last <secs> (it stamps the `demand` file): the
/// first one locks a warm-up after it is asked for, the next ones back to back, two
/// ahead. With demand gone nothing new is opened and what exists is settled as ever;
/// with nobody playing the price source is not asked at all. These rounds settle
/// strictly: a lock or an end the oracle did not see in time is never guessed.
fn oracle(once: bool, cfg: RoundCfg) {
    // A dry run only reads: it neither waits on the running loop's lock nor writes.
    let _only_one = (!cfg.dry).then(|| file_lock("oracle.lock"));
    // No request is made here: an unreachable RPC at start is the first tick's problem,
    // logged and tried again like any other.
    let r = Rpc::new(&std::env::var("VINELAND_RPC").unwrap_or_else(|_| "https://api.devnet.solana.com".into()));
    let mut lp = Loop { primary_at: now(), logged: logged_prices(false), candle_logged: logged_prices(true), ..Default::default() };
    eprintln!(
        "oracle: {} s rounds on {}, {} s to reveal, {} house ticket(s) a side{}",
        cfg.tiers.iter().map(|t| t.secs.to_string()).collect::<Vec<_>>().join(", "),
        cfg.assets.join(", "),
        cfg.reveal,
        cfg.seed,
        if cfg.dry { " (dry run: nothing is sent or written)" } else { "" }
    );
    if let Some(secs) = cfg.on_demand {
        eprintln!("oracle: on demand: a pair gets rounds only while a player was seen on it in the last {secs} s");
        for x in &cfg.tiers {
            eprintln!(
                "oracle: {} s rounds: the first locks {} s after it is asked for, each next one {} s after the one before ends, {} kept open, settled on {}",
                x.secs,
                x.warmup,
                x.gap,
                x.ahead,
                tier_source(x.secs).unwrap_or("coingecko")
            );
        }
    }
    if cfg.tick != ORACLE_TICK_SECS {
        eprintln!("oracle: a tick every {} s", cfg.tick);
    }
    loop {
        if !survive(|| oracle_tick(&r, &cfg, &mut lp)) {
            eprintln!("oracle: that tick panicked; going on with the next");
        }
        if once {
            finish_job(&cfg, &mut lp, true);
            break;
        }
        // The next tick: 2 s on while candles are read, `--tick` otherwise, and at once when
        // the background step is done (a new market's seeds, a sweep after its claim).
        let until = std::time::Instant::now() + Duration::from_secs(if lp.fast { FAST_TICK_SECS.min(cfg.tick) } else { cfg.tick });
        while std::time::Instant::now() < until && !lp.lane.as_ref().is_some_and(|job| job.child.is_finished()) {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// {"round_secs":60,"tiers":[10,60,300,3600],"assets":["SOL","BTC","ETH"],"default_secs":60,"on_demand":true,
///  "demand_secs":180,"warmup_secs":40,"tick_secs":8,"ts":1796697000}: `round_secs` is the default length.
fn status_json(cfg: &RoundCfg, t: i64) -> serde_json::Value {
    serde_json::json!({
        "round_secs": cfg.round, "tiers": cfg.tiers.iter().map(|x| x.secs).collect::<Vec<_>>(), "assets": cfg.assets, "default_secs": cfg.round,
        "on_demand": cfg.on_demand.is_some(), "demand_secs": cfg.on_demand, "warmup_secs": cfg.warmup, "tick_secs": cfg.tick, "ts": t,
    })
}

/// rounds.json in the state directory, rewritten every tick: what `vsm-node` tells the
/// page about the engine in /api/health (the round length, whether rounds wait for
/// demand, and how long ago the loop last ticked).
fn write_status(cfg: &RoundCfg, lp: &mut Loop, t: i64) {
    if cfg.dry {
        return;
    }
    let (tmp, path) = (dir().join("rounds.json.tmp"), dir().join("rounds.json"));
    let wrote = std::fs::write(&tmp, status_json(cfg, t).to_string()).and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(e) = wrote {
        if lp.said.insert("rounds.json".into()) {
            eprintln!("oracle: rounds.json: {e}");
        }
    }
}

/// When the node last saw a player (`GET /api/markets?active=1`): the unix time it keeps
/// in the state directory's `demand` file.
fn demand_stamp() -> Option<i64> {
    std::fs::read_to_string(dir().join("demand")).ok()?.trim().parse().ok()
}

/// When the node last saw a player on each pair: demand.json, {"BTC:10": unix, ..}.
/// With no such file (a node from before the pairs) its single stamp counts for SOL at
/// the default length, which is what a page that names no pair asks for.
fn pair_demand(default_secs: i64) -> HashMap<String, i64> {
    match std::fs::read(dir().join("demand.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(pairs) => pairs,
        None => demand_stamp().map(|at| HashMap::from([(pair_key("SOL", Some(default_secs)), at)])).unwrap_or_default(),
    }
}

/// Runs one tick. Nothing transient may end the loop: the tick logs a network, RPC
/// or price-source error and the next one tries again; should it panic all the
/// same, the panic costs that tick only. False if it did.
fn survive(tick: impl FnOnce()) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(tick)).is_ok()
}

fn oracle_tick(r: &Rpc, cfg: &RoundCfg, lp: &mut Loop) {
    // before the state is read: what the background step wrote is in it
    finish_job(cfg, lp, false);
    let s = load();
    let t = now();
    write_status(cfg, lp, t);

    let demand = if cfg.on_demand.is_some() { pair_demand(cfg.round) } else { HashMap::new() };
    let feeds = candle_assets(cfg, &s.markets, &lp.missed, &demand, t);

    // 1. One CoinGecko read every `--tick` seconds at most. Every new reading of a played
    //    asset goes to the chart's feed, unless the asset's candles are feeding it.
    //    On demand, none while no round that settles on it is being played.
    let mut obs: HashMap<&'static str, Obs> = HashMap::new();
    let mut source = "";
    if !wants_price(cfg.on_demand.is_some(), &lp.missed, &s.markets, t) {
        lp.asleep = true;
    } else if t - lp.read_at >= cfg.tick as i64 {
        lp.read_at = t;
        if std::mem::take(&mut lp.asleep) {
            // CoinGecko was not asked meanwhile, which is not silence: no stand-in yet.
            lp.primary_at = t;
        }
        match usd_observations(t - lp.primary_at >= FALLBACK_AFTER_SECS / 2) {
            Ok((list, src)) => {
                source = src;
                for (asset, o) in list {
                    if o.primary {
                        lp.primary_at = t;
                    }
                    if cfg.assets.contains(&asset) && !feeds.contains(&asset) && lp.logged.get(asset).is_none_or(|last| o.ts > *last) {
                        lp.logged.insert(asset, o.ts);
                        log_price(cfg, asset, o.usd, o.ts, if o.primary { "coingecko" } else { "binance" });
                    }
                    obs.insert(asset, o);
                }
            }
            Err(e) => eprintln!("oracle: no price: {e}"),
        }
    }

    // 1b. The 1-second candles of every asset with a round that settles on them, or a
    //     player waiting for one: every closed candle goes to the chart's feed, and the
    //     rounds below take their start and their finish from this very read.
    let mut candle_obs: HashMap<&'static str, (i64, Vec<Candle>)> = HashMap::new();
    lp.fast = !feeds.is_empty();
    for asset in feeds.iter().copied() {
        let from = candles_from(asset, &s.markets, &lp.missed, lp.candle_logged.get(asset).copied(), t);
        match candles(asset, from, t - from + 5) {
            Ok(list) => {
                for (ts, usd) in &list {
                    if lp.candle_logged.get(asset).is_none_or(|last| ts > last) {
                        lp.candle_logged.insert(asset, *ts);
                        log_price(cfg, asset, *usd, *ts, BINANCE_1S);
                    }
                }
                candle_obs.insert(asset, (now(), list));
            }
            Err(e) if t - lp.candle_err_at >= 30 => {
                lp.candle_err_at = t;
                eprintln!("oracle: no candles for {asset}: {e}");
            }
            Err(_) => {}
        }
    }

    // The programs are not audited: nothing is read from or sent to a cluster until it has
    // answered that it is not mainnet. Unreachable is not an answer: ask again next tick.
    if !lp.devnet {
        match r.refuse_mainnet() {
            Ok(()) => lp.devnet = true,
            Err(e) if e.starts_with("refusing") => die(&e),
            Err(e) => {
                eprintln!("oracle: {}", e.lines().next().unwrap_or("cannot reach the RPC"));
                return;
            }
        }
    }

    // 2. The chain's view of every market there is still work on, in one read.
    let active: Vec<&MarketEntry> = s.markets.iter().filter(|e| oracle_active(e, t)).collect();
    let keys: Vec<Pubkey> = active.iter().map(|e| pkey(&e.market)).collect();
    let chain = match market_states(r, &keys) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("oracle: rpc: {e}");
            return;
        }
    };
    let (operator, relayer) = (key(&s.operator).pubkey(), key(&s.relayer).pubkey());

    // 3. Unresolved markets first: the lock and the outcome are what the clock waits on.
    //    `owed`: some round's open or close is due and has not come yet.
    let hourly_prices = std::cell::OnceCell::new();
    let mut owed = false;
    for (e, m) in active.iter().zip(&chain) {
        let Some(m) = m.as_ref().filter(|m| m.phase == 0) else { continue };
        match e.round_secs {
            Some(_) => owed |= round_tick(cfg, lp, &s, e, m, t, obs.get(e.asset()).copied(), candle_obs.get(e.asset()), source),
            None => hourly_resolve(cfg, e, m, t, hourly_prices.get_or_init(usd_prices)),
        }
    }

    // 4. Resolved, reveal window open: the house's winning seeds (again, if the reveal
    //    right after resolving failed) and this machine's own winners.
    for (e, m) in active.iter().zip(&chain) {
        let Some(m) = m.as_ref().filter(|m| m.phase == 1 && t < m.reveal_end_ts()) else { continue };
        let mine = s.tickets.iter().any(|tk| tk.market == e.market && tk.side == m.outcome && is_mine(&s, tk));
        if mine && !lp.revealed.contains(&e.market) && act(cfg, "reveal", &["reveal", "--market", &e.market]).is_some() {
            lp.revealed.insert(e.market.clone());
        }
    }

    // 5. Reveal window over: claim, then sweep once every revealed winner is paid.
    //    A market seen swept keeps its last numbers and is never read again.
    //    A claim, a sweep, a new round and its seeds run in the background, one at a time
    //    (`start`): each is a transaction or two, and a lock or an end must not wait for it.
    //    None is started while a price is owed. After a claim or a sweep the lane's next
    //    turn goes to step 6 first: ended rounds queue up faster than the lane clears
    //    them, and a market somebody asked for must not wait behind that queue.
    if !owed && lp.cleaned {
        open_rounds(r, cfg, lp, &s, &demand, now(), &operator, &relayer);
    }
    for (e, m) in active.iter().zip(&chain) {
        if owed {
            break;
        }
        let Some(m) = m else { continue };
        if m.phase == 2 {
            if !cfg.dry {
                with_state(|s| {
                    if let Some(x) = s.markets.iter_mut().find(|x| x.market == e.market) {
                        x.fin = Some(Final {
                            close_ts: m.close_ts,
                            resolve_deadline_ts: m.resolve_deadline_ts,
                            reveal_end_ts: m.reveal_end_ts(),
                            ticket_amount: m.ticket_amount,
                            pot: m.pot,
                            sealed_count: m.sealed_count,
                            outcome: m.outcome,
                            winners: m.winners,
                            share: m.share,
                        });
                    }
                });
            }
            continue;
        }
        if m.phase != 1 || t < m.reveal_end_ts() {
            continue;
        }
        let unpaid = s.tickets.iter().any(|tk| tk.market == e.market && tk.side == m.outcome && tk.claim_sig.is_none() && is_mine(&s, tk));
        if unpaid && lane_free(cfg, lp) && lp.may_try("claim", &e.market, 3) {
            // A round's seeds are paid back into the account the seeds are drawn from;
            // an hourly market's local tickets to a fresh wallet each, as before.
            let to = relayer.to_string();
            let mut args = vec!["claim", "--market", e.market.as_str()];
            if e.round_secs.is_some() {
                args.extend(["--to", to.as_str()]);
            }
            start(cfg, lp, "claim", &args, serde_json::Value::Null);
            continue; // the count of paid winners is about to change: sweep on a fresh read
        }
        if m.claimed == m.winners && lane_free(cfg, lp) && lp.may_try("sweep", &e.market, 5) {
            start(cfg, lp, "sweep", &["sweep", "--market", &e.market], serde_json::json!({"event": "sweep", "market": e.market}));
        }
    }

    // 6. Open what the schedule lacks. The steps above can take a while (each is a
    //    transaction or two), and twenty seconds to bet are counted from now, not from
    //    when this tick began.
    if !owed {
        open_rounds(r, cfg, lp, &s, &demand, now(), &operator, &relayer);
    }

    if t - lp.balances_at >= 60 {
        lp.balances_at = t;
        let sol = |k: &Pubkey| r.client.get_balance(k).map(|l| format!("{} SOL", l as f64 / 1e9)).unwrap_or_else(|_| "?".into());
        eprintln!("oracle {t}: operator {operator} holds {}, relayer {relayer} holds {}", sol(&operator), sol(&relayer));
    }
}

/// One unresolved round: take its open, or sign its outcome, when the price says so.
/// True while the round is still owed a price that may come any second (`reading_owed`).
/// On demand, and for any lock the price history cannot date, the round settles
/// strictly: see `round_step`. A round on candles settles by `candle_step`, on the
/// candles this tick read (`candles`: when, and the closed ones).
#[allow(clippy::too_many_arguments)]
fn round_tick(cfg: &RoundCfg, lp: &mut Loop, s: &State, e: &MarketEntry, m: &MarketState, t: i64, obs: Option<Obs>, candles: Option<&(i64, Vec<Candle>)>, source: &str) -> bool {
    let lock = m.close_ts;
    let end = e.end_ts.unwrap_or(lock);
    let strict = cfg.on_demand.is_some() || lock.rem_euclid(HISTORY_STEP_SECS) != 0;
    let (step, source) = if on_candles(e) {
        let (read_at, list) = candles.map_or((t, &[][..]), |(at, list)| (*at, list.as_slice()));
        (candle_step(lock, end, m.resolve_deadline_ts, e.price_open, read_at, list), BINANCE_1S)
    } else {
        (round_step(lock, end, m.resolve_deadline_ts, e.price_open, t, obs, strict.then_some(OBSERVE_WITHIN_SECS)), source)
    };
    let set_open = |usd: f64, ts: i64, source: &str| {
        if !cfg.dry {
            with_state(|s| {
                if let Some(x) = s.markets.iter_mut().find(|x| x.market == e.market) {
                    x.price_open = Some(usd);
                    x.open_obs_ts = Some(ts);
                }
            });
        }
        note(cfg, serde_json::json!({
            "event": "lock", "asset": e.asset(), "market": e.market, "lock_ts": lock, "end_ts": end,
            "price_open": usd, "open_obs_ts": ts, "source": source, "observed_ts": t,
        }));
    };
    match step {
        Step::Wait => return reading_owed(lock, end, e.price_open, t),
        Step::Void => {}
        Step::Missed => {
            if lp.missed.insert(e.market.clone()) {
                note(cfg, serde_json::json!({
                    "event": "missed", "asset": e.asset(), "market": e.market, "lock_ts": lock, "end_ts": end,
                    "moment": if e.price_open.is_none() { "lock" } else { "end" }, "observed_ts": t,
                    "then": "stays unresolved: void after its deadline, tickets refund",
                }));
            }
        }
        Step::Lock { usd, ts } => set_open(usd, ts, source),
        Step::Backfill => {
            if lp.backfill_at.get(&e.market).is_some_and(|at| t - at < 30) {
                return false;
            }
            lp.backfill_at.insert(e.market.clone(), t);
            match history_points(e.asset(), lock - 600, lock + 600).map(|(points, _)| nearest(&points, lock, BACKFILL_MAX_GAP_SECS)) {
                Ok(Some((usd, ts))) => {
                    log_price(cfg, e.asset(), usd, ts, "coingecko-history");
                    set_open(usd, ts, "coingecko-history");
                }
                Ok(None) => eprintln!("oracle: no price on record near the lock of {}: it voids unless one appears", e.market),
                Err(err) => eprintln!("oracle: price history for {}: {err}", e.market),
            }
        }
        Step::Resolve { yes, usd, ts } => {
            let outcome = if yes { "yes" } else { "no" };
            let args = ["resolve", "--market", &e.market, "--outcome", outcome, "--price-close", &usd.to_string(), "--close-obs-ts", &ts.to_string()];
            // A resolve that failed is tried again on the next tick, before anything that can wait.
            let Some(tx) = act(cfg, "resolve", &args) else { return !cfg.dry && reading_owed(lock, end, e.price_open, t) };
            note(cfg, serde_json::json!({
                "event": "resolve", "asset": e.asset(), "market": e.market, "question": e.question, "lock_ts": lock, "end_ts": end,
                "price_open": e.price_open, "open_obs_ts": e.open_obs_ts, "price_close": usd, "close_obs_ts": ts,
                "source": source, "observed_ts": t, "outcome": outcome, "resolve_sig": tx,
            }));
            // The reveal window is short: the house's winning seeds open at once.
            let mine = s.tickets.iter().any(|tk| tk.market == e.market && tk.side == yes as u8 && is_mine(s, tk));
            if mine && act(cfg, "reveal", &["reveal", "--market", &e.market]).is_some() {
                lp.revealed.insert(e.market.clone());
            }
        }
    }
    false
}

/// An hourly threshold market past its close, resolved as before rounds: YES only
/// if the two-decimal spot is above P.
#[allow(clippy::type_complexity)]
fn hourly_resolve(cfg: &RoundCfg, e: &MarketEntry, m: &MarketState, t: i64, prices: &Result<(Vec<(&'static str, f64)>, &'static str), String>) {
    if t > m.resolve_deadline_ts {
        return;
    }
    let spot = prices.as_ref().ok().and_then(|(px, source)| px.iter().find(|(a, _)| *a == e.asset()).map(|(_, p)| (*p, *source)));
    let (Some(p), Some((close, source))) = (e.price_open, spot) else {
        eprintln!("oracle: no price for {}, retrying", e.market);
        return;
    };
    let outcome = if close > p { "yes" } else { "no" };
    if let Some(tx) = act(cfg, "resolve", &["resolve", "--market", &e.market, "--outcome", outcome, "--price-close", &close.to_string()]) {
        note(cfg, serde_json::json!({
            "event": "resolve", "asset": e.asset(), "market": e.market, "question": e.question, "price_open": p, "price_close": close,
            "source": source, "close_ts": m.close_ts, "observed_ts": t, "outcome": outcome, "resolve_sig": tx,
        }));
    }
}

/// The house's tickets on both sides of a round, unless the relayer (who pays their
/// rent) is low. Counts as a try either way, so a low relayer never stalls the loop.
fn seed_round(r: &Rpc, cfg: &RoundCfg, lp: &mut Loop, market: &str, asset: &str, relayer: &Pubkey) {
    if !lp.may_try("seed", market, 3) {
        return;
    }
    match r.client.get_balance(relayer) {
        Ok(lamports) if lamports < SEED_MIN_RELAYER_LAMPORTS => {
            if lp.said.insert(format!("skip_seed:{market}")) {
                note(cfg, serde_json::json!({"event": "skip_seed", "asset": asset, "market": market, "reason": "relayer low on SOL", "relayer_lamports": lamports}));
            }
        }
        Ok(_) => start(
            cfg,
            lp,
            "seed",
            &["seed", "--market", market, "--n", &cfg.seed.to_string()],
            serde_json::json!({"event": "seed", "asset": asset, "market": market, "seed_per_side": cfg.seed}),
        ),
        Err(e) => eprintln!("oracle: relayer balance: {e}"),
    }
}

/// The rounds that should have a market at `t` and have none, soonest lock first: for
/// every asset at every length, the fixed grid's next two or, on demand, what
/// `demand_locks` says for that pair's own chain while its own stamp in `demand` is
/// fresh. A round of another length never holds a pair's place (the 120 s rounds made
/// before the tiers just settle). The lock an idle pair picked is kept in `starts`
/// until its market exists, so a second try asks for the same market, not for one
/// five seconds later.
fn wanted_rounds(cfg: &RoundCfg, starts: &mut HashMap<(&'static str, i64), i64>, markets: &[MarketEntry], demand: &HashMap<String, i64>, t: i64) -> Vec<(i64, &'static str, Tier)> {
    let mut out = vec![];
    for asset in cfg.assets.iter().copied() {
        for x in cfg.tiers.iter().copied() {
            if tier_source(x.secs).is_some() && !has_candles(asset) {
                continue;
            }
            let mine = |e: &&MarketEntry| e.round_secs == Some(x.secs) && e.asset() == asset;
            let locks = match cfg.on_demand {
                None => locks_to_open(t, x.secs),
                Some(window) => {
                    let rounds: Vec<(i64, i64)> = markets.iter().filter(mine).filter_map(|e| Some((e.close_ts?, e.end()?))).collect();
                    let rounds: Vec<(i64, i64)> = held_until(&rounds, x.gap).into_iter().filter(|(_, end)| *end > t).collect();
                    let asked = demand.get(&pair_key(asset, Some(x.secs))).is_some_and(|at| t - at <= window);
                    let key = (asset, x.secs);
                    let start = starts.get(&key).copied().filter(|lock| lock - t >= ROUND_MIN_OPEN_SECS).unwrap_or_else(|| up_to_step(t + x.warmup, DEMAND_STEP_SECS));
                    let locks = demand_locks(t, asked, x.warmup, start, &rounds, x.ahead);
                    if locks.contains(&start) && !rounds.iter().any(|(lock, _)| *lock == start) {
                        starts.insert(key, start);
                    } else {
                        starts.remove(&key);
                    }
                    locks
                }
            };
            out.extend(locks.into_iter().filter(|lock| !markets.iter().filter(mine).any(|e| e.close_ts == Some(*lock))).map(|lock| (lock, asset, x)));
        }
    }
    out.sort_by_key(|(lock, _, _)| *lock);
    out
}

/// Opens what the schedule lacks, one step at a time and in the background (`start`):
/// first the seeds an open round still misses, then the nearest lock time with no
/// market yet, of whichever pair. A new market's seeds follow on the next tick.
#[allow(clippy::too_many_arguments)]
fn open_rounds(r: &Rpc, cfg: &RoundCfg, lp: &mut Loop, s: &State, demand: &HashMap<String, i64>, t: i64, operator: &Pubkey, relayer: &Pubkey) {
    if !lane_free(cfg, lp) {
        return;
    }
    let ours = |e: &&MarketEntry| cfg.tiers.iter().any(|x| e.round_secs == Some(x.secs)) && cfg.assets.iter().any(|a| *a == e.asset());
    if cfg.seed > 0 {
        let unseeded = s
            .markets
            .iter()
            .filter(ours)
            .filter(|e| e.seeds.is_none() && e.close_ts.is_some_and(|lock| lock - t >= ROUND_MIN_OPEN_SECS) && lp.tried("seed", &e.market) < 3)
            .min_by_key(|e| e.close_ts);
        if let Some(e) = unseeded {
            seed_round(r, cfg, lp, &e.market, e.asset(), relayer);
            if !cfg.dry {
                return;
            }
        }
    }
    let operator_lamports = std::cell::OnceCell::new();
    for (lock, asset, x) in wanted_rounds(cfg, &mut lp.start_locks, &s.markets, demand, t) {
        let lamports = match operator_lamports.get_or_init(|| r.client.get_balance(operator)) {
            Ok(l) => *l,
            Err(e) => {
                eprintln!("oracle: operator balance: {e}");
                return;
            }
        };
        if lamports < ORACLE_MIN_OPERATOR_LAMPORTS {
            if lp.said.insert(format!("skip_create:{asset}:{}:{lock}", x.secs)) {
                note(cfg, serde_json::json!({"event": "skip_create", "asset": asset, "round_secs": x.secs, "lock_ts": lock, "reason": "operator low on SOL", "operator_lamports": lamports}));
            }
            continue;
        }
        let end = lock + x.secs;
        let q = round_question(asset, lock, end);
        let (at, deadline, window, secs) = (lock.to_string(), (x.secs + ROUND_DEADLINE_SECS).to_string(), cfg.reveal.to_string(), x.secs.to_string());
        let mut args = vec!["create", "--question", &q, "--close-at", &at, "--deadline-secs", &deadline, "--window-secs", &window, "--round", &secs, "--asset", asset];
        if let Some(source) = tier_source(x.secs) {
            args.extend(["--source", source]);
        }
        let event = serde_json::json!({
            "event": "create", "asset": asset, "question": q, "lock_ts": lock, "end_ts": end,
            "round_secs": x.secs, "reveal_secs": cfg.reveal, "source": tier_source(x.secs), "opened_ts": t,
        });
        start(cfg, lp, "create", &args, event);
        if !cfg.dry {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 00:00:00 UTC on Dec 8, 2026: a multiple of 300.
    const H: i64 = 1_796_688_000;

    fn cg(usd: f64, ts: i64) -> Option<Obs> {
        Some(Obs { usd, ts, primary: true })
    }
    fn binance(usd: f64, fetched: i64) -> Option<Obs> {
        Some(Obs { usd, ts: fetched, primary: false })
    }
    fn entry(round: Option<i64>, close: Option<i64>) -> MarketEntry {
        MarketEntry {
            market: "m".into(),
            market_id: 1,
            question: "q".into(),
            resolve_sig: None,
            close_ts: close,
            oracle: round.is_none(),
            price_open: None,
            price_close: None,
            asset: None,
            round_secs: round,
            end_ts: round.zip(close).map(|(r, c)| c + r),
            open_obs_ts: None,
            close_obs_ts: None,
            seeds: None,
            reveal_secs: round.map(|_| 75),
            source: None,
            fin: None,
        }
    }
    fn fin() -> Final {
        Final { close_ts: H, resolve_deadline_ts: H + 1200, reveal_end_ts: H + 400, ticket_amount: 980_300, pot: 1_960_600, sealed_count: 2, outcome: 1, winners: 1, share: 1_960_600 }
    }

    #[test]
    fn utc_labels() {
        assert_eq!(utc_label(0), "Jan 1, 1970 00:00");
        // 1796686142 = 20:29:02 BRT on Dec 7, 2026 (market 3's close) = 23:29:02 UTC
        assert_eq!(utc_label(1_796_686_142), "Dec 7, 2026 23:29");
        assert_eq!(H % 300, 0);
        assert_eq!(utc_label(H), "Dec 8, 2026 00:00");
    }

    #[test]
    fn two_locks_ahead_and_twenty_seconds_to_bet() {
        // a lock that is now is not ahead
        assert_eq!(next_locks(H, 300), [H + 300, H + 600]);
        assert_eq!(next_locks(H + 1, 300), [H + 300, H + 600]);
        assert_eq!(next_locks(H + 299, 300), [H + 300, H + 600]);
        assert_eq!(next_locks(H + 59, 60), [H + 60, H + 120]);
        assert_eq!(locks_to_open(H + 100, 300), vec![H + 300, H + 600]);
        // exactly 20 s to the lock: still opened; 19 s: only the one after
        assert_eq!(locks_to_open(H + 280, 300), vec![H + 300, H + 600]);
        assert_eq!(locks_to_open(H + 281, 300), vec![H + 600]);
    }

    #[test]
    fn question_names_the_end_then_the_lock() {
        assert_eq!(round_question("SOL", H + 300, H + 600), "Will SOL/USD be higher at 00:10 UTC than at 00:05 UTC on Dec 8, 2026?");
        // across midnight the date is the end's
        assert_eq!(round_question("BTC", H - 300, H), "Will BTC/USD be higher at 00:00 UTC than at 23:55 UTC on Dec 8, 2026?");
    }

    #[test]
    fn stages() {
        let (lock, deadline, reveal_end) = (H, H + 1200, H + 400);
        assert_eq!(stage(0, lock - 1, lock, deadline, i64::MAX), "open");
        assert_eq!(stage(0, lock, lock, deadline, i64::MAX), "live");
        // the resolver may still answer at the deadline itself
        assert_eq!(stage(0, deadline, lock, deadline, i64::MAX), "live");
        assert_eq!(stage(0, deadline + 1, lock, deadline, i64::MAX), "void");
        assert_eq!(stage(1, reveal_end - 1, lock, deadline, reveal_end), "opening");
        assert_eq!(stage(1, reveal_end, lock, deadline, reveal_end), "settled");
        assert_eq!(stage(2, lock, lock, deadline, reveal_end), "settled");
    }

    #[test]
    fn open_is_the_first_reading_dated_at_or_after_the_lock() {
        let (lock, end, deadline) = (H, H + 300, H + 1200);
        let step = |now, obs| round_step(lock, end, deadline, None, now, obs, None);
        // before the lock nothing is taken, however fresh
        assert_eq!(step(lock - 1, cg(60.0, lock - 1)), Step::Wait);
        // after the lock, a reading last updated before it is not the open
        assert_eq!(step(lock + 3, cg(60.0, lock - 10)), Step::Wait);
        assert_eq!(step(lock + 3, None), Step::Wait);
        // dated exactly at the lock, or after it: that is the open, with its own time
        assert_eq!(step(lock + 3, cg(60.5, lock)), Step::Lock { usd: 60.5, ts: lock });
        assert_eq!(step(lock + 40, cg(60.7, lock + 38)), Step::Lock { usd: 60.7, ts: lock + 38 });
    }

    #[test]
    fn close_is_the_first_reading_dated_at_or_after_the_end_and_a_tie_is_no() {
        let (lock, end, deadline) = (H, H + 300, H + 1200);
        let step = |now, obs| round_step(lock, end, deadline, Some(60.0), now, obs, None);
        assert_eq!(step(end - 1, cg(61.0, end - 1)), Step::Wait);
        // the round is over but the freshest reading is from before its end
        assert_eq!(step(end + 2, cg(61.0, end - 10)), Step::Wait);
        assert_eq!(step(end + 9, cg(60.01, end + 1)), Step::Resolve { yes: true, usd: 60.01, ts: end + 1 });
        assert_eq!(step(end + 9, cg(59.99, end)), Step::Resolve { yes: false, usd: 59.99, ts: end });
        assert_eq!(step(end + 9, cg(60.0, end + 4)), Step::Resolve { yes: false, usd: 60.0, ts: end + 4 });
        // the deadline itself still resolves
        assert_eq!(step(deadline, cg(61.0, deadline - 2)), Step::Resolve { yes: true, usd: 61.0, ts: deadline - 2 });
    }

    #[test]
    fn a_stand_in_price_waits_a_minute_past_the_boundary() {
        let (lock, end, deadline) = (H, H + 300, H + 1200);
        assert_eq!(round_step(lock, end, deadline, None, lock + 59, binance(60.0, lock + 59), None), Step::Wait);
        assert_eq!(round_step(lock, end, deadline, None, lock + 60, binance(60.0, lock + 60), None), Step::Lock { usd: 60.0, ts: lock + 60 });
        assert_eq!(round_step(lock, end, deadline, Some(60.0), end + 59, binance(61.0, end + 59), None), Step::Wait);
        assert_eq!(round_step(lock, end, deadline, Some(60.0), end + 60, binance(61.0, end + 60), None), Step::Resolve { yes: true, usd: 61.0, ts: end + 60 });
    }

    #[test]
    fn a_missed_lock_is_backfilled_and_a_missed_deadline_voids() {
        let (lock, end, deadline) = (H, H + 300, H + 1200);
        // no open by the end: the live price is not the open any more
        assert_eq!(round_step(lock, end, deadline, None, end, cg(60.0, end - 5), None), Step::Backfill);
        assert_eq!(round_step(lock, end, deadline, None, end + 500, cg(60.0, end + 499), None), Step::Backfill);
        assert_eq!(round_step(lock, end, deadline, None, deadline + 1, cg(60.0, deadline), None), Step::Void);
        assert_eq!(round_step(lock, end, deadline, Some(60.0), deadline + 1, cg(61.0, deadline), None), Step::Void);
    }

    #[test]
    fn nearest_history_point() {
        let points = [(H - 300, 1.0), (H, 2.0), (H + 300, 3.0)];
        assert_eq!(nearest(&points, H, 150), Some((2.0, H)));
        assert_eq!(nearest(&points, H + 149, 150), Some((2.0, H)));
        assert_eq!(nearest(&points, H + 151, 150), Some((3.0, H + 300)));
        assert_eq!(nearest(&points[..1], H, 150), None);
        assert_eq!(nearest(&[], H, 150), None);
    }

    #[test]
    fn what_the_loop_and_the_listing_still_look_at() {
        let round = entry(Some(300), Some(H));
        assert!(!oracle_active(&round, H - 1));
        assert!(oracle_active(&round, H));
        assert!(oracle_active(&round, H + 300 + ROUND_SETTLE_SECS));
        assert!(!oracle_active(&round, H + 300 + ROUND_SETTLE_SECS + 1));
        // by its own clock a round can change until its deadline plus its reveal window
        assert!(may_be_unfinished(&round, H + 300 + 900 + 75));
        assert!(!may_be_unfinished(&round, H + 300 + 900 + 76));
        let swept = MarketEntry { fin: Some(fin()), ..entry(Some(300), Some(H)) };
        assert!(!oracle_active(&swept, H + 10) && !may_be_unfinished(&swept, H + 10));
        let hourly = entry(None, Some(H));
        assert!(!oracle_active(&hourly, H - 1));
        assert!(oracle_active(&hourly, H + 47 * 3600));
        assert!(!oracle_active(&hourly, H + 48 * 3600));
        // a market made by hand, with no close on record, is never the oracle's
        assert!(!oracle_active(&MarketEntry { oracle: false, ..entry(None, None) }, H));
    }

    #[test]
    fn recent_keeps_n_finished_of_each_asset() {
        // newest first: (asset, finished)
        let items = vec![("SOL", false), ("SOL", true), ("BTC", true), ("SOL", true), ("SOL", true), ("BTC", false), ("BTC", true), ("BTC", true)];
        let kept = first_per_key(items, 2, |x| x.0.to_string(), |x| x.1);
        assert_eq!(kept, vec![("SOL", false), ("SOL", true), ("BTC", true), ("SOL", true), ("BTC", false), ("BTC", true)]);
    }

    #[test]
    fn the_public_view_of_a_round_and_of_an_hourly_market() {
        let mut e = MarketEntry { asset: Some("BTC".into()), seeds: Some(1), price_open: Some(47_871.22076639201), open_obs_ts: Some(H + 12), ..entry(Some(300), Some(H)) };
        let st = final_status(&e, &fin());
        let v = public_view(&st, &e, H + 500);
        assert_eq!((v["asset"].as_str(), v["round_secs"].as_i64(), v["lock_ts"].as_i64(), v["end_ts"].as_i64()), (Some("BTC"), Some(300), Some(H), Some(H + 300)));
        assert_eq!((v["stage"].as_str(), v["seed_per_side"].as_u64(), v["open_obs_ts"].as_i64()), (Some("settled"), Some(1), Some(H + 12)));
        assert!(v["close_obs_ts"].is_null() && v["price_close"].is_null());
        assert_eq!(v["price_open"].as_f64(), Some(47_871.22076639201));
        // every field the app already read is still there
        for k in ["market", "question", "phase", "close_ts", "resolve_deadline_ts", "reveal_end_ts", "ticket_amount", "pot", "sealed_count", "outcome", "resolve_sig", "winners", "share"] {
            assert!(v.get(k).is_some(), "{k}");
        }
        e = entry(None, Some(H));
        let v = public_view(&final_status(&e, &fin()), &e, H + 500);
        assert!(v["round_secs"].is_null());
        assert_eq!((v["asset"].as_str(), v["lock_ts"].as_i64(), v["end_ts"].as_i64(), v["seed_per_side"].as_u64()), (Some("SOL"), Some(H), Some(H), Some(0)));
    }

    #[test]
    fn hourly_entries_read_and_write_as_before() {
        let old = r#"{"market":"m","market_id":4,"question":"q","resolve_sig":null,"close_ts":1796680800,"oracle":true,"price_open":59.58,"price_close":59.32,"asset":"SOL"}"#;
        let e: MarketEntry = serde_json::from_str(old).unwrap();
        assert!(e.round_secs.is_none() && e.fin.is_none());
        assert_eq!(e.end(), Some(1_796_680_800));
        assert_eq!(serde_json::to_value(&e).unwrap(), serde_json::from_str::<serde_json::Value>(old).unwrap());
    }

    #[test]
    fn a_tick_that_panics_does_not_end_the_loop() {
        // what killed the hourly loop: an expect() on an RPC that could not be resolved
        let quiet = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let died = !survive(|| panic!("devnet only: cannot reach https://api.devnet.solana.com: dns error"));
        std::panic::set_hook(quiet);
        assert!(died);
        let mut ticks = 0;
        assert!(survive(|| ticks += 1));
        assert_eq!(ticks, 1);
    }

    #[test]
    fn a_market_found_on_chain_is_taken_over_only_if_it_is_the_one_asked_for() {
        let qh: [u8; 32] = Sha256::digest(round_question("SOL", H, H + 300).as_bytes()).into();
        let m = MarketState {
            authority: Pubkey::default(),
            pool: Pubkey::default(),
            mint: Pubkey::default(),
            treasury: Pubkey::default(),
            resolver: Pubkey::default(),
            market_id: 11,
            question_hash: qh,
            close_ts: H,
            resolve_deadline_ts: H + 1200,
            reveal_window_secs: 75,
            ticket_amount: 980_300,
            phase: 0,
            outcome: 0,
            sealed_count: 0,
            winners: 0,
            pot: 0,
            share: 0,
            resolved_ts: 0,
            claimed: 0,
        };
        assert!(same_market(&m, &qh, H, H + 1200, 75));
        assert!(!same_market(&m, &qh, H + 300, H + 1500, 75)); // the next round
        assert!(!same_market(&m, &qh, H, H + 1200, 600)); // another reveal window
        let other: [u8; 32] = Sha256::digest(round_question("BTC", H, H + 300).as_bytes()).into();
        assert!(!same_market(&m, &other, H, H + 1200, 75)); // another asset
    }

    #[test]
    fn a_price_line_keeps_every_digit() {
        let line = price_line("SOL", 59.32485501168002, H + 14, "coingecko");
        assert_eq!(line, r#"{"asset":"SOL","ts":1796688014,"usd":59.32485501168002,"src":"coingecko"}"#);
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["usd"].as_f64(), Some(59.32485501168002));
    }

    #[test]
    fn program_error_codes() {
        assert_eq!(program_error("Error processing Instruction 0: custom program error: 0x1770"), Some("0x1770"));
        assert_eq!(program_error("Transaction simulation failed: Error processing Instruction 0: custom program error: 0x1; 3 log messages"), Some("0x1"));
        assert_eq!(program_error("blockhash not found"), None);
    }

    #[test]
    fn a_seed_is_the_houses_and_a_keyed_ticket_signs_for_itself() {
        let house = HouseKey { sk: "aa".into(), vk: "bb".into(), key_hash: "cc".into() };
        let ticket = |sk: Option<&str>, kh: Option<&str>| TicketSecret {
            market: "m".into(),
            commitment: "c".into(),
            side: 1,
            salt: [0; 32],
            sk: sk.map(String::from),
            vk: sk.map(|_| "dd".into()),
            key_hash: kh.map(String::from),
            destination: None,
            payout: None,
            payout_keypair: None,
            claim_sig: None,
        };
        let with = State { house: Some(house), ..Default::default() };
        let without = State::default();
        let (seed, own, v1) = (ticket(None, Some("cc")), ticket(Some("ee"), Some("ff")), ticket(None, None));
        assert!(is_mine(&with, &seed) && is_mine(&with, &own) && !is_mine(&with, &v1));
        assert!(!is_mine(&without, &seed) && is_mine(&without, &own));
        // another house's seed (a different key hash) is not ours
        assert!(!is_mine(&with, &ticket(None, Some("zz"))));
        assert_eq!(ticket_keys(&with, &seed), (vec![0xaa], vec![0xbb]));
        assert_eq!(ticket_keys(&with, &own), (vec![0xee], vec![0xdd]));
    }
    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn question_carries_seconds_only_off_the_minute() {
        // on the minute: the text the fixed grid has always made
        assert_eq!(round_question("SOL", H + 300, H + 600), "Will SOL/USD be higher at 00:10 UTC than at 00:05 UTC on Dec 8, 2026?");
        assert_eq!(round_question("SOL", H + 60, H + 120), "Will SOL/USD be higher at 00:02 UTC than at 00:01 UTC on Dec 8, 2026?");
        // five seconds off: both times say so
        assert_eq!(round_question("SOL", H + 325, H + 625), "Will SOL/USD be higher at 00:10:25 UTC than at 00:05:25 UTC on Dec 8, 2026?");
        // one of the two off the minute is enough for both to carry seconds
        assert_eq!(round_question("ETH", H + 300, H + 390), "Will ETH/USD be higher at 00:06:30 UTC than at 00:05:00 UTC on Dec 8, 2026?");
        assert_eq!(round_question("BTC", H - 295, H + 5), "Will BTC/USD be higher at 00:00:05 UTC than at 23:55:05 UTC on Dec 8, 2026?");
    }

    #[test]
    fn a_warm_up_ends_on_a_five_second_mark() {
        assert_eq!(up_to_step(H + 75, 5), H + 75);
        assert_eq!(up_to_step(H + 76, 5), H + 80);
        assert_eq!(up_to_step(H + 79, 5), H + 80);
        assert_eq!(up_to_step(H + 80, 5), H + 80);
    }

    #[test]
    fn without_demand_no_round_is_opened() {
        let playing_and_open = [(H - 100, H + 200), (H + 200, H + 500)];
        assert_eq!(demand_locks(H, false, 75, H + 75, &[], 2), Vec::<i64>::new());
        assert_eq!(demand_locks(H, false, 75, H + 75, &playing_and_open, 2), Vec::<i64>::new());
    }

    #[test]
    fn an_idle_engine_opens_one_round_a_warm_up_away() {
        assert_eq!(demand_locks(H, true, 75, H + 75, &[], 2), vec![H + 75]);
        // the caller's pinned start is the one asked for again
        assert_eq!(demand_locks(H + 8, true, 75, H + 75, &[], 2), vec![H + 75]);
        // rounds that are over do not count (the caller passes none, but an end at `t` is over)
        assert_eq!(demand_locks(H, true, 75, H + 75, &[(H - 300, H)], 2), vec![H + 75]);
    }

    #[test]
    fn with_demand_two_rounds_are_kept_ahead_back_to_back() {
        let (a, b, c) = ((H + 75, H + 375), (H + 375, H + 675), (H + 675, H + 975));
        // one open: the next locks when it ends
        assert_eq!(demand_locks(H + 8, true, 75, H + 85, &[a], 2), vec![H + 75, H + 375]);
        // two open: nothing to add
        assert_eq!(demand_locks(H + 16, true, 75, H + 95, &[a, b], 2), vec![H + 75, H + 375]);
        // the first one locked: one playing, one open, so a third is due at the last end
        assert_eq!(demand_locks(H + 75, true, 75, H + 150, &[a, b], 2), vec![H + 375, H + 675]);
        assert_eq!(demand_locks(H + 100, true, 75, H + 175, &[a, b, c], 2), vec![H + 375, H + 675]);
        // several assets on the same times are one chain
        assert_eq!(demand_locks(H + 8, true, 75, H + 85, &[a, a, a], 2), vec![H + 75, H + 375]);
    }

    #[test]
    fn a_chain_left_with_only_a_playing_round_goes_on_or_starts_again() {
        let playing = (H + 75, H + 375);
        // 275 s left to play: the next round locks at its end, time enough to pick
        assert_eq!(demand_locks(H + 100, true, 75, H + 175, &[playing], 2), vec![H + 375]);
        // exactly a warm-up left: still back to back
        assert_eq!(demand_locks(H + 300, true, 75, H + 375, &[playing], 2), vec![H + 375]);
        // less than a warm-up left: a round locking at its end could not be picked in time
        assert_eq!(demand_locks(H + 320, true, 75, H + 395, &[playing], 2), vec![H + 395]);
        // and once that one exists the chain is back to back again, from the latest end
        assert_eq!(demand_locks(H + 328, true, 75, H + 405, &[playing, (H + 395, H + 695)], 2), vec![H + 395, H + 695]);
    }

    #[test]
    fn a_lock_less_than_twenty_seconds_away_is_not_asked_for() {
        // the open round locks in 5 s: another asset is not given a market there any more
        assert_eq!(demand_locks(H + 70, true, 75, H + 145, &[(H + 75, H + 375)], 2), vec![H + 375]);
        assert_eq!(demand_locks(H, true, 75, H + 19, &[], 2), Vec::<i64>::new());
        assert_eq!(demand_locks(H, true, 75, H + 20, &[], 2), vec![H + 20]);
    }

    #[test]
    fn a_gap_puts_the_next_lock_after_the_finish_of_the_round_before() {
        const H: i64 = 1_796_700_000;
        let a = (H + 60, H + 180);
        let b = (H + 240, H + 360);
        // no gap: back to back, as before
        assert_eq!(demand_locks(H + 8, true, 60, H + 70, &held_until(&[a], 0), 2), vec![H + 60, H + 180]);
        // a minute between a finish and the next start
        assert_eq!(demand_locks(H + 8, true, 60, H + 70, &held_until(&[a], 60), 2), vec![H + 60, H + 240]);
        assert_eq!(demand_locks(H + 100, true, 60, H + 160, &held_until(&[a, b], 60), 2), vec![H + 240, H + 420]);
        // the round before ended ten seconds ago: the next is still the one a minute after its end
        assert_eq!(demand_locks(H + 190, true, 60, H + 250, &held_until(&[a, b], 60), 2), vec![H + 240, H + 420]);
        // only a round inside its gap is left and its slot is too near to pick: the chain starts over
        assert_eq!(demand_locks(H + 190, true, 60, H + 250, &held_until(&[a], 60), 2), vec![H + 250]);
    }

    #[test]
    fn strict_rounds_take_only_a_reading_dated_soon_after_the_moment() {
        let (lock, end, deadline) = (H + 325, H + 625, H + 1525);
        let open = |now, obs| round_step(lock, end, deadline, None, now, obs, Some(OBSERVE_WITHIN_SECS));
        let close = |now, obs| round_step(lock, end, deadline, Some(60.0), now, obs, Some(OBSERVE_WITHIN_SECS));
        assert_eq!(open(lock - 1, cg(60.0, lock - 1)), Step::Wait);
        // a reading dated before the lock is not the open, and is no reason to give up
        assert_eq!(open(lock + 10, cg(60.0, lock - 3)), Step::Wait);
        assert_eq!(open(lock + 20, cg(60.0, lock + 17)), Step::Lock { usd: 60.0, ts: lock + 17 });
        assert_eq!(open(lock + 95, cg(60.0, lock + 90)), Step::Lock { usd: 60.0, ts: lock + 90 });
        // the source's first date at or after the lock is already too far from it
        assert_eq!(open(lock + 95, cg(60.0, lock + 91)), Step::Missed);
        // nothing at all: waited for 90 s and 30 s more for a reading to show up
        assert_eq!(open(lock + 120, None), Step::Wait);
        assert_eq!(open(lock + 121, None), Step::Missed);
        assert_eq!(open(lock + 121, cg(60.0, lock - 3)), Step::Missed);
        // a stand-in still waits its minute, and cannot by itself say the moment was missed
        assert_eq!(open(lock + 59, binance(60.0, lock + 59)), Step::Wait);
        assert_eq!(open(lock + 60, binance(60.0, lock + 60)), Step::Lock { usd: 60.0, ts: lock + 60 });
        assert_eq!(open(lock + 95, binance(60.0, lock + 95)), Step::Wait);
        // no open by the end: never taken from history
        assert_eq!(open(end, cg(60.0, end - 5)), Step::Missed);
        assert_eq!(close(end - 1, cg(61.0, end - 1)), Step::Wait);
        assert_eq!(close(end + 20, cg(61.0, end + 17)), Step::Resolve { yes: true, usd: 61.0, ts: end + 17 });
        assert_eq!(close(end + 20, cg(60.0, end + 17)), Step::Resolve { yes: false, usd: 60.0, ts: end + 17 });
        assert_eq!(close(end + 95, cg(61.0, end + 91)), Step::Missed);
        assert_eq!(close(end + 121, None), Step::Missed);
        assert_eq!(close(deadline + 1, cg(61.0, deadline)), Step::Void);
    }

    #[test]
    fn the_grid_settles_as_before_however_late_the_reading() {
        let (lock, end, deadline) = (H, H + 300, H + 1200);
        // the same late readings that a strict round gives up on
        assert_eq!(round_step(lock, end, deadline, None, lock + 95, cg(60.0, lock + 91), None), Step::Lock { usd: 60.0, ts: lock + 91 });
        assert_eq!(round_step(lock, end, deadline, None, lock + 121, None, None), Step::Wait);
        assert_eq!(round_step(lock, end, deadline, Some(60.0), end + 400, cg(61.0, end + 391), None), Step::Resolve { yes: true, usd: 61.0, ts: end + 391 });
    }

    #[test]
    fn on_demand_the_price_is_read_only_while_a_round_can_use_it() {
        let none = HashSet::new();
        let round = entry(Some(300), Some(H + 75));
        // the fixed grid reads it every tick, markets or not
        assert!(wants_price(false, &none, &[], H));
        assert!(!wants_price(true, &none, &[], H));
        // open, playing, and waiting for its close
        assert!(wants_price(true, &none, &[round.clone()], H));
        assert!(wants_price(true, &none, &[round.clone()], H + 200));
        assert!(wants_price(true, &none, &[round.clone()], H + 375 + 120));
        // past the point where a strict round can still be resolved
        assert!(!wants_price(true, &none, &[round.clone()], H + 375 + 121));
        // resolved, finished, or given up on
        let resolved = MarketEntry { resolve_sig: Some("sig".into()), ..round.clone() };
        let finished = MarketEntry { fin: Some(fin()), ..round.clone() };
        assert!(!wants_price(true, &none, &[resolved, finished], H + 200));
        assert!(!wants_price(true, &HashSet::from(["m".to_string()]), &[round.clone()], H + 200));
        // an hourly market made before rounds, near its close
        assert!(wants_price(true, &none, &[entry(None, Some(H + 75))], H));
    }

    #[test]
    fn a_round_is_owed_its_reading_first_for_ninety_seconds() {
        let (lock, end) = (H + 75, H + 375);
        assert!(!reading_owed(lock, end, None, lock - 1));
        assert!(reading_owed(lock, end, None, lock));
        assert!(reading_owed(lock, end, None, lock + 89));
        assert!(!reading_owed(lock, end, None, lock + 90));
        // with its open in hand, nothing is owed until the end
        assert!(!reading_owed(lock, end, Some(60.0), lock + 5));
        assert!(!reading_owed(lock, end, Some(60.0), end - 1));
        assert!(reading_owed(lock, end, Some(60.0), end));
        assert!(reading_owed(lock, end, Some(60.0), end + 89));
        assert!(!reading_owed(lock, end, Some(60.0), end + 90));
        // a round shorter than that is never owed past its own length
        assert!(reading_owed(lock, lock + 30, None, lock + 29));
        assert!(!reading_owed(lock, lock + 30, None, lock + 30));
    }

    #[test]
    fn the_grid_is_the_default_and_the_new_flags_are_read() {
        let live = RoundCfg::from_args(&args("oracle --round 300 --reveal 75 --assets SOL --seed 1"));
        assert_eq!((live.round, live.reveal, live.seed, live.tick, live.on_demand, live.warmup, live.dry), (300, 75, 1, 5, None, 75, false));
        assert_eq!(live.assets, vec!["SOL"]);
        let new = RoundCfg::from_args(&args("oracle --round 300 --reveal 40 --assets SOL --seed 1 --on-demand 120 --warmup 60 --tick 8 --dry-run"));
        assert_eq!((new.round, new.reveal, new.tick, new.on_demand, new.warmup, new.dry), (300, 40, 8, Some(120), 60, true));
    }

    #[test]
    fn the_status_file_says_how_the_engine_runs() {
        let grid = RoundCfg::from_args(&args("oracle"));
        assert_eq!(
            status_json(&grid, H),
            serde_json::json!({"round_secs": 300, "tiers": [300], "assets": ["SOL"], "default_secs": 300, "on_demand": false, "demand_secs": null, "warmup_secs": 75, "tick_secs": 5, "ts": H})
        );
        let waiting = RoundCfg::from_args(&args("oracle --on-demand 120 --tick 8"));
        assert_eq!(
            status_json(&waiting, H + 9),
            serde_json::json!({"round_secs": 300, "tiers": [300], "assets": ["SOL"], "default_secs": 300, "on_demand": true, "demand_secs": 120, "warmup_secs": 75, "tick_secs": 8, "ts": H + 9})
        );
    }

    #[test]
    fn a_slow_rpc_call_says_so() {
        assert_eq!(slow_line("getAccountInfo", Duration::from_millis(2000)), None);
        assert_eq!(slow_line("getAccountInfo", Duration::from_millis(10_740)).as_deref(), Some("slow rpc: getAccountInfo took 10.7 s"));
    }

    #[test]
    fn the_timed_transport_changes_no_answer() {
        // the Solana client's own mock: any balance is 50 lamports; "fails" answers null
        let r = timed_client(AsyncRpcClient::new_mock("succeeds".into()));
        assert_eq!(r.get_balance(&Pubkey::new_unique()).unwrap(), 50);
        assert_eq!(r.url(), AsyncRpcClient::new_mock("succeeds".into()).url());
        assert_eq!(r.commitment(), CommitmentConfig::confirmed());
        assert!(timed_client(AsyncRpcClient::new_mock("fails".into())).get_balance(&Pubkey::new_unique()).is_err());
    }

    /// Needs the network, so it is not run by default: `cargo test --bin vsm -- --ignored`.
    /// Read-only calls to the RPC through the client every subcommand uses.
    #[test]
    #[ignore]
    fn live_reads_go_through_the_timed_transport() {
        let r = rpc_at(std::env::var("VINELAND_RPC").unwrap_or_else(|_| "https://api.devnet.solana.com".into()));
        r.refuse_mainnet().expect("an answer that it is not mainnet");
        r.client.get_latest_blockhash().expect("a blockhash");
        assert!(r.account(&mk::MARKET_ID).expect("a read").is_some(), "the market program is deployed");
        // 32 random bytes: an address nobody has an account at
        assert!(r.account(&Pubkey::new_from_array(rand_bytes())).expect("a read").is_none());
    }

    #[test]
    fn a_cluster_stamp_stands_for_five_minutes_and_one_url() {
        let (url, other) = ("https://api.devnet.solana.com", "https://devnet.example/?api-key=k");
        let stamp = cluster_stamp(url, H);
        assert!(!stamp.contains("devnet"), "the URL itself is not written down");
        assert!(cluster_stamp_holds(&stamp, url, H));
        assert!(cluster_stamp_holds(&stamp, url, H + 299));
        assert!(!cluster_stamp_holds(&stamp, url, H + 300));
        assert!(!cluster_stamp_holds(&stamp, url, H - 1), "a stamp from the future is no stamp");
        assert!(!cluster_stamp_holds(&stamp, other, H));
        assert!(!cluster_stamp_holds("", url, H));
        assert!(!cluster_stamp_holds("{}", url, H));
        // a URL that names mainnet is never waved through, stamp or not
        let mainnet = "https://api.mainnet-beta.solana.com";
        assert!(!cluster_stamp_holds(&cluster_stamp(mainnet, H), mainnet, H));
    }

    #[test]
    fn a_larger_pool_gets_a_larger_grant_and_the_first_one_keeps_its_own() {
        assert_eq!((play_grant_to(980_300), play_approve(980_300), play_min_allowance(980_300)), (20_000_000, 1_000_000_000, 100_000_000));
        // a hundred-dollar ticket: ten thousand play dollars, a million approved, two thousand kept approved
        assert_eq!((play_grant_to(100_000_000), play_approve(100_000_000), play_min_allowance(100_000_000)), (10_000_000_000, 1_000_000_000_000, 2_000_000_000));
    }

    #[test]
    fn a_wallet_that_cannot_pay_is_told_why() {
        let acct = |balance, allowance| PlayAccount { token_account: Pubkey::default(), exists: true, balance, allowance };
        assert_eq!(why_not(&acct(980_300, 980_300), 980_300), None);
        assert_eq!(why_not(&acct(5_000_000, 980_299), 980_300).map(|w| w.0), Some("approve"));
        assert_eq!(why_not(&acct(980_299, 5_000_000), 980_300).map(|w| w.0), Some("funds"));
        assert_eq!(why_not(&acct(0, 0), 980_300).map(|w| w.0), Some("approve"));
    }

    #[test]
    fn an_account_that_exists_is_the_system_programs_error_zero() {
        // what a second ticket under one commitment fails with (the program's `init`)
        assert_eq!(program_error("RPC response error -32002: Transaction simulation failed: Error processing Instruction 0: custom program error: 0x0; 9 log messages:"), Some("0x0"));
    }

    // ---- duration tiers ------------------------------------------------------------

    fn tiers_cfg() -> RoundCfg {
        RoundCfg::from_args(&args("oracle --rounds 10,60,300,3600 --reveal 40 --assets SOL,BTC,ETH --seed 1 --on-demand 60 --tick 8"))
    }
    fn round_of(asset: &str, secs: i64, lock: i64) -> MarketEntry {
        MarketEntry { market: format!("{asset}-{secs}-{lock}"), asset: Some(asset.into()), source: tier_source(secs).map(String::from), ..entry(Some(secs), Some(lock)) }
    }

    #[test]
    fn every_round_length_has_its_own_rhythm() {
        let cfg = tiers_cfg();
        assert_eq!(
            cfg.tiers,
            vec![
                Tier { secs: 10, warmup: 25, gap: 20, ahead: 2 },
                Tier { secs: 60, warmup: 40, gap: 30, ahead: 2 },
                Tier { secs: 300, warmup: 60, gap: 60, ahead: 1 },
                Tier { secs: 3600, warmup: 120, gap: 300, ahead: 1 },
            ]
        );
        // a minute is what a page that names no length gets
        assert_eq!((cfg.round, cfg.warmup), (60, 40));
        assert_eq!(status_json(&cfg, H)["tiers"], serde_json::json!([10, 60, 300, 3600]));
        assert_eq!(status_json(&cfg, H)["assets"], serde_json::json!(["SOL", "BTC", "ETH"]));
        assert_eq!((status_json(&cfg, H)["default_secs"].as_i64(), status_json(&cfg, H)["round_secs"].as_i64()), (Some(60), Some(60)));
        // --round N is a list of one, with the rhythm its flags say, as before
        let one = RoundCfg::from_args(&args("oracle --round 120 --reveal 40 --on-demand 60 --warmup 60 --gap 60"));
        assert_eq!(one.tiers, vec![Tier { secs: 120, warmup: 60, gap: 60, ahead: 2 }]);
        assert_eq!((one.round, status_json(&one, H)["tiers"].clone()), (120, serde_json::json!([120])));
        // under five minutes a round settles on the 1-second candles
        assert_eq!((tier_source(10), tier_source(60), tier_source(299), tier_source(300), tier_source(3600)), (Some("binance-1s"), Some("binance-1s"), Some("binance-1s"), None, None));
    }

    #[test]
    fn a_pair_gets_rounds_only_while_its_own_stamp_is_fresh() {
        let cfg = tiers_cfg();
        let mut starts = HashMap::new();
        // nobody anywhere
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[], &HashMap::new(), H), vec![]);
        // a player on BTC at 10 s, and one who left SOL at a minute 61 s ago
        let demand = HashMap::from([("BTC:10".to_string(), H - 3), ("SOL:60".to_string(), H - 61)]);
        let ten = cfg.tiers[0];
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[], &demand, H), vec![(H + 25, "BTC", ten)]);
        // the lock it picked is kept for a second try
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[], &demand, H + 4), vec![(H + 25, "BTC", ten)]);
        // made: the next one locks 20 s after that one ends, and no third while two are ahead
        let a = round_of("BTC", 10, H + 25);
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[a.clone()], &demand, H + 6), vec![(H + 55, "BTC", ten)]);
        let b = round_of("BTC", 10, H + 55);
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[a.clone(), b.clone()], &demand, H + 8), vec![]);
        // the first locked: the one after the second
        let fresh = HashMap::from([("BTC:10".to_string(), H + 24)]);
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[a.clone(), b.clone()], &fresh, H + 26), vec![(H + 85, "BTC", ten)]);
        // a round of BTC at another length, or of another asset at 10 s, holds no place in this chain
        let others = [round_of("BTC", 120, H + 25), round_of("ETH", 10, H + 25)];
        assert_eq!(wanted_rounds(&cfg, &mut HashMap::new(), &others, &demand, H), vec![(H + 25, "BTC", ten)]);
    }

    #[test]
    fn a_long_tail_token_settles_on_coingecko_only() {
        let cfg = RoundCfg::from_args(&args("oracle --rounds 10,60,300,3600 --reveal 40 --assets SOL,BONK,WIF,JUP --seed 1 --on-demand 60 --tick 8"));
        assert_eq!(cfg.assets, vec!["SOL", "BONK", "WIF", "JUP"]);
        let (five_min, hour) = (cfg.tiers[2], cfg.tiers[3]);
        // asked at every length, BONK gets only the rounds CoinGecko settles
        let demand = HashMap::from([("BONK:10".to_string(), H), ("BONK:60".to_string(), H), ("BONK:300".to_string(), H), ("BONK:3600".to_string(), H)]);
        assert_eq!(wanted_rounds(&cfg, &mut HashMap::new(), &[], &demand, H), vec![(H + 60, "BONK", five_min), (H + 120, "BONK", hour)]);
        // and no candle feed is read for it, even while someone asks a 10 s round of it
        let ten = HashMap::from([("BONK:10".to_string(), H), ("SOL:10".to_string(), H)]);
        assert_eq!(candle_assets(&cfg, &[], &HashSet::new(), &ten, H), vec!["SOL"]);
        assert!(has_candles("SOL") && !has_candles("BONK") && !has_candles("wif") && !has_candles("JUP"));
    }

    #[test]
    fn each_pair_has_its_own_chain_and_long_rounds_keep_one_open() {
        let cfg = tiers_cfg();
        let (ten, five_min, hour) = (cfg.tiers[0], cfg.tiers[2], cfg.tiers[3]);
        let demand = HashMap::from([("SOL:10".to_string(), H), ("SOL:300".to_string(), H), ("ETH:3600".to_string(), H)]);
        let mut starts = HashMap::new();
        // soonest lock first, whichever the pair
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[], &demand, H), vec![(H + 25, "SOL", ten), (H + 60, "SOL", five_min), (H + 120, "ETH", hour)]);
        // five minutes and longer: one open at a time, the next one only once this one locked
        let a = round_of("SOL", 300, H + 60);
        let only = HashMap::from([("SOL:300".to_string(), H + 50)]);
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[a.clone()], &only, H + 50), vec![]);
        let playing = HashMap::from([("SOL:300".to_string(), H + 61)]);
        assert_eq!(wanted_rounds(&cfg, &mut starts, &[a.clone()], &playing, H + 61), vec![(H + 60 + 300 + 60, "SOL", five_min)]);
    }

    #[test]
    fn a_ten_second_round_names_its_seconds() {
        assert_eq!(round_question("SOL", H + 325, H + 335), "Will SOL/USD be higher at 00:05:35 UTC than at 00:05:25 UTC on Dec 8, 2026?");
        assert_eq!(round_question("BTC", H + 300, H + 310), "Will BTC/USD be higher at 00:05:10 UTC than at 00:05:00 UTC on Dec 8, 2026?");
        // a minute on the minute reads as before
        assert_eq!(round_question("ETH", H + 300, H + 360), "Will ETH/USD be higher at 00:06 UTC than at 00:05 UTC on Dec 8, 2026?");
    }

    #[test]
    fn a_klines_answer_gives_every_candle_but_the_one_still_trading() {
        let rows = serde_json::json!([
            [1796726664000i64, "47399.58000000", "47399.58000000", "47395.59000000", "47395.59000000", "0.60800000", 1796726664999i64],
            [1796726665000i64, "47395.59000000", "47395.60000000", "47395.59000000", "47395.60000000", "0.00000000", 1796726665999i64],
            [1796726666000i64, "47395.60000000", "47397.00000000", "47395.60000000", "47396.10000000", "0.10000000", 1796726666999i64],
        ]);
        assert_eq!(closed_candles(&rows), vec![(1_796_726_664, 47_395.59), (1_796_726_665, 47_395.6)]);
        assert_eq!(closed_candles(&serde_json::json!([])), vec![]);
        assert_eq!(closed_candles(&serde_json::json!({"code": -1121, "msg": "Invalid symbol."})), vec![]);
    }

    #[test]
    fn a_candle_round_starts_on_the_lock_second_and_finishes_on_the_end_second() {
        let (lock, end, deadline) = (H + 25, H + 35, H + 935);
        let c = [(lock - 1, 59.90), (lock, 59.91), (lock + 1, 59.95), (end - 1, 59.99), (end, 59.93), (end + 1, 59.80)];
        // before the lock, and until the lock second's candle is closed and in hand
        assert_eq!(candle_step(lock, end, deadline, None, lock - 1, &c), Step::Wait);
        assert_eq!(candle_step(lock, end, deadline, None, lock + 1, &c[..1]), Step::Wait);
        // the start is that candle's close, not a later one's
        assert_eq!(candle_step(lock, end, deadline, None, lock + 2, &c), Step::Lock { usd: 59.91, ts: lock });
        // playing
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end - 1, &c), Step::Wait);
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 1, &c[..4]), Step::Wait);
        // the finish is the end second's close: above the start is Up, below is Down
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 2, &c), Step::Resolve { yes: true, usd: 59.93, ts: end });
        assert_eq!(candle_step(lock, end, deadline, Some(59.95), end + 2, &c), Step::Resolve { yes: false, usd: 59.93, ts: end });
        // a tick that was held up past the end still takes the start first
        assert_eq!(candle_step(lock, end, deadline, None, end + 3, &c), Step::Lock { usd: 59.91, ts: lock });
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), deadline + 1, &c), Step::Void);
    }

    #[test]
    fn a_level_finish_walks_forward_ten_seconds_and_is_down_if_still_level() {
        let (lock, end, deadline) = (H + 25, H + 35, H + 935);
        let level = |n: i64| (0..=n).map(|k| (end + k, 59.91)).collect::<Vec<Candle>>();
        // level at the end second, the next candle not closed yet
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 1, &level(0)), Step::Wait);
        // the first second it differs decides, with its own time on record
        let mut moved = level(3);
        moved.push((end + 4, 59.92));
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 5, &moved), Step::Resolve { yes: true, usd: 59.92, ts: end + 4 });
        moved[4].1 = 59.90;
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 5, &moved), Step::Resolve { yes: false, usd: 59.90, ts: end + 4 });
        // nine seconds level: one more to wait for; ten: Down
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 10, &level(9)), Step::Wait);
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 11, &level(10)), Step::Resolve { yes: false, usd: 59.91, ts: end + 10 });
        // a move after the tenth second is not looked at
        let mut late = level(10);
        late.push((end + 11, 60.5));
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 12, &late), Step::Resolve { yes: false, usd: 59.91, ts: end + 10 });
    }

    #[test]
    fn a_candle_not_in_hand_within_thirty_seconds_is_missed() {
        let (lock, end, deadline) = (H + 40, H + 100, H + 1000);
        let c = [(lock, 59.91), (end, 59.93)];
        // the start
        assert_eq!(candle_step(lock, end, deadline, None, lock + 30, &c), Step::Lock { usd: 59.91, ts: lock });
        assert_eq!(candle_step(lock, end, deadline, None, lock + 31, &c), Step::Missed);
        assert_eq!(candle_step(lock, end, deadline, None, lock + 30, &[]), Step::Wait);
        assert_eq!(candle_step(lock, end, deadline, None, lock + 31, &[]), Step::Missed);
        // the finish
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 30, &c), Step::Resolve { yes: true, usd: 59.93, ts: end });
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 31, &c), Step::Missed);
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 31, &[]), Step::Missed);
        // a second the source never made a candle for is waited on, then missed: nothing stands in
        let gap = [(end - 1, 59.5), (end + 1, 59.99)];
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 3, &gap), Step::Wait);
        assert_eq!(candle_step(lock, end, deadline, Some(59.91), end + 31, &gap), Step::Missed);
    }

    #[test]
    fn candles_are_read_only_for_assets_with_a_round_or_a_player_on_them() {
        let cfg = tiers_cfg();
        let none = HashSet::new();
        assert_eq!(candle_assets(&cfg, &[], &none, &HashMap::new(), H), Vec::<&str>::new());
        // a player waiting for a 10 s or a 1 min round; one on a 5 min round reads none
        let demand = HashMap::from([("BTC:10".to_string(), H - 5), ("ETH:60".to_string(), H - 60), ("SOL:300".to_string(), H)]);
        assert_eq!(candle_assets(&cfg, &[], &none, &demand, H), vec!["BTC", "ETH"]);
        assert_eq!(candle_assets(&cfg, &[], &none, &demand, H + 1), vec!["BTC"]);
        // a round on candles: open, playing, and until its finish can no longer be read
        let r = round_of("SOL", 10, H + 25);
        assert_eq!(candle_assets(&cfg, &[r.clone()], &none, &HashMap::new(), H), vec!["SOL"]);
        assert_eq!(candle_assets(&cfg, &[r.clone()], &none, &HashMap::new(), H + 35 + 40), vec!["SOL"]);
        assert_eq!(candle_assets(&cfg, &[r.clone()], &none, &HashMap::new(), H + 35 + 41), Vec::<&str>::new());
        let resolved = MarketEntry { resolve_sig: Some("sig".into()), ..r.clone() };
        assert_eq!(candle_assets(&cfg, &[resolved], &none, &HashMap::new(), H + 30), Vec::<&str>::new());
        assert_eq!(candle_assets(&cfg, &[r.clone()], &HashSet::from([r.market.clone()]), &HashMap::new(), H + 30), Vec::<&str>::new());
        // a 5 min round, and a 120 s round made before the tiers (no source): CoinGecko's
        let old = MarketEntry { asset: Some("SOL".into()), ..entry(Some(120), Some(H + 25)) };
        assert_eq!(candle_assets(&cfg, &[round_of("SOL", 300, H + 25), old.clone()], &none, &HashMap::new(), H + 30), Vec::<&str>::new());
        // and CoinGecko is asked for those, never for a round on candles
        assert!(wants_price(true, &none, &[old], H + 30));
        assert!(!wants_price(true, &none, &[r.clone()], H + 30));
    }

    #[test]
    fn a_candle_read_starts_at_the_moment_a_round_waits_for() {
        let none = HashSet::new();
        // nothing due: where the feed stopped, a minute back at first
        assert_eq!(candles_from("SOL", &[], &none, None, H), H - 60);
        assert_eq!(candles_from("SOL", &[], &none, Some(H - 3), H), H - 2);
        assert_eq!(candles_from("SOL", &[], &none, Some(H - 900), H), H - 60);
        // a lock that went by with no start on record, a finish that is due
        let r = round_of("SOL", 10, H + 25);
        assert_eq!(candles_from("SOL", &[r.clone()], &none, Some(H + 33), H + 34), H + 25);
        let playing = MarketEntry { price_open: Some(59.9), ..r.clone() };
        assert_eq!(candles_from("SOL", &[playing.clone()], &none, Some(H + 33), H + 34), H + 34);
        assert_eq!(candles_from("SOL", &[playing.clone()], &none, Some(H + 40), H + 41), H + 35);
        // another asset's round is another read
        assert_eq!(candles_from("BTC", &[playing], &none, Some(H + 40), H + 41), H + 41);
    }

    #[test]
    fn the_list_keeps_n_finished_of_each_asset_at_each_length() {
        // newest first: (asset, length, finished)
        let items = vec![("SOL", 10, true), ("SOL", 60, true), ("SOL", 10, true), ("SOL", 10, false), ("BTC", 10, true), ("SOL", 60, true)];
        let kept = first_per_key(items, 1, |x| pair_key(x.0, Some(x.1)), |x| x.2);
        assert_eq!(kept, vec![("SOL", 10, true), ("SOL", 60, true), ("SOL", 10, false), ("BTC", 10, true)]);
        assert_eq!((pair_key("BTC", Some(10)), pair_key("SOL", None)), ("BTC:10".to_string(), "SOL:0".to_string()));
    }

    #[test]
    fn a_round_says_what_it_settles_on_and_older_entries_read_as_before() {
        // a round made by the oracle before the tiers: no source, CoinGecko's rule
        let old = r#"{"market":"m","market_id":9,"question":"q","resolve_sig":null,"close_ts":1796727275,"oracle":false,"price_open":59.9,"price_close":null,"asset":"SOL","round_secs":120,"end_ts":1796727395,"open_obs_ts":1796727297,"seeds":1,"reveal_secs":40}"#;
        let e: MarketEntry = serde_json::from_str(old).unwrap();
        assert!(e.source.is_none() && !on_candles(&e));
        assert!(!serde_json::to_string(&e).unwrap().contains("source"));
        assert!(public_view(&final_status(&e, &fin()), &e, H)["source"].is_null());
        // a 10 s round
        let new = round_of("BTC", 10, H);
        assert!(on_candles(&new));
        let back: MarketEntry = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back.source.as_deref(), Some("binance-1s"));
        let v = public_view(&final_status(&new, &fin()), &new, H + 500);
        assert_eq!((v["source"].as_str(), v["round_secs"].as_i64(), v["asset"].as_str()), (Some("binance-1s"), Some(10), Some("BTC")));
    }
}
