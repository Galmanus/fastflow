//! `vsm-node`: the relay node for the sealed market (v2). It can be public (ngrok):
//! it never holds a bettor's side, salt or key, and it cannot redirect a payout,
//! because the program pays only to a destination the bettor's FN-DSA-512 key signed.
//!
//!   vsm-node [--bind 127.0.0.1:8788] [--dist ../app/dist] [--allow-origin *] [--max-queue 6] [--prices <file>]
//!            [--setups-per-hour 60] [--setups-per-client 5]
//!            --prices: the oracle's price readings (default: prices.jsonl in the state directory)
//!            --setups-per-hour, --setups-per-client: how many new wallets the relayer sets up (it pays
//!            for their token account) in any hour, in all and for one client address (the
//!            `cf-connecting-ip` header, when there is one). Past either: 429, code "busy".
//!
//!   GET  /api/health                      {ok, now, program, queue, unspent_notes, rounds}   now: this node's clock
//!        rounds: {tiers, assets, default_secs, round_secs, on_demand, demand_age, tick_age} from the oracle's
//!        rounds.json. tiers: the round lengths offered, in seconds; default_secs (and round_secs): the one a
//!        page gets when it names none. demand_age: seconds since a player's page last asked for the markets
//!        (null: never); tick_age: seconds since the oracle last ticked (null: no oracle has run here)
//!   GET  /api/markets[?active=1[&asset=A][&secs=N]]   the markets still running and the 12 last finished of each
//!        (asset, round_secs) pair (cached 2 s). Each says its `round_secs` and, when it settles on Binance's
//!        1-second candles and not on CoinGecko, `source`: "binance-1s".
//!        active=1 (a player's page, never a monitor): counted as demand for `vsm oracle --on-demand`, for the
//!        pair (asset, secs) alone: SOL and the default length where it names none (demand.json). A length
//!        that is not offered, or an unknown asset: 400.
//!   GET  /api/market/:pk                  one market, public view
//!   GET  /api/market/:pk/tickets          its tickets, newest first; `house` marks the house's seeds (cached 4 s)
//!   POST /api/market/:pk/bet              {commitment, mode, owner} -> {job, position}
//!        mode "fast" (default): one transaction paid from `owner`'s own token account, which the
//!        relayer moves as the delegate the wallet approved. Refusals carry a code: "wallet" (no
//!        owner), "owner" (not an address), "locked", "approve", "funds". mode "max": the STARK path,
//!        FIFO, one at a time, paid from the pool.
//!   GET  /api/jobs/:id                    {stage, landed, total, position, error, code, signature, slow}
//!        slow: the last thing on this bet's way that took over 2 s (an RPC call and how long), or null
//!   POST /api/play/start                  {owner} -> {ready, tx?, token_account, balance, allowance, grant: {mint, approve}}
//!        what the wallet still needs to play; `tx` (base64, signed by the relayer) only when the
//!        wallet has an approval to sign
//!   POST /api/play/transfer               {owner, to, amount} -> {tx, token_account, to_account, amount, balance, creates_account}
//!        the owner's play dollars to another wallet: a transaction for the owner to sign (the relayer pays)
//!   POST /api/play/submit                 {tx} -> {signature, balance, allowance}   only a transaction issued above
//!   GET  /api/play/balance?owner=         {token_account, exists, balance, allowance, ready}   (cached 5 s)
//!   GET  /api/price?asset=                {asset, usd, ts, source}: the oracle's last reading when fresh
//!   GET  /api/price/history?asset=&from=&to=   {asset, points, source}: the oracle's readings in range
//!   GET  /api/tickets/:c?market=<pk>      {state, key_hash}
//!   POST /api/destination                 {owner} -> {destination}   the owner's token account of the pool mint
//!   POST /api/tickets/:c/reveal           {market, side, salt, key_hash} -> {tx}
//!   POST /api/tickets/:c/claim            {market, destination, vk, sig} -> {tx}
//!   POST /api/tickets/:c/refund           {market, side, salt, key_hash, destination, vk, sig} -> {tx}
//!   POST /api/tickets/:c/autocollect      {market, round, ciphertext} -> {ok}   a payout bundle
//!        timelock-encrypted (drand quicknet, tlock) to the moment the market is decided;
//!        bot/autocollect.mjs opens it then, reveals a winner and claims. Nobody can open it before.
//!   GET  /api/tickets/:c/autocollect      {state: none|waiting|revealed|paid|lost|failed, ...}
//!
//! Every action runs the `vsm` binary next to this one, so the app and the CLI
//! drive the exact same code path, and `vsm` refuses a relay the program would
//! refuse before it spends a fee. Job stages and landed counts are the lines
//! `vsm bet --progress-json` prints from the real staged-verification loop.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_sdk::pubkey::Pubkey;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Method, Request, Response, Server};

/// One sealed bet took 16:26:39 -> 16:38:13 on devnet (07/12): ~11.5 min. A bet
/// must seal before its market closes, so a queue slot is budgeted at 13 min.
const BET_SECS: i64 = 13 * 60;
const MAX_BODY: usize = 24 * 1024;
/// A payout bundle (vk + Falcon signature + reveal secrets) armored by tlock is ~6 KiB.
const MAX_CIPHERTEXT: usize = 16 * 1024;
/// A fast bet needs a few seconds to land before the round locks.
const LOCK_GUARD_SECS: i64 = 4;
/// How long a `play/start` transaction may come back signed.
const ISSUED_TTL: Duration = Duration::from_secs(180);
/// The oracle's last reading answers /api/price while it is this fresh.
const PRICE_FRESH_SECS: i64 = 120;
const MARKETS_KEY: &str = "markets";
/// How long a ticket list and a wallet's play balance are reused. A bet, an approval
/// or a payout through this node drops what it changed at once.
const TICKETS_TTL: Duration = Duration::from_secs(4);
const PLAY_TTL: Duration = Duration::from_secs(5);
/// A player's page is written to the `demand` file at most this often.
const DEMAND_WRITE_SECS: i64 = 3;
/// The caps on new-wallet setups count the last hour.
const SETUP_WINDOW_SECS: i64 = 3600;
/// On the way of a bet, anything slower than this is said in the job (`slow`).
const SLOW_SECS: f64 = 2.0;
/// What `vsm` writes on stderr for an RPC call over two seconds.
const SLOW_RPC: &str = "slow rpc: ";
/// How old a cached reply may be and still stand in for one that is late or failed.
const STALE: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
struct Job {
    market: String,
    commitment: String,
    stage: String,
    landed: usize,
    total: usize,
    error: Option<String>,
    /// The one transaction of a fast bet, once it landed.
    signature: Option<String>,
    fast: bool,
    /// The wallet whose token account pays a fast bet.
    owner: Option<String>,
    /// Why a bet was refused, when `vsm` said: locked | approve | funds | failed.
    code: Option<String>,
    /// What a ticket costs, read by this node just before a wallet bet: `vsm bet` is
    /// handed it and reads nothing again before it sends.
    ticket: Option<u64>,
    /// The last thing on this bet's way that took over two seconds.
    slow: Option<String>,
}

#[derive(Default)]
struct Node {
    vsm: PathBuf,
    dist: Option<PathBuf>,
    origin: String,
    max_queue: usize,
    jobs: Mutex<HashMap<String, Job>>,
    queue: Mutex<VecDeque<String>>,
    wake: Condvar,
    /// Read-only views (markets, ticket lists, balances, upstream prices), keyed by request.
    cache: Mutex<HashMap<String, (Instant, Value)>>,
    /// One refresh per cache key at a time.
    gates: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The keys being refreshed right now, and whether each was dropped meanwhile.
    refreshing: Mutex<HashMap<String, bool>>,
    /// sha256 of the message of every `play/start` or `play/transfer` transaction still
    /// waiting for its wallet: (when, owner, whether it makes a token account).
    issued: Mutex<HashMap<String, (Instant, String, bool)>>,
    prices: Mutex<PriceLog>,
    /// When a player's page last asked for the markets (unix seconds; 0: never).
    demand: AtomicI64,
    /// When that was last written to `demand_file`.
    demand_saved: AtomicI64,
    /// The file `vsm oracle --on-demand` reads; None: kept in memory only.
    demand_file: Option<PathBuf>,
    /// Per pair ("BTC:10"): when a page last asked for its rounds, and when that was
    /// last written to `pairs_file`.
    pairs: Mutex<HashMap<String, (i64, i64)>>,
    /// demand.json, the pairs `vsm oracle --on-demand` opens rounds for; None: memory only.
    pairs_file: Option<PathBuf>,
    /// The new-wallet setups the relayer paid for in the last hour: (when, client address).
    setups: Mutex<Vec<(i64, Option<String>)>>,
    setups_per_hour: usize,
    setups_per_client: usize,
}

type Reply = (u16, Value);

fn vsm(node: &Node, args: &[&str]) -> Result<String, String> {
    let out = Command::new(&node.vsm).args(args).output().map_err(|e| format!("run vsm: {e}"))?;
    let err = String::from_utf8_lossy(&out.stderr);
    // An RPC call that took over two seconds: said in this node's own log, by subcommand.
    for slow in err.lines().filter_map(slow_of) {
        eprintln!("vsm {}: {slow}", args.first().unwrap_or(&""));
    }
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(without_urls(err.lines().rev().find(|l| !l.trim().is_empty() && slow_of(l).is_none()).unwrap_or("vsm failed").trim()))
    }
}

/// "getAccountInfo took 10.7 s" out of `vsm`'s "slow rpc: getAccountInfo took 10.7 s".
fn slow_of(line: &str) -> Option<&str> {
    line.trim().strip_prefix(SLOW_RPC)
}

/// An error line with every URL taken out. What `vsm` says when it fails goes to the
/// browser, and an RPC error names the RPC URL, which may carry an API key.
fn without_urls(line: &str) -> String {
    line.split(' ').map(|w| if w.contains("://") { "(the RPC)" } else { w }).collect::<Vec<_>>().join(" ")
}

/// What the node answers when `vsm` or the RPC behind it failed. Not 502 or 504: Cloudflare
/// replaces those from an origin with its own HTML page, which carries no CORS headers, so
/// the browser reports "Failed to fetch" and the page never learns what went wrong.
const UPSTREAM_FAILED: u16 = 503;

