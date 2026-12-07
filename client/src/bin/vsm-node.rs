//! `vsm-node`: the relay node for the sealed market (v2). It can be public (ngrok):
//! it never holds a bettor's side, salt or key, and it cannot redirect a payout,
//! because the program pays only to a destination the bettor's FN-DSA-512 key signed.
//!
//!   vsm-node [--bind 127.0.0.1:8788] [--dist ../app/dist] [--allow-origin *] [--max-queue 6]
//!
//!   GET  /api/health                      {ok, program, queue, unspent_notes}
//!   GET  /api/markets                     every v2 market, public view (cached 5 s)
//!   GET  /api/market/:pk                  one market, public view
//!   POST /api/market/:pk/bet              {commitment} -> {job, position}   FIFO, one bet at a time
//!   GET  /api/jobs/:id                    {stage, landed, total, position, error}
//!   GET  /api/tickets/:c?market=<pk>      {state, key_hash}
//!   POST /api/destination                 {owner} -> {destination}   the owner's token account of the pool mint
//!   POST /api/tickets/:c/reveal           {market, side, salt, key_hash} -> {tx}
//!   POST /api/tickets/:c/claim            {market, destination, vk, sig} -> {tx}
//!   POST /api/tickets/:c/refund           {market, side, salt, key_hash, destination, vk, sig} -> {tx}
//!   POST /api/tickets/:c/autocollect      {market, round, ciphertext} -> {ok}   a payout bundle
//!        timelock-encrypted (drand quicknet, tlock) to the market's close; bot/autocollect.mjs
//!        opens it after the round, reveals a winner and claims. Nobody can open it before.
//!   GET  /api/tickets/:c/autocollect      {state: none|waiting|revealed|paid|lost|failed, ...}
//!
//! Every action runs the `vsm` binary next to this one, so the app and the CLI
//! drive the exact same code path, and `vsm` refuses a relay the program would
//! refuse before it spends a fee. Job stages and landed counts are the lines
//! `vsm bet --progress-json` prints from the real staged-verification loop.

use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Method, Request, Response, Server};

/// One sealed bet took 16:26:39 -> 16:38:13 on devnet (07/12): ~11.5 min. A bet
/// must seal before its market closes, so a queue slot is budgeted at 13 min.
const BET_SECS: i64 = 13 * 60;
const MAX_BODY: usize = 24 * 1024;
/// A payout bundle (vk + Falcon signature + reveal secrets) armored by tlock is ~6 KiB.
const MAX_CIPHERTEXT: usize = 16 * 1024;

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
}

struct Node {
    vsm: PathBuf,
    dist: Option<PathBuf>,
    origin: String,
    max_queue: usize,
    jobs: Mutex<HashMap<String, Job>>,
    queue: Mutex<VecDeque<String>>,
    wake: Condvar,
    markets_cache: Mutex<Option<(Instant, Value)>>,
    /// Read-only views (price, price history, ticket lists), keyed by request.
    cache: Mutex<HashMap<String, (Instant, Value)>>,
}

type Reply = (u16, Value);

fn vsm(node: &Node, args: &[&str]) -> Result<String, String> {
    let out = Command::new(&node.vsm).args(args).output().map_err(|e| format!("run vsm: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("vsm failed").trim().to_string())
    }
}

fn vsm_json(node: &Node, args: &[&str]) -> Reply {
    match vsm(node, args) {
        Ok(out) => match serde_json::from_str::<Value>(&out) {
            Ok(v) => (200, v),
            Err(e) => (500, json!({"error": format!("vsm output: {e}")})),
        },
        Err(e) => (502, json!({ "error": e })),
    }
}

/// A refused relay (bad signature, wrong window, ...) is the client's 409; the rest is ours.
fn vsm_tx(node: &Node, args: &[&str]) -> Reply {
    match vsm(node, args) {
        Ok(out) => (200, json!({"tx": out.lines().last().unwrap_or("").trim()})),
        Err(e) if e.contains("FAIL") || e.starts_with("run vsm") => (502, json!({ "error": e })),
        Err(e) => (409, json!({ "error": e })),
    }
}

fn state() -> Value {
    let p = PathBuf::from(std::env::var("HOME").unwrap()).join(".vineland/devnet/sealed/state.json");
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

fn is_pubkey(s: &str) -> bool {
    (32..=44).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() && !"0OIl".contains(c))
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
    if let Some((at, v)) = node.markets_cache.lock().unwrap().as_ref() {
        if at.elapsed() < Duration::from_secs(5) {
            return (200, v.clone());
        }
    }
    let (code, v) = vsm_json(node, &["markets"]);
    if code == 200 {
        *node.markets_cache.lock().unwrap() = Some((Instant::now(), v.clone()));
    }
    (code, v)
}

/// A successful reply for `key`, reused for `ttl`; errors are never cached.
fn cached(node: &Node, key: String, ttl: Duration, f: impl FnOnce() -> Reply) -> Reply {
    if let Some((at, v)) = node.cache.lock().unwrap().get(&key) {
        if at.elapsed() < ttl {
            return (200, v.clone());
        }
    }
    let (code, v) = f();
    if code == 200 {
        let mut c = node.cache.lock().unwrap();
        c.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(600));
        c.insert(key, (Instant::now(), v.clone()));
    }
    (code, v)
}

