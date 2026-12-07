//! `vsm-node`: the bettor's local node for the sealed market app.
//!
//!   vsm-node [--bind 127.0.0.1:8788] [--dist ../app/dist]
//!
//! Serves the app build and the Task 7 API on one origin, local only:
//!   GET  /api/market/:pk          `vsm status --json` (with this machine's tickets)
//!   POST /api/market/:pk/bet      {side, tickets} -> {job}
//!   GET  /api/jobs/:id            {stage, landed, total, error?}
//!   POST /api/tickets/:c/reveal
//!   POST /api/tickets/:c/claim
//!
//! Every action runs the `vsm` binary next to this one, so the app and the CLI
//! drive the exact same code path. Job stages and landed counts are the lines
//! `vsm bet --progress-json` prints from the real staged-verification loop.
//! Mutating commands share one lock: they all write the same state file.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use tiny_http::{Header, Method, Request, Response, Server};

#[derive(Clone, Default)]
struct Job {
    stage: String,
    landed: usize,
    total: usize,
    error: Option<String>,
}

struct Node {
    vsm: PathBuf,
    dist: Option<PathBuf>,
    jobs: Mutex<HashMap<String, Job>>,
    busy: Mutex<()>,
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

fn state() -> Value {
    let p = PathBuf::from(std::env::var("HOME").unwrap()).join(".vineland/devnet/sealed/state.json");
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// The market a ticket belongs to, from this machine's own ticket secrets.
fn market_of(c: &str) -> Option<String> {
    state()["tickets"].as_array()?.iter().find(|t| t["commitment"] == c).and_then(|t| t["market"].as_str().map(String::from))
}

fn is_pubkey(s: &str) -> bool {
    (32..=44).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() && !"0OIl".contains(c))
}

fn market(node: &Node, pk: &str) -> Reply {
    match vsm(node, &["status", "--market", pk, "--json"]) {
        Ok(out) => match serde_json::from_str::<Value>(&out) {
            Ok(v) => (200, v),
            Err(e) => (500, json!({"error": format!("status output: {e}")})),
        },
        Err(e) => (502, json!({ "error": e })),
    }
}

fn bet(node: Arc<Node>, pk: &str, body: &str) -> Reply {
    let b: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let side = match b["side"].as_str() {
        Some(s @ ("yes" | "no")) => s.to_string(),
        _ => return (400, json!({"error": "side must be yes or no"})),
    };
    let tickets = b["tickets"].as_u64().unwrap_or(1).clamp(1, 4) as usize;
    let id = format!("{:016x}", rand_u64());
    node.jobs.lock().unwrap().insert(id.clone(), Job { stage: "opening".into(), ..Default::default() });
    let (pk, jid) = (pk.to_string(), id.clone());
    std::thread::spawn(move || {
        let _held = node.busy.lock().unwrap();
        let set = |f: &dyn Fn(&mut Job)| f(node.jobs.lock().unwrap().get_mut(&jid).unwrap());
        for k in 0..tickets {
            let child = Command::new(&node.vsm)
                .args(["bet", "--market", &pk, "--side", &side, "--progress-json"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => return set(&|j| (j.stage, j.error) = ("failed".into(), Some(format!("run vsm: {e}")))),
            };
            for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
                let Ok(p) = serde_json::from_str::<Value>(&line) else { continue };
                let (landed, per) = (p["landed"].as_u64().unwrap_or(0) as usize, p["total"].as_u64().unwrap_or(0) as usize);
                let stage = p["stage"].as_str().unwrap_or("").to_string();
                set(&|j| {
                    // "done" only after the last ticket; earlier ones keep the job sealing.
                    j.stage = if stage == "done" && k + 1 < tickets { "sealing".into() } else { stage.clone() };
                    if per > 0 {
                        j.total = per * tickets;
                        j.landed = per * k + landed;
                    }
                });
            }
            let mut err = String::new();
            let _ = child.stderr.take().unwrap().read_to_string(&mut err);
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            if !ok {
                let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("bet failed").trim().to_string();
                return set(&|j| (j.stage, j.error) = ("failed".into(), Some(last.clone())));
            }
        }
    });
    (200, json!({ "job": id }))
}

fn ticket_action(node: &Node, c: &str, action: &str) -> Reply {
    let Some(m) = market_of(c) else { return (404, json!({"error": "no ticket with that commitment on this node"})) };
    let Ok(_held) = node.busy.try_lock() else { return (409, json!({"error": "a bet is still sealing on this node; try again when it is done"})) };
    match vsm(node, &[action, "--market", &m, "--ticket", c]) {
        Ok(_) => {
            let (code, v) = market(node, &m);
            let t = v["my_tickets"].as_array().and_then(|ts| ts.iter().find(|t| t["commitment"] == c).cloned());
            (code, t.unwrap_or(v))
        }
        Err(e) => (409, json!({ "error": e })),
    }
}

fn rand_u64() -> u64 {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).expect("os randomness");
    u64::from_le_bytes(b)
}

fn respond_json(req: Request, (code, body): Reply) {
    let r = Response::from_string(body.to_string())
        .with_status_code(code)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1).cloned());
    let bind = arg("--bind").unwrap_or_else(|| "127.0.0.1:8788".into());
    let me = std::env::current_exe().expect("own path");
    let node = Arc::new(Node {
        vsm: me.with_file_name("vsm"),
        dist: arg("--dist").map(PathBuf::from),
        jobs: Mutex::new(HashMap::new()),
        busy: Mutex::new(()),
    });
    assert!(node.vsm.is_file(), "vsm binary not found next to vsm-node: {}", node.vsm.display());
    let server = Server::http(&bind).unwrap_or_else(|e| panic!("bind {bind}: {e}"));
    eprintln!("vsm-node on http://{bind}");
    for mut req in server.incoming_requests() {
        let url = req.url().split('?').next().unwrap_or("").to_string();
        if !url.starts_with("/api/") {
            serve_static(req, &node.dist, &url);
            continue;
        }
        let mut body = String::new();
        let _ = req.as_reader().take(4096).read_to_string(&mut body);
        let parts: Vec<&str> = url.trim_start_matches("/api/").split('/').collect();
        let reply = match (req.method(), parts.as_slice()) {
            (Method::Get, ["market", pk]) if is_pubkey(pk) => market(&node, pk),
            (Method::Post, ["market", pk, "bet"]) if is_pubkey(pk) => bet(node.clone(), pk, &body),
            (Method::Get, ["jobs", id]) => match node.jobs.lock().unwrap().get(*id) {
                Some(j) => (200, json!({"stage": j.stage, "landed": j.landed, "total": j.total, "error": j.error})),
                None => (404, json!({"error": "unknown job"})),
            },
            (Method::Post, ["tickets", c, a @ ("reveal" | "claim")]) if c.len() == 64 && c.chars().all(|x| x.is_ascii_hexdigit()) => {
                ticket_action(&node, c, a)
            }
            _ => (404, json!({"error": "no such endpoint"})),
        };
        respond_json(req, reply);
    }
}