fn vsm_json(node: &Node, args: &[&str]) -> Reply {
    match vsm(node, args) {
        Ok(out) => match serde_json::from_str::<Value>(&out) {
            Ok(v) => (200, v),
            Err(e) => (500, json!({"error": format!("vsm output: {e}")})),
        },
        Err(e) => (UPSTREAM_FAILED, json!({ "error": e })),
    }
}

/// A refused relay (bad signature, wrong window, ...) is the client's 409; the rest is ours.
fn vsm_tx(node: &Node, args: &[&str]) -> Reply {
    match vsm(node, args) {
        Ok(out) => (200, json!({"tx": out.lines().last().unwrap_or("").trim()})),
        Err(e) if e.contains("FAIL") || e.starts_with("run vsm") => (UPSTREAM_FAILED, json!({ "error": e })),
        Err(e) => (409, json!({ "error": e })),
    }
}

fn state_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap()).join(".vineland/devnet/sealed")
}

fn state() -> Value {
    std::fs::read(state_dir().join("state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

/// A base58 string that decodes to exactly 32 bytes.
fn is_pubkey(s: &str) -> bool {
    s.len() <= 44 && s.parse::<Pubkey>().is_ok()
}
fn is_hex(s: &str, bytes: usize) -> bool {
    s.len() == bytes * 2 && s.chars().all(|c| c.is_ascii_hexdigit())
}
/// 0 / 1, or "no" / "yes".
fn side_of(v: &Value) -> Option<&'static str> {
    match v {
        Value::Number(n) if n.as_u64() == Some(1) => Some("yes"),
        Value::Number(n) if n.as_u64() == Some(0) => Some("no"),
        Value::String(s) if s == "yes" || s == "1" => Some("yes"),
        Value::String(s) if s == "no" || s == "0" => Some("no"),
        _ => None,
    }
}
fn field<'a>(b: &'a Value, k: &str, ok: impl Fn(&str) -> bool) -> Result<&'a str, Reply> {
    b[k].as_str().filter(|s| ok(s)).ok_or_else(|| (400, json!({"error": format!("missing or malformed {k}")})))
}

fn markets(node: &Node) -> Reply {
    cached(node, MARKETS_KEY.into(), Duration::from_secs(2), || vsm_json(node, &["markets", "--recent", "12"]))
}

/// A player's page asked for the markets at `t`: remembered, and written for the
/// rounds oracle at most once every DEMAND_WRITE_SECS. True when the file was written.
fn stamp_demand(node: &Node, t: i64) -> bool {
    node.demand.fetch_max(t, Ordering::Relaxed);
    let Some(path) = &node.demand_file else { return false };
    let saved = node.demand_saved.load(Ordering::Relaxed);
    // one writer a turn: whoever moves `demand_saved` on
    if t - saved < DEMAND_WRITE_SECS || node.demand_saved.compare_exchange(saved, t, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return false;
    }
    let tmp = path.with_extension("tmp");
    match std::fs::write(&tmp, t.to_string()).and_then(|_| std::fs::rename(&tmp, path)) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("vsm-node: {}: {e}", path.display());
            false
        }
    }
}

/// A player's page asked for the rounds of one pair at `t`: remembered, and demand.json
/// ({"BTC:10": unix, ..}: the oracle opens a pair's rounds only while its stamp is fresh)
/// rewritten when this pair's stamp on file is DEMAND_WRITE_SECS old. A pair nobody
/// asked for in an hour is dropped. True when the file was written.
fn stamp_pair(node: &Node, asset: &str, secs: i64, t: i64) -> bool {
    let mut pairs = node.pairs.lock().unwrap();
    let pair = pairs.entry(format!("{asset}:{secs}")).or_insert((0, 0));
    pair.0 = pair.0.max(t);
    if t - pair.1 < DEMAND_WRITE_SECS {
        return false;
    }
    pair.1 = t;
    let Some(path) = &node.pairs_file else { return false };
    pairs.retain(|_, (seen, _)| t - *seen < 3600);
    let on_file: HashMap<&str, i64> = pairs.iter().map(|(pair, (seen, _))| (pair.as_str(), *seen)).collect();
    let tmp = path.with_extension("json.tmp");
    match std::fs::write(&tmp, serde_json::to_vec(&on_file).unwrap()).and_then(|_| std::fs::rename(&tmp, path)) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("vsm-node: {}: {e}", path.display());
            false
        }
    }
}

/// The oracle's own status file (None: no oracle has run here).
fn rounds_status() -> Option<Value> {
    std::fs::read(state_dir().join("rounds.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

/// The round lengths the engine offers and the one a page gets when it names none, as
/// its status file says. An oracle from before the tiers says one length; with no
/// oracle yet, the lengths the stack is started with.
fn engine_tiers(status: Option<&Value>) -> (Vec<i64>, i64) {
    let round = status.and_then(|s| s["round_secs"].as_i64());
    let tiers: Vec<i64> = status
        .and_then(|s| s["tiers"].as_array())
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .filter(|v: &Vec<i64>| !v.is_empty())
        .or(round.map(|r| vec![r]))
        .unwrap_or_else(|| vec![10, 60, 300, 3600]);
    (tiers, status.and_then(|s| s["default_secs"].as_i64()).or(round).unwrap_or(60))
}

/// The pair a page's `?active=1[&asset=A][&secs=N]` asks rounds for: SOL and the default
/// length where it names none. Err: the 400 to send, and nothing is stamped.
fn demand_pair(asset: Option<String>, secs: Option<String>, tiers: &[i64], default_secs: i64) -> Result<(String, i64), Reply> {
    let asset = asset_param(asset)?;
    match secs {
        None => Ok((asset, default_secs)),
        Some(n) => match n.parse::<i64>().ok().filter(|n| tiers.contains(n)) {
            Some(n) => Ok((asset, n)),
            None => Err((400, json!({"error": format!("secs must be one of {tiers:?}")}))),
        },
    }
}

/// What /api/health says about the rounds engine. `status` is the oracle's rounds.json
/// (None: no oracle has run here), `demand` when a player's page last asked (0: never).
/// `tiers`: the round lengths offered; `default_secs`: the one a page gets when it
/// names none (`round_secs` says the same); `assets`: what rounds are made on.
fn rounds_view(status: Option<&Value>, demand: i64, t: i64) -> Value {
    let age = |at: i64| (at > 0).then(|| (t - at).max(0));
    let offered = status.map(|s| engine_tiers(Some(s)));
    json!({
        "tiers": offered.as_ref().map(|(tiers, _)| tiers.clone()),
        // an oracle that names no assets predates the long tail: it ran the three majors
        "assets": status.map(|s| if s["assets"].is_array() { s["assets"].clone() } else { json!(&ASSETS[..3]) }),
        "default_secs": offered.as_ref().map(|(_, default_secs)| *default_secs),
        "round_secs": status.map(|s| s["round_secs"].clone()),
        "on_demand": status.is_some_and(|s| s["on_demand"] == true),
        "demand_age": age(demand),
        "tick_age": status.and_then(|s| s["ts"].as_i64()).and_then(age),
    })
}

/// Makes room for one more new-wallet setup at `t` under the hourly caps, and counts
/// it. False when either cap is reached: nothing is counted then.
fn reserve_setup(node: &Node, client: Option<&str>, t: i64) -> bool {
    let mut s = node.setups.lock().unwrap();
    if !setups_fit(node, &mut s, client, t) {
        return false;
    }
    s.push((t, client.map(String::from)));
    true
}

/// A setup counted by `reserve_setup` that the relayer did not pay for after all.
fn release_setup(node: &Node, client: Option<&str>, t: i64) {
    let mut s = node.setups.lock().unwrap();
    if let Some(i) = s.iter().position(|(at, who)| *at == t && who.as_deref() == client) {
        s.remove(i);
    }
}

fn setups_fit(node: &Node, s: &mut Vec<(i64, Option<String>)>, client: Option<&str>, t: i64) -> bool {
    s.retain(|(at, _)| t - at < SETUP_WINDOW_SECS);
    s.len() < node.setups_per_hour && client.is_none_or(|c| s.iter().filter(|(_, who)| who.as_deref() == Some(c)).count() < node.setups_per_client)
}

fn busy() -> Reply {
    refused(429, "busy", "Too many new wallets are being set up right now, try again in a little while.")
}

/// A successful reply for `key`, reused for `ttl`. One caller refreshes it at a
/// time; meanwhile the others get the last good reply if it is under a minute old
/// (a rate-limited RPC can hold a refresh for ten seconds, and a countdown page
/// polls every few), or wait for the new one. Errors are never cached; when a
/// refresh fails on our side, the last good reply stands in for up to a minute.
/// A reply read while its key was dropped (`forget`) is handed to its caller and not
/// kept: it may have left the chain before the change that dropped it.
/// Nothing that moves money trusts these: a bet reads the market and the wallet
/// itself, past this cache.
fn cached(node: &Node, key: String, ttl: Duration, f: impl FnOnce() -> Reply) -> Reply {
    let fresh = || node.cache.lock().unwrap().get(&key).filter(|(at, _)| at.elapsed() < ttl).map(|(_, v)| v.clone());
    if let Some(v) = fresh() {
        return (200, v);
    }
    let gate = {
        let mut gates = node.gates.lock().unwrap();
        if gates.len() > 4096 {
            gates.retain(|_, g| Arc::strong_count(g) > 1);
        }
        gates.entry(key.clone()).or_default().clone()
    };
    let _one = match gate.try_lock() {
        Ok(held) => held,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let last = node.cache.lock().unwrap().get(&key).filter(|(at, _)| at.elapsed() < STALE).map(|(_, v)| v.clone());
            if let Some(v) = last {
                return (200, v);
            }
            gate.lock().unwrap_or_else(|e| e.into_inner())
        }
    };
    if let Some(v) = fresh() {
        return (200, v);
    }
    node.refreshing.lock().unwrap().insert(key.clone(), false);
    let (code, v) = f();
    let mut c = node.cache.lock().unwrap();
    let dropped = node.refreshing.lock().unwrap().remove(&key).unwrap_or(true);
    if code == 200 {
        if !dropped {
            c.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(600));
            c.insert(key, (Instant::now(), v.clone()));
        }
        return (200, v);
    }
    match c.get(&key) {
        Some((at, last)) if code >= 500 && at.elapsed() < STALE => (200, last.clone()),
        _ => (code, v),
    }
}

/// The next request for a key `which` names reads it again, and so does the one after
/// a refresh that is under way now. Lock order: `cache` before `refreshing`.
fn drop_cached(node: &Node, which: impl Fn(&str) -> bool) {
    let mut c = node.cache.lock().unwrap();
    c.retain(|k, _| !which(k));
    node.refreshing.lock().unwrap().iter_mut().filter(|(k, _)| which(k)).for_each(|(_, dropped)| *dropped = true);
}

fn forget(node: &Node, key: &str) {
    drop_cached(node, |k| k == key);
}

/// The oracle's price readings (prices.jsonl: {asset, ts, usd, src} a line), read
/// a piece at a time: only what was appended since the last look, at most every 2 s.
#[derive(Default)]
struct PriceLog {
    /// prices.jsonl in the state directory, unless `--prices` names another file.
    path: Option<PathBuf>,
    offset: u64,
    /// The end of the file when it did not end a line (a write in progress).
    rest: Vec<u8>,
    looked: Option<Instant>,
    /// Per asset, by time: (ts, usd, src).
    readings: HashMap<String, Vec<(i64, f64, String)>>,
}

impl PriceLog {
    fn refresh(&mut self) {
        if self.looked.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.looked = Some(Instant::now());
        let path = self.path.clone().unwrap_or_else(|| state_dir().join("prices.jsonl"));
        let Ok(mut f) = std::fs::File::open(path) else { return };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.offset {
            // the file was replaced: start over
            *self = PriceLog { path: self.path.take(), looked: self.looked, ..Default::default() };
        }
        if len == self.offset || f.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let mut bytes = std::mem::take(&mut self.rest);
        if f.take(len - self.offset).read_to_end(&mut bytes).is_err() {
            self.rest = bytes;
            return;
        }
        self.offset = len;
        let complete = bytes.iter().rposition(|b| *b == b'\n').map(|i| i + 1).unwrap_or(0);
        self.rest = bytes.split_off(complete);
        for line in String::from_utf8_lossy(&bytes).lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let (Some(asset), Some(ts), Some(usd)) = (v["asset"].as_str(), v["ts"].as_i64(), v["usd"].as_f64()) else { continue };
            self.add(asset, ts, usd, v["src"].as_str().unwrap_or("oracle"));
        }
    }

    /// Readings mostly arrive in order; a backfilled one is put where its time says.
    fn add(&mut self, asset: &str, ts: i64, usd: f64, src: &str) {
        let v = self.readings.entry(asset.to_string()).or_default();
        let at = v.partition_point(|(t, _, _)| *t < ts);
        if v.get(at).is_some_and(|(t, _, _)| *t == ts) {
            v[at] = (ts, usd, src.to_string());
        } else {
            v.insert(at, (ts, usd, src.to_string()));
        }
        if v.len() > 6000 {
            v.drain(..1000);
        }
    }

    fn last(&self, asset: &str) -> Option<(i64, f64, String)> {
        self.readings.get(asset).and_then(|v| v.last().cloned())
    }

    fn range(&self, asset: &str, from: i64, to: i64) -> Vec<(i64, f64, String)> {
        let Some(v) = self.readings.get(asset).filter(|_| from <= to) else { return vec![] };
        v[v.partition_point(|(t, _, _)| *t < from)..v.partition_point(|(t, _, _)| *t <= to)].to_vec()
    }
}