const ASSETS: [&str; 3] = ["SOL", "BTC", "ETH"];

/// `?asset=` (default SOL), upper-cased, or the 400 to send.
fn asset_param(a: Option<String>) -> Result<String, Reply> {
    let a = a.unwrap_or_else(|| "SOL".into()).to_ascii_uppercase();
    if ASSETS.contains(&a.as_str()) {
        Ok(a)
    } else {
        Err((400, json!({"error": "asset must be SOL, BTC or ETH"})))
    }
}

fn price(node: &Node, asset: Option<String>) -> Reply {
    let a = match asset_param(asset) {
        Ok(a) => a,
        Err(r) => return r,
    };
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
    cached(node, format!("hist:{a}:{}:{}", from / 60, to / 60), Duration::from_secs(60), || {
        vsm_json(node, &["price-history", "--asset", &a, "--from", &from.to_string(), "--to", &to.to_string()])
    })
}

fn queue_bet(node: &Arc<Node>, pk: &str, body: &Value) -> Reply {
    let c = match field(body, "commitment", |s| is_hex(s, 32)) {
        Ok(c) => c.to_lowercase(),
        Err(r) => return r,
    };
    let (code, m) = vsm_json(node, &["status", "--market", pk, "--json", "--public"]);
    if code != 200 {
        return (code, m);
    }
    if m["phase"] != "open" {
        return (409, json!({"error": "this market is closed for bets"}));
    }
    let close_ts = m["close_ts"].as_i64().unwrap_or(0);
    // "fast" (default): one transaction, starts now. "max": the STARK path, queued.
    let fast = match body["mode"].as_str() {
        None | Some("fast") => true,
        Some("max") => false,
        Some(_) => return (400, json!({"error": "mode must be \"fast\" or \"max\""})),
    };
    if fast {
        if now() + 30 > close_ts {
            return (409, json!({"error": "too late to bet on this market; bet on the next one", "close_ts": close_ts}));
        }
        let mut jobs = node.jobs.lock().unwrap();
        if jobs.values().any(|j| j.commitment == c && j.error.is_none()) {
            return (409, json!({"error": "this commitment is already placed"}));
        }
        let id = format!("{:016x}", rand_u64());
        jobs.insert(id.clone(), Job { market: pk.into(), commitment: c, stage: "opening".into(), fast: true, ..Default::default() });
        drop(jobs);
        let (n, job) = (node.clone(), id.clone());
        std::thread::spawn(move || run_job(&n, &job, true));
        return (200, json!({ "job": id, "position": 0, "mode": "fast" }));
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
        run_job(&node, &id, false);
    }
}

/// Runs one `vsm bet` for a job and mirrors its progress lines into the job.
fn run_job(node: &Node, id: &str, fast: bool) {
    let job = node.jobs.lock().unwrap()[id].clone();
        let set = |f: &dyn Fn(&mut Job)| f(node.jobs.lock().unwrap().get_mut(id).unwrap());
        set(&|j| j.stage = "opening".into());
        let mut args = vec!["bet", "--market", &job.market, "--commitment", &job.commitment, "--progress-json"];
        if fast {
            args.push("--fast");
        }
        let child = Command::new(&node.vsm)
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                set(&|j| (j.stage, j.error) = ("failed".into(), Some(format!("run vsm: {e}"))));
                return;
            }
        };
        let stderr = child.stderr.take().unwrap();
        let err_reader = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = BufReader::new(stderr).read_to_string(&mut s);
            s
        });
        for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
            let Ok(p) = serde_json::from_str::<Value>(&line) else { continue };
            let stage = p["stage"].as_str().unwrap_or("").to_string();
            let (landed, total) = (p["landed"].as_u64().unwrap_or(0) as usize, p["total"].as_u64().unwrap_or(0) as usize);
            let sig = p["signature"].as_str().map(String::from);
            set(&|j| {
                j.stage = stage.clone();
                if sig.is_some() {
                    j.signature = sig.clone();
                }
                if total > 0 {
                    (j.landed, j.total) = (landed, total);
                }
            });
        }
        let err = err_reader.join().unwrap_or_default();
        if !child.wait().map(|s| s.success()).unwrap_or(false) {
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("bet failed").trim().to_string();
            set(&|j| (j.stage, j.error) = ("failed".into(), Some(last.clone())));
        }
        node.markets_cache.lock().unwrap().take();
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
            "commitment": j.commitment, "market": j.market, "signature": j.signature,
            "mode": if j.fast { "fast" } else { "max" },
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
        Ok(vsm_tx(node, &["reveal", "--market", m, "--commitment", c, "--side", side, "--salt", salt, "--key-hash", kh]))
    })();
    r.unwrap_or_else(|e| e)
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
        Ok(vsm_tx(node, &args))
    })();
    r.unwrap_or_else(|e| e)
}

fn destination(node: &Node, b: &Value) -> Reply {
    match field(b, "owner", is_pubkey) {
        Ok(owner) => match vsm(node, &["destination", "--owner", owner]) {
            Ok(out) => (200, json!({"token_account": out.trim()})),
            Err(e) => (502, json!({ "error": e })),
        },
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
    (200, json!({"ok": true, "program": vineland_client::market::MARKET_ID.to_string(), "queue": queue, "unspent_notes": unspent}))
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
    let parts: Vec<&str> = url.trim_start_matches("/api/").trim_end_matches('/').split('/').collect();
    let post = *req.method() == Method::Post;
    if post && !body.is_object() {
        return respond_json(&node, req, (400, json!({"error": "body must be a JSON object"})));
    }
    let reply = match (req.method(), parts.as_slice()) {
        (Method::Get, ["health"]) => health(&node),
        (Method::Get, ["markets"]) => markets(&node),
        (Method::Get, ["price"]) => price(&node, q("asset")),
        (Method::Get, ["price", "history"]) => price_history(&node, q("asset"), q("from"), q("to")),
        (Method::Get, ["market", pk, "tickets"]) if is_pubkey(pk) => {
            cached(&node, format!("tickets:{pk}"), Duration::from_secs(5), || vsm_json(&node, &["tickets", "--market", pk]))
        }
        (Method::Get, ["market", pk]) if is_pubkey(pk) => vsm_json(&node, &["status", "--market", pk, "--json", "--public"]),
        (Method::Post, ["market", pk, "bet"]) if is_pubkey(pk) => queue_bet(&node, pk, &body),
        (Method::Get, ["jobs", id]) => job_view(&node, id),
        (Method::Get, ["tickets", c]) if is_hex(c, 32) => match q("market").filter(|m| is_pubkey(m)) {
            Some(m) => vsm_json(&node, &["ticket", "--market", &m, "--commitment", &c.to_lowercase()]),
            None => (400, json!({"error": "?market=<pubkey> required"})),
        },
        (Method::Post, ["destination"]) => destination(&node, &body),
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
    let me = std::env::current_exe().expect("own path");
    let node = Arc::new(Node {
        vsm: me.with_file_name("vsm"),
        dist: arg("--dist").map(PathBuf::from),
        origin: arg("--allow-origin").unwrap_or_else(|| "*".into()),
        max_queue: arg("--max-queue").map(|n| n.parse().expect("--max-queue")).unwrap_or(6),
        jobs: Mutex::new(HashMap::new()),
        queue: Mutex::new(VecDeque::new()),
        wake: Condvar::new(),
        markets_cache: Mutex::new(None),
        cache: Mutex::new(HashMap::new()),
    });
    assert!(node.vsm.is_file(), "vsm binary not found next to vsm-node: {}", node.vsm.display());
    let server = Server::http(&bind).unwrap_or_else(|e| panic!("bind {bind}: {e}"));
    eprintln!("vsm-node on http://{bind}");
    let w = node.clone();
    std::thread::spawn(move || worker(w));
    for req in server.incoming_requests() {
        let n = node.clone();
        // A relayed claim waits on two confirmations; it must not stall status polls.
        std::thread::spawn(move || handle(n, req));
    }
}