const ASSETS: [&str; 6] = ["SOL", "BTC", "ETH", "BONK", "WIF", "JUP"];

/// `?asset=` (default SOL), upper-cased, or the 400 to send.
fn asset_param(a: Option<String>) -> Result<String, Reply> {
    let a = a.unwrap_or_else(|| "SOL".into()).to_ascii_uppercase();
    if ASSETS.contains(&a.as_str()) {
        Ok(a)
    } else {
        Err((400, json!({"error": "asset must be SOL, BTC, ETH, BONK, WIF or JUP"})))
    }
}

fn price(node: &Node, asset: Option<String>) -> Reply {
    let a = match asset_param(asset) {
        Ok(a) => a,
        Err(r) => return r,
    };
    // The oracle's own last reading while it is fresh, so the page shows the price the
    // rounds settle on; the upstream source otherwise.
    let own = {
        let mut log = node.prices.lock().unwrap();
        log.refresh();
        log.last(&a)
    };
    if let Some((ts, usd, src)) = own.filter(|(ts, _, _)| now() - ts < PRICE_FRESH_SECS) {
        return (200, json!({"asset": a, "usd": usd, "ts": ts, "source": src}));
    }
    cached(node, format!("price:{a}"), Duration::from_secs(15), || vsm_json(node, &["price", "--asset", &a]))
}

fn price_history(node: &Node, asset: Option<String>, from: Option<String>, to: Option<String>) -> Reply {
    let a = match asset_param(asset) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let (Some(from), Some(to)) = (from.and_then(|f| f.parse::<i64>().ok()), to.and_then(|t| t.parse::<i64>().ok())) else {
        return (400, json!({"error": "?from=<unix>&to=<unix> required"}));
    };
    if from <= 0 || from >= to || to - from > 7200 {
        return (400, json!({"error": "need 0 < from < to and a window of at most 7200 s"}));
    }
    // The oracle's readings whenever it has any in the range.
    let own = {
        let mut log = node.prices.lock().unwrap();
        log.refresh();
        log.range(&a, from, to)
    };
    if let Some((_, _, src)) = own.last() {
        let points: Vec<(i64, f64)> = own.iter().map(|(ts, usd, _)| (*ts, *usd)).collect();
        return (200, json!({"asset": a, "points": points, "source": src}));
    }
    cached(node, format!("hist:{a}:{}:{}", from / 60, to / 60), Duration::from_secs(60), || {
        vsm_json(node, &["price-history", "--asset", &a, "--from", &from.to_string(), "--to", &to.to_string()])
    })
}

fn refused(status: u16, code: &str, error: &str) -> Reply {
    (status, json!({"error": error, "code": code}))
}

fn queue_bet(node: &Arc<Node>, pk: &str, body: &Value) -> Reply {
    let c = match field(body, "commitment", |s| is_hex(s, 32)) {
        Ok(c) => c.to_lowercase(),
        Err(r) => return r,
    };
    // "fast" (default): one transaction from the bettor's own wallet, starts now.
    // "max": the STARK path, queued, paid from the pool.
    let fast = match body["mode"].as_str() {
        None | Some("fast") => true,
        Some("max") => false,
        Some(_) => return (400, json!({"error": "mode must be \"fast\" or \"max\""})),
    };
    let owner = match (&body["owner"], fast) {
        (_, false) => None,
        (Value::Null, true) => return refused(400, "wallet", "Connect a wallet to play"),
        (Value::String(o), true) if is_pubkey(o) => Some(o.clone()),
        (_, true) => return refused(400, "owner", "That wallet address is not valid"),
    };
    // The market and, for a wallet bet, the wallet's play account: read side by side,
    // so the bettor waits for one round trip, not two. `vsm bet` does not read them again.
    let reading = Instant::now();
    let ((code, m), wallet) = std::thread::scope(|sc| {
        let wallet = owner.as_ref().map(|o| sc.spawn(move || vsm_json(node, &["play-balance", "--owner", o])));
        let market = vsm_json(node, &["status", "--market", pk, "--json", "--public"]);
        (market, wallet.map(|h| h.join().unwrap_or((500, json!({"error": "balance check failed"})))))
    });
    let read_secs = reading.elapsed().as_secs_f64();
    let slow = (read_secs > SLOW_SECS).then(|| format!("the reads before the bet took {read_secs:.1} s"));
    if let Some(slow) = &slow {
        eprintln!("bet {c}: {slow}");
    }
    if code != 200 {
        return (code, m);
    }
    let close_ts = m["close_ts"].as_i64().unwrap_or(0);
    if let (Some(owner), Some((code, w))) = (owner, wallet) {
        if m["phase"] != "open" || now() + LOCK_GUARD_SECS > close_ts {
            return (409, json!({"error": "This round just locked", "code": "locked", "close_ts": close_ts}));
        }
        if code != 200 {
            return (code, w);
        }
        // The program checks all of this again when the transaction runs; said here so the
        // page knows at once and nothing is sent that would be refused.
        let ticket = m["ticket_amount"].as_u64().unwrap_or(u64::MAX);
        if w["allowance"].as_u64().unwrap_or(0) < ticket {
            return refused(409, "approve", "Approve play in your wallet to bet");
        }
        if w["balance"].as_u64().unwrap_or(0) < ticket {
            return refused(409, "funds", "You are out of play dollars");
        }
        let mut jobs = node.jobs.lock().unwrap();
        if jobs.values().any(|j| j.commitment == c && j.error.is_none()) {
            return (409, json!({"error": "this commitment is already placed"}));
        }
        let id = format!("{:016x}", rand_u64());
        let ticket = m["ticket_amount"].as_u64();
        jobs.insert(id.clone(), Job { market: pk.into(), commitment: c, stage: "opening".into(), fast: true, owner: Some(owner), ticket, slow, ..Default::default() });
        drop(jobs);
        let (n, job) = (node.clone(), id.clone());
        std::thread::spawn(move || run_job(&n, &job));
        return (200, json!({ "job": id, "position": 0, "mode": "fast" }));
    }
    if m["phase"] != "open" {
        return (409, json!({"error": "this market is closed for bets"}));
    }
    let mut q = node.queue.lock().unwrap();
    let mut jobs = node.jobs.lock().unwrap();
    if jobs.values().any(|j| j.commitment == c && j.error.is_none()) {
        return (409, json!({"error": "this commitment is already queued"}));
    }
    if q.len() >= node.max_queue {
        return (429, json!({"error": "the node is busy sealing other bets; try again in a few minutes"}));
    }
    // Every bet ahead of this one, plus the one sealing now, must finish first.
    let running = jobs.values().any(|j| !matches!(j.stage.as_str(), "queued" | "done" | "failed"));
    let ahead = q.len() + usize::from(running);
    if now() + (ahead as i64 + 1) * BET_SECS > close_ts {
        return (409, json!({"error": "too late to seal before this market closes; bet on the next one", "close_ts": close_ts}));
    }
    let id = format!("{:016x}", rand_u64());
    jobs.insert(id.clone(), Job { market: pk.into(), commitment: c, stage: "queued".into(), ..Default::default() });
    q.push_back(id.clone());
    node.wake.notify_one();
    (200, json!({ "job": id, "position": ahead }))
}

/// The single bet worker: FIFO, one `vsm bet --commitment` at a time.
fn worker(node: Arc<Node>) {
    loop {
        let id = {
            let mut q = node.queue.lock().unwrap();
            while q.is_empty() {
                q = node.wake.wait(q).unwrap();
            }
            q.pop_front().unwrap()
        };
        run_job(&node, &id);
    }
}

/// The arguments of the `vsm bet` that places `job`.
fn bet_args(job: &Job) -> Vec<String> {
    let mut args: Vec<String> = ["bet", "--market", &job.market, "--commitment", &job.commitment, "--progress-json"].map(String::from).to_vec();
    if job.fast {
        args.push("--fast".into());
    }
    if let Some(owner) = &job.owner {
        args.extend(["--owner".into(), owner.clone()]);
        // read by this node a moment ago: `vsm bet` then reads no account before it sends
        if let Some(ticket) = job.ticket.filter(|_| job.fast) {
            args.extend(["--ticket-amount".into(), ticket.to_string()]);
        }
    }
    args
}

/// What a bet changed, read again on the next request: the pot, the market's ticket
/// list and the wallet's balance.
fn bet_changed(node: &Node, job: &Job) {
    let play = job.owner.as_ref().map(|o| format!("play:{o}"));
    let tickets = format!("tickets:{}", job.market);
    drop_cached(node, |k| k == MARKETS_KEY || k == tickets || Some(k) == play.as_deref());
}

/// Runs one `vsm bet` for a job and mirrors its progress lines into the job.
fn run_job(node: &Node, id: &str) {
    let job = node.jobs.lock().unwrap()[id].clone();
    let set = |f: &dyn Fn(&mut Job)| f(node.jobs.lock().unwrap().get_mut(id).unwrap());
    set(&|j| j.stage = "opening".into());
    let child = Command::new(&node.vsm).args(bet_args(&job)).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            set(&|j| (j.stage, j.error) = ("failed".into(), Some(format!("run vsm: {e}"))));
            return;
        }
    };
    let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let err = std::thread::scope(|sc| {
        // stderr is read as it comes: a slow RPC call shows in the job while the bet goes on.
        let err_reader = sc.spawn(|| {
            let (mut reader, mut all, mut line) = (BufReader::new(stderr), String::new(), Vec::new());
            while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line).into_owned();
                match slow_of(&text) {
                    Some(slow) => {
                        eprintln!("bet {}: {slow}", job.commitment);
                        set(&|j| j.slow = Some(slow.to_string()));
                    }
                    None => all.push_str(&text),
                }
                line.clear();
            }
            all
        });
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(p) = serde_json::from_str::<Value>(&line) else { continue };
            let stage = p["stage"].as_str().unwrap_or("").to_string();
            let (landed, total) = (p["landed"].as_u64().unwrap_or(0) as usize, p["total"].as_u64().unwrap_or(0) as usize);
            let sig = p["signature"].as_str().map(String::from);
            let code = p["code"].as_str().map(String::from);
            if stage == "done" {
                // before the page can see "done": what it asks for next is read anew
                bet_changed(node, &job);
            }
            set(&|j| {
                j.stage = stage.clone();
                if sig.is_some() {
                    j.signature = sig.clone();
                }
                if code.is_some() {
                    j.code = code.clone();
                }
                if total > 0 {
                    (j.landed, j.total) = (landed, total);
                }
            });
        }
        err_reader.join().unwrap_or_default()
    });
    if !child.wait().map(|s| s.success()).unwrap_or(false) {
        let last = without_urls(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("bet failed").trim());
        set(&|j| (j.stage, j.error) = ("failed".into(), Some(last.clone())));
    }
    bet_changed(node, &job);
}

/// Lock order everywhere: `queue` before `jobs`.
fn job_view(node: &Node, id: &str) -> Reply {
    let position = node.queue.lock().unwrap().iter().position(|q| q == id);
    let jobs = node.jobs.lock().unwrap();
    let Some(j) = jobs.get(id) else { return (404, json!({"error": "unknown job"})) };
    let running = jobs.values().any(|o| !matches!(o.stage.as_str(), "queued" | "done" | "failed"));
    (
        200,
        json!({
            "stage": j.stage, "landed": j.landed, "total": j.total, "error": j.error,
            "commitment": j.commitment, "market": j.market, "signature": j.signature, "code": j.code,
            "slow": j.slow, "mode": if j.fast { "fast" } else { "max" },
            "position": position.map(|p| p + usize::from(running)),
        }),
    )
}

fn reveal(node: &Node, c: &str, b: &Value) -> Reply {
    let r = (|| -> Result<Reply, Reply> {
        let m = field(b, "market", is_pubkey)?;
        let side = side_of(&b["side"]).ok_or((400, json!({"error": "side must be 0, 1, \"no\" or \"yes\""})))?;
        let salt = field(b, "salt", |s| is_hex(s, 32))?;
        let kh = field(b, "key_hash", |s| is_hex(s, 32))?;
        let reply = vsm_tx(node, &["reveal", "--market", m, "--commitment", c, "--side", side, "--salt", salt, "--key-hash", kh]);
        changed(node, m, false);
        Ok(reply)
    })();
    r.unwrap_or_else(|e| e)
}

/// A ticket of `market` was just revealed or paid: its list, the markets and (after
/// a payout) every wallet's balance are read again on the next request.
fn changed(node: &Node, market: &str, paid: bool) {
    let tickets = format!("tickets:{market}");
    drop_cached(node, |k| k == MARKETS_KEY || k == tickets || (paid && k.starts_with("play:")));
}

fn pay(node: &Node, c: &str, b: &Value, refund: bool) -> Reply {
    let r = (|| -> Result<Reply, Reply> {
        let m = field(b, "market", is_pubkey)?;
        let dest = field(b, "destination", is_pubkey)?;
        let vk = field(b, "vk", |s| is_hex(s, 897))?;
        let sig = field(b, "sig", |s| s.len() % 2 == 0 && s.len() <= 2 * 1280 && s.chars().all(|c| c.is_ascii_hexdigit()))?;
        let mut args = vec![if refund { "refund" } else { "claim" }, "--market", m, "--commitment", c, "--destination", dest, "--vk", vk, "--sig", sig];
        if refund {
            let side = side_of(&b["side"]).ok_or((400, json!({"error": "side must be 0, 1, \"no\" or \"yes\""})))?;
            let salt = field(b, "salt", |s| is_hex(s, 32))?;
            let kh = field(b, "key_hash", |s| is_hex(s, 32))?;
            args.extend(["--side", side, "--salt", salt, "--key-hash", kh]);
        }
        let reply = vsm_tx(node, &args);
        changed(node, m, true);
        Ok(reply)
    })();
    r.unwrap_or_else(|e| e)
}

fn destination(node: &Node, b: &Value) -> Reply {
    match field(b, "owner", is_pubkey) {
        Ok(owner) => match vsm(node, &["destination", "--owner", owner]) {
            Ok(out) => (200, json!({"token_account": out.trim()})),
            Err(e) => (UPSTREAM_FAILED, json!({ "error": e })),
        },
        Err(r) => r,
    }
}

/// sha256 of a wire transaction's message. Legacy wire format: a compact-u16 count of
/// signatures (one byte under 128), the signatures, then the message.
fn message_hash(tx_b64: &str) -> Option<String> {
    use base64::Engine;
    let wire = base64::engine::general_purpose::STANDARD.decode(tx_b64.trim()).ok()?;
    let n = *wire.first()? as usize;
    if n == 0 || n >= 0x80 || wire.len() <= 1 + 64 * n {
        return None;
    }
    Some(hex::encode(Sha256::digest(&wire[1 + 64 * n..])))
}

fn owner_of(v: Option<&str>) -> Result<String, Reply> {
    match v {
        Some(o) if is_pubkey(o) => Ok(o.to_string()),
        Some(_) => Err(refused(400, "owner", "That wallet address is not valid")),
        None => Err(refused(400, "wallet", "Connect a wallet to play")),
    }
}

/// Remembers a transaction handed to a wallet to sign, by the hash of its message:
/// only such a transaction is ever sent by `play_submit`. `setup`: landing it makes a
/// token account the relayer pays for.
fn issue(node: &Node, v: &Value, owner: &str, setup: bool) {
    if let Some(hash) = v["tx"].as_str().and_then(message_hash) {
        let mut issued = node.issued.lock().unwrap();
        issued.retain(|_, (at, _, _)| at.elapsed() < ISSUED_TTL);
        issued.insert(hash, (Instant::now(), owner.to_string(), setup));
    }
}

/// Whether a new-wallet setup would still fit under the caps at `t`. Counts nothing:
/// a setup is counted when its transaction is sent (`play_submit`), so asking for one
/// and never signing it uses up nobody's room.
fn setup_fits(node: &Node, client: Option<&str>, t: i64) -> bool {
    setups_fit(node, &mut node.setups.lock().unwrap(), client, t)
}

/// What the wallet still needs before it can bet from its own token account. When
/// that includes its approval, the transaction to sign is remembered (`issue`). A
/// wallet with no token account yet is a new-wallet setup: refused with 429 "busy"
/// once the hourly caps are reached, before the wallet is asked to sign anything.
fn play_start(node: &Node, b: &Value, client: Option<&str>) -> Reply {
    let owner = match owner_of(b["owner"].as_str()) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let (code, mut v) = vsm_json(node, &["play-start", "--owner", &owner]);
    if code != 200 {
        return (code, v);
    }
    let setup = v["exists"] == false;
    if setup && !setup_fits(node, client, now()) {
        return busy();
    }
    issue(node, &v, &owner, setup);
    forget(node, &format!("play:{owner}"));
    if let Some(o) = v.as_object_mut() {
        o.remove("exists");
    }
    (200, v)
}

/// A transfer of the owner's play dollars to another wallet, for the owner to sign.
/// Remembered like a `play/start` transaction, and sent through `play/submit`. One
/// that makes the recipient's token account counts as a new-wallet setup.
fn play_transfer(node: &Node, b: &Value, client: Option<&str>) -> Reply {
    let owner = match owner_of(b["owner"].as_str()) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let Some(to) = b["to"].as_str().filter(|t| is_pubkey(t)) else { return refused(400, "to", "That destination address is not valid") };
    let Some(amount) = b["amount"].as_u64().filter(|a| *a > 0) else { return refused(400, "amount", "The amount must be a whole number above zero") };
    match vsm(node, &["play-transfer", "--owner", &owner, "--to", to, "--amount", &amount.to_string()]) {
        Ok(out) => match serde_json::from_str::<Value>(&out) {
            Ok(v) => {
                let setup = v["creates_account"] == true;
                if setup && !setup_fits(node, client, now()) {
                    return busy();
                }
                issue(node, &v, &owner, setup);
                (200, v)
            }
            Err(e) => (500, json!({"error": format!("vsm output: {e}")})),
        },
        Err(e) if e.contains("that many play dollars") => refused(409, "funds", "You do not have that many play dollars"),
        Err(e) if e.contains("already holds") || e.contains("not a token account") => refused(400, "to", &e),
        Err(e) => (UPSTREAM_FAILED, json!({"error": e, "code": "failed"})),
    }
}

/// Sends a `play/start` transaction the wallet signed. Its message must be one this
/// node issued in the last three minutes, byte for byte; `vsm` then checks every
/// signature before it sends. A transaction that sets up a new wallet is counted
/// against the hourly caps here, where the relayer pays: over a cap it is not sent.
fn play_submit(node: &Node, b: &Value, client: Option<&str>) -> Reply {
    let Some(tx) = b["tx"].as_str().filter(|t| t.len() <= 2048) else { return refused(400, "tx", "missing or malformed tx") };
    let Some(hash) = message_hash(tx) else { return refused(400, "tx", "tx is not a transaction") };
    let issued = node.issued.lock().unwrap().get(&hash).filter(|(at, _, _)| at.elapsed() < ISSUED_TTL).map(|(_, owner, setup)| (owner.clone(), *setup));
    let Some((owner, setup)) = issued else { return refused(409, "expired", "This approval expired. Start again.") };
    let t = now();
    if setup && !reserve_setup(node, client, t) {
        return busy();
    }
    let sent = vsm(node, &["play-submit", "--tx", tx.trim(), "--owner", &owner, "--cosign"]);
    if setup && sent.is_err() {
        release_setup(node, client, t);
    }
    match sent {
        Ok(out) => {
            node.issued.lock().unwrap().remove(&hash);
            // The owner's balance changed, and after a transfer someone else's too.
            drop_cached(node, |k| k.starts_with("play:"));
            match serde_json::from_str::<Value>(&out) {
                Ok(v) => (200, json!({"signature": v["signature"], "balance": v["balance"], "allowance": v["allowance"]})),
                Err(e) => (500, json!({"error": format!("vsm output: {e}")})),
            }
        }
        Err(e) if e.contains("not signed") || e.contains("does not match") => refused(400, "unsigned", "The wallet did not sign this transaction"),
        Err(e) if e.contains("expired") => refused(409, "expired", "This approval expired. Start again."),
        Err(e) => (UPSTREAM_FAILED, json!({"error": e, "code": "failed"})),
    }
}

fn play_balance(node: &Node, owner: Option<String>) -> Reply {
    match owner_of(owner.as_deref()) {
        Ok(o) => cached(node, format!("play:{o}"), PLAY_TTL, || vsm_json(node, &["play-balance", "--owner", &o])),
        Err(r) => r,
    }
}

fn autocollect_dir() -> PathBuf {
    let d = PathBuf::from(std::env::var("HOME").unwrap()).join(".vineland/devnet/sealed/autocollect");
    if !d.is_dir() {
        let _ = std::fs::create_dir_all(&d);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
        }
    }
    d
}

/// Store a timelocked payout bundle for a sealed ticket. The node cannot read it before the
/// round; it checks only that the ticket exists and is still sealed.
fn autocollect_put(node: &Node, c: &str, b: &Value) -> Reply {
    let r = (|| -> Result<Reply, Reply> {
        let m = field(b, "market", is_pubkey)?;
        let round = b["round"].as_u64().filter(|r| *r > 0).ok_or((400, json!({"error": "missing or malformed round"})))?;
        let ct = field(b, "ciphertext", |s| {
            s.len() <= MAX_CIPHERTEXT
                && s.starts_with("-----BEGIN AGE ENCRYPTED FILE-----")
                && s.bytes().all(|x| x == b'\n' || x == b'\r' || (0x20..0x7f).contains(&x))
        })?;
        let dir = autocollect_dir();
        if let Ok(st) = std::fs::read(dir.join(format!("{c}.status.json"))) {
            let st: Value = serde_json::from_slice(&st).unwrap_or(Value::Null);
            if st["state"].as_str().is_some_and(|s| s != "waiting") {
                return Err((409, json!({"error": "this ticket is already being collected"})));
            }
        }
        let (code, t) = vsm_json(node, &["ticket", "--market", m, "--commitment", c]);
        if code != 200 {
            return Err((code, t));
        }
        match t["state"].as_str() {
            Some("sealed") => {}
            Some("none") | None => return Err((404, json!({"error": "no such ticket on this market"}))),
            Some(s) => return Err((409, json!({"error": format!("ticket is {s}, not sealed")}))),
        }
        let entry = json!({"commitment": c, "market": m, "round": round, "ciphertext": ct, "created": now()});
        let tmp = dir.join(format!("{c}.json.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(&entry).unwrap()).map_err(|e| (500, json!({"error": format!("store: {e}")})))?;
        std::fs::rename(&tmp, dir.join(format!("{c}.json"))).map_err(|e| (500, json!({"error": format!("store: {e}")})))?;
        Ok((200, json!({"ok": true})))
    })();
    r.unwrap_or_else(|e| e)
}

fn autocollect_get(c: &str) -> Reply {
    let dir = autocollect_dir();
    if !dir.join(format!("{c}.json")).is_file() {
        return (200, json!({"state": "none"}));
    }
    match std::fs::read(dir.join(format!("{c}.status.json"))).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        Some(st) => (200, st),
        None => (200, json!({"state": "waiting"})),
    }
}

fn health(node: &Node) -> Reply {
    let s = state();
    let unspent = s["members"].as_array().map(|m| m.iter().filter(|m| m["spent"] == false).count()).unwrap_or(0);
    let waiting = node.queue.lock().unwrap().len();
    let running = node.jobs.lock().unwrap().values().any(|j| !matches!(j.stage.as_str(), "queued" | "done" | "failed"));
    let queue = waiting + usize::from(running);
    // `now`: this node's clock, for the page's countdowns (a browser's clock can be minutes off).
    let clock = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
    // The rounds engine, as the oracle's own status file tells it: the page can tell
    // "waking up" (on demand, a fresh demand, a recent tick) from "engine off".
    let status = rounds_status();
    let rounds = rounds_view(status.as_ref(), node.demand.load(Ordering::Relaxed), clock as i64);
    (
        200,
        json!({
            "ok": true, "now": clock, "program": vineland_client::market::MARKET_ID.to_string(), "queue": queue,
            "unspent_notes": unspent, "rounds": rounds,
        }),
    )
}

fn rand_u64() -> u64 {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).expect("os randomness");
    u64::from_le_bytes(b)
}

fn cors(node: &Node) -> Vec<Header> {
    vec![
        Header::from_bytes("Access-Control-Allow-Origin", node.origin.as_bytes()).unwrap(),
        Header::from_bytes("Access-Control-Allow-Methods", "GET, POST, OPTIONS").unwrap(),
        // ngrok's free tier serves an interstitial page unless the browser sends this header.
        Header::from_bytes("Access-Control-Allow-Headers", "Content-Type, ngrok-skip-browser-warning").unwrap(),
        Header::from_bytes("Access-Control-Max-Age", "600").unwrap(),
    ]
}

fn respond_json(node: &Node, req: Request, (code, body): Reply) {
    // A 204 carries no body, and so no Content-Length but 0 (RFC 9110 §8.6).
    let text = if body.is_null() { String::new() } else { body.to_string() };
    let mut r = Response::from_string(text)
        .with_status_code(code)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
    for h in cors(node) {
        r.add_header(h);
    }
    let _ = req.respond(r);
}

fn serve_static(req: Request, dist: &Option<PathBuf>, path: &str) {
    let Some(dist) = dist else {
        let _ = req.respond(Response::from_string("no --dist given").with_status_code(404));
        return;
    };
    let rel = path.trim_start_matches('/');
    let mut file = dist.join(if rel.is_empty() { "index.html" } else { rel });
    // No escaping the build directory; unknown paths fall back to the SPA.
    if rel.contains("..") || !file.is_file() {
        file = dist.join("index.html");
    }
    let ctype = match file.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    };
    match std::fs::read(&file) {
        Ok(bytes) => {
            let _ = req.respond(Response::from_data(bytes).with_header(Header::from_bytes("Content-Type", ctype).unwrap()));
        }
        Err(_) => {
            let _ = req.respond(Response::from_string("not found").with_status_code(404));
        }
    }
}

fn handle(node: Arc<Node>, mut req: Request) {
    let full = req.url().to_string();
    let (url, query) = full.split_once('?').unwrap_or((&full, ""));
    if !url.starts_with("/api/") {
        return serve_static(req, &node.dist, url);
    }
    if *req.method() == Method::Options {
        return respond_json(&node, req, (204, Value::Null));
    }
    let mut raw = Vec::new();
    let _ = req.as_reader().take(MAX_BODY as u64 + 1).read_to_end(&mut raw);
    if raw.len() > MAX_BODY {
        return respond_json(&node, req, (413, json!({"error": "body over 24 KiB"})));
    }
    let body: Value = if raw.is_empty() { Value::Null } else { serde_json::from_slice(&raw).unwrap_or(Value::Null) };
    let q = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(String::from));
    // The address Cloudflare saw, when the request came through it: one client of the caps.
    let client = req.headers().iter().find(|h| h.field.equiv("cf-connecting-ip")).map(|h| h.value.as_str().trim().to_string()).filter(|a| !a.is_empty() && a.len() <= 64);
    let client = client.as_deref();
    let parts: Vec<&str> = url.trim_start_matches("/api/").trim_end_matches('/').split('/').collect();
    let post = *req.method() == Method::Post;
    if post && !body.is_object() {
        return respond_json(&node, req, (400, json!({"error": "body must be a JSON object"})));
    }
    let reply = match (req.method(), parts.as_slice()) {
        (Method::Get, ["health"]) => health(&node),
        (Method::Get, ["markets"]) => {
            // a player's page says so; the collector, monitors and the docs page do not
            // and it says which pair it is showing: only that pair gets rounds
            if q("active").as_deref() == Some("1") {
                let (tiers, default_secs) = engine_tiers(rounds_status().as_ref());
                match demand_pair(q("asset"), q("secs"), &tiers, default_secs) {
                    Ok((asset, secs)) => {
                        let t = now();
                        stamp_demand(&node, t);
                        stamp_pair(&node, &asset, secs, t);
                        markets(&node)
                    }
                    Err(refusal) => refusal,
                }
            } else {
                markets(&node)
            }
        }
        (Method::Get, ["price"]) => price(&node, q("asset")),
        (Method::Get, ["price", "history"]) => price_history(&node, q("asset"), q("from"), q("to")),
        (Method::Get, ["market", pk, "tickets"]) if is_pubkey(pk) => {
            cached(&node, format!("tickets:{pk}"), TICKETS_TTL, || vsm_json(&node, &["tickets", "--market", pk]))
        }
        (Method::Get, ["market", pk]) if is_pubkey(pk) => vsm_json(&node, &["status", "--market", pk, "--json", "--public"]),
        (Method::Post, ["market", pk, "bet"]) if is_pubkey(pk) => queue_bet(&node, pk, &body),
        (Method::Get, ["jobs", id]) => job_view(&node, id),
        (Method::Get, ["tickets", c]) if is_hex(c, 32) => match q("market").filter(|m| is_pubkey(m)) {
            Some(m) => vsm_json(&node, &["ticket", "--market", &m, "--commitment", &c.to_lowercase()]),
            None => (400, json!({"error": "?market=<pubkey> required"})),
        },
        (Method::Post, ["destination"]) => destination(&node, &body),
        (Method::Post, ["play", "start"]) => play_start(&node, &body, client),
        (Method::Post, ["play", "transfer"]) => play_transfer(&node, &body, client),
        (Method::Post, ["play", "submit"]) => play_submit(&node, &body, client),
        (Method::Get, ["play", "balance"]) => play_balance(&node, q("owner")),
        (Method::Post, ["tickets", c, "reveal"]) if is_hex(c, 32) => reveal(&node, &c.to_lowercase(), &body),
        (Method::Post, ["tickets", c, "claim"]) if is_hex(c, 32) => pay(&node, &c.to_lowercase(), &body, false),
        (Method::Post, ["tickets", c, "refund"]) if is_hex(c, 32) => pay(&node, &c.to_lowercase(), &body, true),
        (Method::Post, ["tickets", c, "autocollect"]) if is_hex(c, 32) => autocollect_put(&node, &c.to_lowercase(), &body),
        (Method::Get, ["tickets", c, "autocollect"]) if is_hex(c, 32) => autocollect_get(&c.to_lowercase()),
        (_, ["tickets", _, "autocollect"]) => (400, json!({"error": "commitment must be 32 bytes of hex"})),
        _ => (404, json!({"error": "no such endpoint"})),
    };
    respond_json(&node, req, reply);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1).cloned());
    let bind = arg("--bind").unwrap_or_else(|| "127.0.0.1:8788".into());
    let count = |f: &str, default: usize| arg(f).map(|n| n.parse().unwrap_or_else(|_| panic!("{f} must be a whole number"))).unwrap_or(default);
    let me = std::env::current_exe().expect("own path");
    let demand_file = state_dir().join("demand");
    // a restart does not forget that someone was playing
    let demand = std::fs::read_to_string(&demand_file).ok().and_then(|t| t.trim().parse::<i64>().ok()).unwrap_or(0);
    let pairs_file = state_dir().join("demand.json");
    let pairs: HashMap<String, i64> = std::fs::read(&pairs_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let node = Arc::new(Node {
        vsm: me.with_file_name("vsm"),
        dist: arg("--dist").map(PathBuf::from),
        origin: arg("--allow-origin").unwrap_or_else(|| "*".into()),
        max_queue: count("--max-queue", 6),
        prices: Mutex::new(PriceLog { path: arg("--prices").map(PathBuf::from), ..Default::default() }),
        demand: AtomicI64::new(demand),
        demand_saved: AtomicI64::new(demand),
        demand_file: Some(demand_file),
        pairs: Mutex::new(pairs.into_iter().map(|(pair, seen)| (pair, (seen, seen))).collect()),
        pairs_file: Some(pairs_file),
        setups_per_hour: count("--setups-per-hour", 60),
        setups_per_client: count("--setups-per-client", 5),
        ..Default::default()
    });
    assert!(node.vsm.is_file(), "vsm binary not found next to vsm-node: {}", node.vsm.display());
    let server = Server::http(&bind).unwrap_or_else(|e| panic!("bind {bind}: {e}"));
    eprintln!("vsm-node on http://{bind}: at most {} new wallets an hour, {} for one client address", node.setups_per_hour, node.setups_per_client);
    let w = node.clone();
    std::thread::spawn(move || worker(w));
    for req in server.incoming_requests() {
        let n = node.clone();
        // A relayed claim waits on two confirmations; it must not stall status polls.
        std::thread::spawn(move || handle(n, req));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    fn node() -> Arc<Node> {
        Arc::new(Node { vsm: PathBuf::from("/nonexistent/vsm"), origin: "*".into(), max_queue: 6, setups_per_hour: 60, setups_per_client: 5, ..Default::default() })
    }

    #[test]
    fn an_error_for_the_browser_names_no_url() {
        let e = "devnet only: cannot reach https://rpc.example/?api-key=SECRET: error sending request for url (https://rpc.example/?api-key=SECRET): timed out";
        let said = without_urls(e);
        assert_eq!(said, "devnet only: cannot reach (the RPC) error sending request for url (the RPC) timed out");
        assert!(!said.contains("SECRET") && !said.contains("rpc.example"));
        assert_eq!(without_urls("This round just locked"), "This round just locked");
    }

    #[test]
    fn a_pubkey_is_32_bytes_of_base58() {
        assert!(is_pubkey("GQjzQkZP8SefpACkcLpbZLqAo62r3rUzh2FbPDhc96sV"));
        assert!(is_pubkey(&"1".repeat(32)));
        assert!(!is_pubkey(&"1".repeat(31)));
        assert!(!is_pubkey("not-a-wallet"));
        assert!(!is_pubkey(""));
    }

    #[test]
    fn a_transaction_is_known_by_its_message_not_its_signatures() {
        let wire = |sigs: &[[u8; 64]], message: &[u8]| {
            let mut w = vec![sigs.len() as u8];
            sigs.iter().for_each(|g| w.extend_from_slice(g));
            w.extend_from_slice(message);
            base64::engine::general_purpose::STANDARD.encode(w)
        };
        let unsigned = message_hash(&wire(&[[7; 64], [0; 64]], b"the message")).unwrap();
        assert_eq!(unsigned, hex::encode(Sha256::digest(b"the message")));
        // the wallet's signature fills its slot: the same message, the same hash
        assert_eq!(message_hash(&wire(&[[7; 64], [9; 64]], b"the message")).unwrap(), unsigned);
        // one byte of the message changed: another transaction
        assert_ne!(message_hash(&wire(&[[7; 64], [9; 64]], b"the massage")).unwrap(), unsigned);
        assert_eq!(message_hash("AAAA"), None); // no signature slot
        assert_eq!(message_hash(&wire(&[[7; 64]], b"")), None); // no message
        assert_eq!(message_hash("not base64 !"), None);
    }

    #[test]
    fn a_fast_bet_names_the_wallet_that_pays() {
        let n = node();
        let pk = "GQjzQkZP8SefpACkcLpbZLqAo62r3rUzh2FbPDhc96sV";
        let c = "ab".repeat(32);
        let (status, v) = queue_bet(&n, pk, &json!({"commitment": c, "mode": "fast"}));
        assert_eq!((status, v["code"].as_str()), (400, Some("wallet")));
        let (status, v) = queue_bet(&n, pk, &json!({"commitment": c}));
        assert_eq!((status, v["error"].as_str()), (400, Some("Connect a wallet to play")));
        let (status, v) = queue_bet(&n, pk, &json!({"commitment": c, "mode": "fast", "owner": "not-a-wallet"}));
        assert_eq!((status, v["code"].as_str()), (400, Some("owner")));
        let (status, v) = queue_bet(&n, pk, &json!({"commitment": c, "owner": 7}));
        assert_eq!((status, v["code"].as_str()), (400, Some("owner")));
        assert!(n.jobs.lock().unwrap().is_empty());
    }

    #[test]
    fn only_a_good_answer_is_kept_and_it_stands_in_for_a_failed_refresh() {
        let n = node();
        let ttl = Duration::ZERO; // every call refreshes
        // nothing good yet: the failure is what the caller gets, and it is not kept
        assert_eq!(cached(&n, "k".into(), ttl, || (502, json!({"error": "rpc"}))).0, 502);
        assert!(n.cache.lock().unwrap().is_empty());
        assert_eq!(cached(&n, "k".into(), ttl, || (200, json!(1))), (200, json!(1)));
        // our own failure: the last good answer
        assert_eq!(cached(&n, "k".into(), ttl, || (502, json!({"error": "rpc"}))), (200, json!(1)));
        // the caller's mistake is the caller's to hear
        assert_eq!(cached(&n, "k".into(), ttl, || (400, json!({"error": "bad"}))).0, 400);
        // within its time a good answer is not asked for again
        assert_eq!(cached(&n, "k".into(), Duration::from_secs(60), || panic!("asked again")), (200, json!(1)));
        forget(&n, "k");
        assert_eq!(cached(&n, "k".into(), Duration::from_secs(60), || (200, json!(2))), (200, json!(2)));
    }

    #[test]
    fn while_one_caller_refreshes_the_others_get_the_last_answer_at_once() {
        let n = node();
        assert_eq!(cached(&n, "k".into(), Duration::ZERO, || (200, json!("old"))), (200, json!("old")));
        let (started, has_started) = std::sync::mpsc::channel::<()>();
        let (finish, may_finish) = std::sync::mpsc::channel::<()>();
        let slow = {
            let n = n.clone();
            std::thread::spawn(move || {
                cached(&n, "k".into(), Duration::ZERO, || {
                    started.send(()).unwrap();
                    may_finish.recv().unwrap(); // a refresh held up by the RPC
                    (200, json!("new"))
                })
            })
        };
        has_started.recv().unwrap();
        // the refresh is still running: no waiting, and no second refresh
        assert_eq!(cached(&n, "k".into(), Duration::ZERO, || panic!("a second refresh")), (200, json!("old")));
        finish.send(()).unwrap();
        assert_eq!(slow.join().unwrap(), (200, json!("new")));
        assert_eq!(cached(&n, "k".into(), Duration::from_secs(60), || panic!("asked again")), (200, json!("new")));
    }

    #[test]
    fn the_price_log_is_read_as_it_grows() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("vsm-node-prices-{:016x}.jsonl", rand_u64()));
        let append = |text: &str| std::fs::OpenOptions::new().create(true).append(true).open(&path).unwrap().write_all(text.as_bytes()).unwrap();
        let mut log = PriceLog { path: Some(path.clone()), ..Default::default() };
        let look = |log: &mut PriceLog| {
            log.looked = None; // tests do not wait out the 2 s between looks
            log.refresh();
        };
        look(&mut log);
        assert_eq!(log.last("SOL"), None); // no file yet

        append("{\"asset\":\"SOL\",\"ts\":100,\"usd\":59.5,\"src\":\"coingecko\"}\n");
        append("{\"asset\":\"BTC\",\"ts\":101,\"usd\":47000.25,\"src\":\"coingecko\"}\n");
        append("{\"asset\":\"SOL\",\"ts\":140,\"usd\":59.6,"); // a line still being written
        look(&mut log);
        assert_eq!(log.last("SOL"), Some((100, 59.5, "coingecko".into())));
        assert_eq!(log.last("BTC"), Some((101, 47000.25, "coingecko".into())));
        assert_eq!(log.last("ETH"), None);

        append("\"src\":\"binance\"}\nnot json\n");
        // a backfilled open, written after later readings: it takes its place in time
        append("{\"asset\":\"SOL\",\"ts\":120,\"usd\":59.55,\"src\":\"coingecko-history\"}\n");
        look(&mut log);
        assert_eq!(log.last("SOL"), Some((140, 59.6, "binance".into())));
        let ts = |v: Vec<(i64, f64, String)>| v.into_iter().map(|(t, _, _)| t).collect::<Vec<_>>();
        assert_eq!(ts(log.range("SOL", 0, 1000)), [100, 120, 140]);
        assert_eq!(ts(log.range("SOL", 100, 120)), [100, 120]); // both ends count
        assert_eq!(ts(log.range("SOL", 101, 119)), Vec::<i64>::new());
        assert_eq!(ts(log.range("SOL", 500, 400)), Vec::<i64>::new());

        // the file starts over (rotated): so does the log
        std::fs::write(&path, "{\"asset\":\"SOL\",\"ts\":900,\"usd\":61.0,\"src\":\"coingecko\"}\n").unwrap();
        look(&mut log);
        assert_eq!(ts(log.range("SOL", 0, 1000)), [900]);
        assert_eq!(log.last("BTC"), None);
        std::fs::remove_file(&path).unwrap();
    }
    /// A wire transaction with one empty signature slot and `message`.
    fn wire(message: &[u8]) -> String {
        let mut w = vec![1u8];
        w.extend_from_slice(&[0; 64]);
        w.extend_from_slice(message);
        base64::engine::general_purpose::STANDARD.encode(w)
    }

    #[test]
    fn a_players_page_is_demand_written_at_most_every_three_seconds() {
        let path = std::env::temp_dir().join(format!("vsm-node-demand-{:016x}", rand_u64()));
        let n = Node { demand_file: Some(path.clone()), ..Default::default() };
        let on_file = || std::fs::read_to_string(&path).unwrap();
        assert!(stamp_demand(&n, 1000));
        assert_eq!(on_file(), "1000");
        // within three seconds: remembered, not written
        assert!(!stamp_demand(&n, 1002));
        assert_eq!((n.demand.load(Ordering::Relaxed), on_file()), (1002, "1000".to_string()));
        assert!(stamp_demand(&n, 1003));
        assert_eq!(on_file(), "1003");
        // a request that was slower to get here does not turn the time back
        assert!(!stamp_demand(&n, 1001));
        assert_eq!((n.demand.load(Ordering::Relaxed), on_file()), (1003, "1003".to_string()));
        std::fs::remove_file(&path).unwrap();
        // no file to write: kept in memory all the same
        let n = node();
        assert!(!stamp_demand(&n, 1000));
        assert_eq!(n.demand.load(Ordering::Relaxed), 1000);
    }

    #[test]
    fn health_tells_waking_up_from_engine_off() {
        // no oracle has ever run here
        assert_eq!(rounds_view(None, 0, 5000), json!({"tiers": null, "assets": null, "default_secs": null, "round_secs": null, "on_demand": false, "demand_age": null, "tick_age": null}));
        // on demand, a player seen 10 s ago, the loop ticked 6 s ago: waking up
        let status = json!({"round_secs": 300, "on_demand": true, "demand_secs": 120, "warmup_secs": 75, "tick_secs": 8, "ts": 4994});
        assert_eq!(rounds_view(Some(&status), 4990, 5000), json!({"tiers": [300], "assets": ["SOL", "BTC", "ETH"], "default_secs": 300, "round_secs": 300, "on_demand": true, "demand_age": 10, "tick_age": 6}));
        // the same file an hour later: the loop is not running
        assert_eq!(rounds_view(Some(&status), 4990, 8600)["tick_age"], json!(3606));
        // the fixed grid, nobody asked yet
        let grid = json!({"round_secs": 300, "on_demand": false, "ts": 4999});
        assert_eq!(rounds_view(Some(&grid), 0, 5000), json!({"tiers": [300], "assets": ["SOL", "BTC", "ETH"], "default_secs": 300, "round_secs": 300, "on_demand": false, "demand_age": null, "tick_age": 1}));
        // a stamp a second ahead of this clock is not a negative age
        assert_eq!(rounds_view(Some(&grid), 5001, 5000)["demand_age"], json!(0));
    }

    #[test]
    fn new_wallet_setups_are_capped_in_all_and_for_one_client_over_a_rolling_hour() {
        let n = Node { setups_per_hour: 4, setups_per_client: 2, ..Default::default() };
        let (a, b) = (Some("203.0.113.7"), Some("203.0.113.8"));
        assert!(reserve_setup(&n, a, 1000));
        assert!(reserve_setup(&n, a, 1010));
        // the same address a third time within the hour
        assert!(!setup_fits(&n, a, 1020));
        assert!(!reserve_setup(&n, a, 1020));
        // another address fits, and so does a request with no address: only the total counts for it
        assert!(reserve_setup(&n, b, 1030));
        assert!(reserve_setup(&n, None, 1040));
        // four in the hour: nobody fits
        assert!(!reserve_setup(&n, b, 1050));
        assert!(!reserve_setup(&n, None, 1050));
        // a refusal counted nothing
        assert_eq!(n.setups.lock().unwrap().len(), 4);
        // a setup that was not sent after all gives its place back
        release_setup(&n, None, 1040);
        assert!(reserve_setup(&n, b, 1050));
        // an hour after the first one, to the second, it stops counting
        assert!(!setup_fits(&n, None, 1000 + 3599));
        assert!(setup_fits(&n, None, 1000 + 3600));
        assert!(setup_fits(&n, a, 1000 + 3600));
        assert!(!setup_fits(&n, b, 1000 + 3600));
        assert_eq!(busy().0, 429);
        assert_eq!(busy().1["code"], "busy");
    }

    #[test]
    fn a_setup_over_the_cap_is_refused_before_anything_is_sent() {
        // /nonexistent/vsm: whatever reaches `vsm` answers 503 "run vsm"
        let full = Node { vsm: PathBuf::from("/nonexistent/vsm"), ..Default::default() };
        let tx = wire(b"create the token account, mint, approve");
        issue(&full, &json!({"tx": tx}), "GQjzQkZP8SefpACkcLpbZLqAo62r3rUzh2FbPDhc96sV", true);
        let (status, v) = play_submit(&full, &json!({"tx": tx}), Some("203.0.113.7"));
        assert_eq!((status, v["code"].as_str()), (429, Some("busy")));
        // the transaction can still be sent once there is room: it was not forgotten
        assert_eq!(full.issued.lock().unwrap().len(), 1);

        // an approval that sets nothing up is not a setup: it goes to `vsm` whatever the caps
        let again = wire(b"approve again");
        issue(&full, &json!({"tx": again}), "GQjzQkZP8SefpACkcLpbZLqAo62r3rUzh2FbPDhc96sV", false);
        assert_eq!(play_submit(&full, &json!({"tx": again}), Some("203.0.113.7")).0, UPSTREAM_FAILED);

        // with room, a setup that fails to send is not counted
        let n = node();
        issue(&n, &json!({"tx": tx}), "GQjzQkZP8SefpACkcLpbZLqAo62r3rUzh2FbPDhc96sV", true);
        assert_eq!(play_submit(&n, &json!({"tx": tx}), Some("203.0.113.7")).0, UPSTREAM_FAILED);
        assert!(n.setups.lock().unwrap().is_empty());
    }

    #[test]
    fn a_wallet_bet_is_handed_what_this_node_just_read() {
        let job = Job { market: "M".into(), commitment: "c0".into(), fast: true, owner: Some("W".into()), ticket: Some(980_300), ..Default::default() };
        assert_eq!(bet_args(&job).join(" "), "bet --market M --commitment c0 --progress-json --fast --owner W --ticket-amount 980300");
        // a market that gave no amount, and the STARK path: as before
        assert_eq!(bet_args(&Job { ticket: None, ..job.clone() }).join(" "), "bet --market M --commitment c0 --progress-json --fast --owner W");
        assert_eq!(bet_args(&Job { fast: false, owner: None, ..job.clone() }).join(" "), "bet --market M --commitment c0 --progress-json");
    }

    #[test]
    fn a_reply_read_while_its_key_was_dropped_is_not_kept() {
        let n = node();
        let ttl = Duration::from_secs(60);
        // the bet lands while the balance is being read: that reading may be the old one
        let read_during_bet = cached(&n, "play:A".into(), ttl, || {
            forget(&n, "play:A");
            (200, json!("before"))
        });
        assert_eq!(read_during_bet, (200, json!("before")));
        assert_eq!(cached(&n, "play:A".into(), ttl, || (200, json!("after"))), (200, json!("after")));
        // dropping another key leaves this refresh alone
        let other = cached(&n, "play:B".into(), ttl, || {
            forget(&n, "play:A");
            (200, json!(1))
        });
        assert_eq!(other, (200, json!(1)));
        assert_eq!(cached(&n, "play:B".into(), ttl, || panic!("asked again")), (200, json!(1)));
        // a payout drops every balance, the ones being read too
        cached(&n, "play:C".into(), ttl, || {
            changed(&n, "m", true);
            (200, json!("before"))
        });
        assert_eq!(cached(&n, "play:C".into(), ttl, || (200, json!("after"))), (200, json!("after")));
        assert!(n.refreshing.lock().unwrap().is_empty());
    }

    #[test]
    fn a_slow_line_is_told_from_the_rest_of_stderr() {
        assert_eq!(slow_of("slow rpc: getAccountInfo took 10.7 s\n"), Some("getAccountInfo took 10.7 s"));
        assert_eq!(slow_of("  sealed bet (from the wallet, one transaction)  5Uf"), None);
        assert_eq!(slow_of("This round just locked"), None);
    }

    /// A stand-in for `vsm`: a shell script that plays back what `vsm bet` would print.
    #[cfg(unix)]
    fn fake_vsm(script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("vsm-node-fake-{:016x}", rand_u64()));
        std::fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn a_job_keeps_the_slow_call_and_drops_what_the_bet_changed_before_it_says_done() {
        let script = fake_vsm(concat!(
            "echo \"$@\" > \"$0.args\"\n",
            "echo '{\"stage\":\"opening\",\"landed\":0,\"total\":0}'\n",
            "echo 'slow rpc: getLatestBlockhash took 3.2 s' >&2\n",
            "echo '{\"stage\":\"sealing\",\"landed\":0,\"total\":1}'\n",
            "echo '  sealed bet (from the wallet, one transaction) SIG' >&2\n",
            "echo '{\"stage\":\"done\",\"landed\":1,\"total\":1,\"signature\":\"SIG\"}'\n",
            "sleep 1\n", // the process is still there for a moment after it said "done"
        ));
        let n = Node { vsm: script.clone(), ..Default::default() };
        let job = Job { market: "M".into(), commitment: "c0".into(), fast: true, owner: Some("W".into()), ticket: Some(980_300), ..Default::default() };
        n.jobs.lock().unwrap().insert("j".into(), job);
        for key in [MARKETS_KEY, "tickets:M", "play:W", "play:other", "tickets:other"] {
            n.cache.lock().unwrap().insert(key.into(), (Instant::now(), json!(key)));
        }
        let left = || {
            let mut keys: Vec<String> = n.cache.lock().unwrap().keys().cloned().collect();
            keys.sort();
            keys
        };
        std::thread::scope(|sc| {
            let running = sc.spawn(|| run_job(&n, "j"));
            let asked = Instant::now();
            while job_view(&n, "j").1["stage"] != "done" {
                assert!(asked.elapsed() < Duration::from_secs(10), "the job never said done");
                std::thread::sleep(Duration::from_millis(2));
            }
            // the page sees "done" and asks for its balance: what the bet changed is already
            // gone, while `vsm` is still running; another wallet and another market are kept
            assert!(!running.is_finished());
            assert_eq!(left(), ["play:other", "tickets:other"]);
        });
        let (status, v) = job_view(&n, "j");
        assert_eq!(status, 200);
        assert_eq!((v["stage"].as_str(), v["signature"].as_str(), v["error"].as_str()), (Some("done"), Some("SIG"), None));
        assert_eq!(v["slow"], "getLatestBlockhash took 3.2 s");
        assert_eq!((v["landed"].as_u64(), v["total"].as_u64()), (Some(1), Some(1)));
        assert_eq!(left(), ["play:other", "tickets:other"]);
        // and `vsm bet` was handed the ticket amount
        let args_path = PathBuf::from(format!("{}.args", script.display()));
        assert_eq!(std::fs::read_to_string(&args_path).unwrap().trim(), "bet --market M --commitment c0 --progress-json --fast --owner W --ticket-amount 980300");
        let _ = (std::fs::remove_file(&script), std::fs::remove_file(&args_path));
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_bet_says_why_and_a_slow_line_is_never_its_error() {
        let script = fake_vsm(concat!(
            "echo '{\"stage\":\"opening\",\"landed\":0,\"total\":0}'\n",
            "echo '{\"stage\":\"failed\",\"landed\":0,\"total\":0,\"code\":\"locked\"}'\n",
            "echo 'This round just locked' >&2\n",
            "echo 'slow rpc: getAccountInfo took 2.4 s' >&2\n",
            "exit 1\n",
        ));
        let n = Node { vsm: script.clone(), ..Default::default() };
        n.jobs.lock().unwrap().insert("j".into(), Job { market: "M".into(), commitment: "c0".into(), fast: true, owner: Some("W".into()), ..Default::default() });
        run_job(&n, "j");
        let v = job_view(&n, "j").1;
        assert_eq!((v["stage"].as_str(), v["code"].as_str(), v["error"].as_str()), (Some("failed"), Some("locked"), Some("This round just locked")));
        assert_eq!(v["slow"], "getAccountInfo took 2.4 s");
        // the same through the helper every other route uses
        assert_eq!(vsm(&n, &["status"]), Err("This round just locked".to_string()));
        let _ = std::fs::remove_file(&script);
    }

    #[test]
    fn health_names_the_round_lengths_the_assets_and_the_default() {
        let status = json!({
            "round_secs": 60, "tiers": [10, 60, 300, 3600], "assets": ["SOL", "BTC", "ETH"], "default_secs": 60,
            "on_demand": true, "demand_secs": 60, "warmup_secs": 40, "tick_secs": 8, "ts": 4994,
        });
        assert_eq!(
            rounds_view(Some(&status), 4990, 5000),
            json!({"tiers": [10, 60, 300, 3600], "assets": ["SOL", "BTC", "ETH"], "default_secs": 60, "round_secs": 60, "on_demand": true, "demand_age": 10, "tick_age": 6})
        );
        assert_eq!(engine_tiers(Some(&status)), (vec![10, 60, 300, 3600], 60));
        // an oracle from before the tiers offers its one length; no oracle yet: what the stack starts
        assert_eq!(engine_tiers(Some(&json!({"round_secs": 120, "on_demand": true, "ts": 4994}))), (vec![120], 120));
        assert_eq!(engine_tiers(None), (vec![10, 60, 300, 3600], 60));
    }

    #[test]
    fn a_page_asks_rounds_for_the_pair_it_shows() {
        let tiers = [10, 60, 300, 3600];
        let ask = |asset: Option<&str>, secs: Option<&str>| demand_pair(asset.map(String::from), secs.map(String::from), &tiers, 60);
        assert_eq!(ask(Some("BTC"), Some("10")), Ok(("BTC".to_string(), 10)));
        assert_eq!(ask(Some("eth"), Some("3600")), Ok(("ETH".to_string(), 3600)));
        // a page from before the pairs names neither: SOL at the default length
        assert_eq!(ask(None, None), Ok(("SOL".to_string(), 60)));
        assert_eq!(ask(Some("BTC"), None), Ok(("BTC".to_string(), 60)));
        assert_eq!(ask(None, Some("300")), Ok(("SOL".to_string(), 300)));
        // a length that is not offered, an asset there is no round on: said, and nothing is stamped
        assert_eq!(ask(Some("BTC"), Some("7")).unwrap_err().0, 400);
        assert_eq!(ask(Some("BTC"), Some("ten")).unwrap_err().0, 400);
        assert_eq!(ask(Some("DOGE"), Some("10")).unwrap_err().0, 400);
    }

    #[test]
    fn each_pair_has_its_own_stamp_on_file() {
        let path = std::env::temp_dir().join(format!("vsm-node-pairs-{:016x}.json", rand_u64()));
        let n = Node { pairs_file: Some(path.clone()), ..Default::default() };
        let on_file = || serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap();
        assert!(stamp_pair(&n, "BTC", 10, 1000));
        assert_eq!(on_file(), json!({"BTC:10": 1000}));
        // another pair a second later is written at once, with what is known of the first
        assert!(stamp_pair(&n, "SOL", 60, 1001));
        assert_eq!(on_file(), json!({"BTC:10": 1000, "SOL:60": 1001}));
        // the same pair within three seconds: remembered, not written
        assert!(!stamp_pair(&n, "BTC", 10, 1002));
        assert_eq!(on_file(), json!({"BTC:10": 1000, "SOL:60": 1001}));
        assert!(stamp_pair(&n, "BTC", 10, 1003));
        assert_eq!(on_file(), json!({"BTC:10": 1003, "SOL:60": 1001}));
        // a request slower to get here does not turn a stamp back
        assert!(!stamp_pair(&n, "BTC", 10, 1001));
        assert_eq!(n.pairs.lock().unwrap()["BTC:10"].0, 1003);
        // a pair nobody asked for in an hour leaves the file
        assert!(stamp_pair(&n, "BTC", 10, 1001 + 3600));
        assert_eq!(on_file(), json!({"BTC:10": 4601}));
        std::fs::remove_file(&path).unwrap();
        // no file to write: kept in memory all the same
        let n = node();
        assert!(!stamp_pair(&n, "ETH", 300, 1000));
        assert_eq!(n.pairs.lock().unwrap()["ETH:300"].0, 1000);
    }
}
