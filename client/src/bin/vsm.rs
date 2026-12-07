//! `vsm`: drive the Vineland sealed forecast market (v2) on devnet.
//!
//!   vsm setup [--members N]                         fresh test dollar, pool, N deposited notes
//!   vsm add-members --n N                           N more deposited notes in the same pool
//!   vsm resolver                                    FN-DSA-512 resolver key for this program (key reused from disk)
//!   vsm create --question <q> (--close-in <min> | --close-at <unix>) [--deadline-in <min>] [--window <min>] [--price-open <P>] [--asset A]
//!   vsm bet --market <pk> (--side yes|no | --commitment <C>) [--fast] [--progress-json]
//!   vsm resolve --market <pk> --outcome yes|no [--price-close <x>] [--source <s>]
//!   vsm reveal --market <pk> [--ticket <C> | --commitment <C> --side yes|no --salt <hex> --key-hash <hex>]
//!   vsm destination --owner <wallet>                the owner's token account of the pool mint (created if missing)
//!   vsm claim --market <pk> [--ticket <C>] [--to <wallet>] | --commitment <C> --destination <ta> --vk <hex> --sig <hex>
//!   vsm refund --market <pk> [--ticket <C>] [--to <wallet>] | --commitment <C> --side --salt --key-hash --destination --vk --sig
//!   vsm sweep --market <pk>
//!   vsm status --market <pk> [--json] [--public]
//!   vsm markets                                     every v2 market made here, public view (JSON)
//!   vsm ticket --market <pk> --commitment <C>       {state, key_hash} read from chain (JSON)
//!   vsm tickets --market <pk>                       every ticket of a market, newest first (JSON)
//!   vsm price [--asset A] | vsm price-history [--asset A] --from <unix> --to <unix>   A/USD, A = SOL|BTC|ETH (JSON)
//!   vsm oracle [--once]                             hourly SOL, BTC, ETH markets: create, resolve with Falcon, pay local winners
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
use solana_sdk::program_pack::Pack;
use solana_sdk::{
    instruction::Instruction,
    pubkey::Pubkey,
    signature::{read_keypair_file, write_keypair_file, Keypair, Signature, Signer},
    system_instruction,
};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use vineland_client::market::{self as mk, MarketState, MyTicket, TicketSecret, TicketState};
use vineland_client::v2::{self, allow_ix, deposit_ix, insert_ixs, token_account_ixs, withdraw_ix, Rpc, VERIFIER_ID};
use vineland_client::{prove_withdraw_bound, staged_withdraw_txs, tree_from_deposits, Note};
use riverrun_m31_verifier::client as staged_client;

const NOTE: u64 = 1_000_000;
const FEE_BPS: u16 = 197;
const K_MIN: u32 = 3;
/// Oracle markets: the reveal window and how long before the close a new one opens.
const ORACLE_WINDOW_MIN: i64 = 10;
const ORACLE_DEADLINE_MIN: i64 = 24 * 60;
const ORACLE_MIN_OPEN_SECS: i64 = 20 * 60;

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
}

impl MarketEntry {
    fn asset(&self) -> &str {
        self.asset.as_deref().unwrap_or("SOL")
    }
}

/// (symbol, CoinGecko id, Binance USDT pair) for every asset the oracle lists.
const ASSETS: [(&str, &str, &str); 3] = [("SOL", "solana", "SOLUSDT"), ("BTC", "bitcoin", "BTCUSDT"), ("ETH", "ethereum", "ETHUSDT")];
/// The oracle opens no new market while the operator (who pays market rent) holds less.
const ORACLE_MIN_OPERATOR_LAMPORTS: u64 = 30_000_000;

fn asset_info(sym: &str) -> (&'static str, &'static str, &'static str) {
    ASSETS
        .iter()
        .copied()
        .find(|(s, _, _)| s.eq_ignore_ascii_case(sym))
        .unwrap_or_else(|| die(&format!("unknown asset {sym}: one of SOL, BTC, ETH")))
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
fn rpc() -> Rpc {
    let url = std::env::var("VINELAND_RPC").unwrap_or_else(|_| "https://api.devnet.solana.com".into());
    let r = Rpc::new(&url);
    r.refuse_mainnet().expect("devnet only");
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
        "resolver" => resolver(),
        "create" => {
            let close_at = match (arg(&a, "--close-at"), arg(&a, "--close-in")) {
                (Some(t), _) => t.parse().unwrap(),
                (None, Some(m)) => now() + m.parse::<i64>().unwrap() * 60,
                _ => die("--close-at <unix> or --close-in <min>"),
            };
            create(
                &need(&a, "--question"),
                close_at,
                arg(&a, "--deadline-in").map(|n| n.parse().unwrap()).unwrap_or(24 * 60) * 60,
                arg(&a, "--window").map(|n| n.parse().unwrap()).unwrap_or(60) * 60,
                arg(&a, "--price-open").map(|p| p.parse().unwrap()),
                arg(&a, "--asset").map(|x| asset_info(&x).0.to_string()),
            );
        }
        "bet" => {
            let how = match (arg(&a, "--side"), arg(&a, "--commitment")) {
                (Some(s), None) => Bet::Local(side_arg(&s)),
                (None, Some(c)) => Bet::Relay(h32(&c, "commitment")),
                _ => die("exactly one of --side or --commitment"),
            };
            if flag(&a, "--fast") {
                bet_fast(&market(), how, flag(&a, "--progress-json"))
            } else {
                bet(&market(), how, flag(&a, "--progress-json"))
            }
        }
        "resolve" => resolve(&market(), side_arg(&need(&a, "--outcome")), arg(&a, "--price-close").map(|p| p.parse().unwrap())),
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
        "markets" => markets(),
        "ticket" => ticket(&market(), &h32(&need(&a, "--commitment"), "commitment")),
        "tickets" => tickets(&market()),
        "price" => price(asset_info(&arg(&a, "--asset").unwrap_or_else(|| "SOL".into())).0),
        "price-history" => price_history(
            asset_info(&arg(&a, "--asset").unwrap_or_else(|| "SOL".into())).0,
            need(&a, "--from").parse().unwrap_or_else(|_| die("--from must be unix seconds")),
            need(&a, "--to").parse().unwrap_or_else(|_| die("--to must be unix seconds")),
        ),
        "oracle" => oracle(flag(&a, "--once")),
        "close-buffer" => close_buffer(&pkey(&need(&a, "--buffer"))),
        _ => {
            eprintln!("{}", include_str!("vsm.rs").lines().skip(2).take(19).map(|l| l.trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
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

fn create(question: &str, close_ts: i64, deadline_secs: i64, window_secs: i64, price_open: Option<f64>, asset: Option<String>) -> Pubkey {
    let r = rpc();
    let s = load();
    let operator = key(&s.operator);
    let oracle = key(s.oracle.as_ref().unwrap_or_else(|| die("run `vsm resolver` first")));
    let qh: [u8; 32] = Sha256::digest(question.as_bytes()).into();
    let id = with_state(|s| s.markets.iter().map(|e| e.market_id).max().unwrap_or(0) + 1);
    let ix = mk::create_market_ix(
        &operator.pubkey(),
        id,
        qh,
        close_ts,
        close_ts + deadline_secs,
        window_secs,
        &pkey(&s.pool),
        &pkey(&s.mint),
        &pkey(&s.treasury),
        &mk::resolver_address(&oracle.pubkey()),
    );
    land(&r, "create market", &[ix], &operator, &[]);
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
        })
    });
    println!("market {m}");
    m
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

/// The fast path: one transaction. The operator mints this ticket's play
/// money to the relayer and the program moves it into the pot, sealed under
/// the commitment. No STARK, so the funding wallet (the relayer's) is visible;
/// the side is not, and the payout still needs the bettor's Falcon signature.
fn bet_fast(market: &Pubkey, how: Bet, json: bool) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let operator = key(&s.operator);
    let mint = pkey(&s.mint);
    let m = market_state(&r, market);
    if m.phase != 0 || now() >= m.close_ts {
        progress(json, "failed", 0, 0);
        die("this market is closed for bets");
    }
    progress(json, "opening", 0, 0);
    let c = new_commitment(&r, market, how, json);
    let funding = destination(&r, &s, &relayer.pubkey());
    let ixs = [
        spl_token::instruction::mint_to(&spl_token::id(), &mint, &funding, &operator.pubkey(), &[], m.ticket_amount).unwrap(),
        mk::bet_direct_ix(&relayer.pubkey(), market, &mint, &c, &funding, &relayer.pubkey()),
    ];
    progress(json, "sealing", 0, 1);
    let sig = land(&r, "sealed bet (one transaction)", &ixs, &relayer, &[&operator]);
    if json {
        println!("{}", serde_json::json!({"stage": "done", "landed": 1, "total": 1, "signature": sig.to_string()}));
    }
    println!("ticket {}", hex::encode(c));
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

fn resolve(market: &Pubkey, outcome: u8, price_close: Option<f64>) {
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
        }
    });
    println!("{tx}");
}

fn my_tickets<'a>(s: &'a State, market: &Pubkey) -> Vec<(usize, &'a TicketSecret)> {
    s.tickets.iter().enumerate().filter(|(_, t)| t.market == market.to_string() && t.is_v2()).collect()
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

/// The bettor's FN-DSA-512 key goes on chain (one transaction) the first time it is paid.
fn ensure_bettor_key(r: &Rpc, relayer: &Keypair, vk: &[u8]) {
    if r.client.get_account(&mk::bettor_key_address(&mk::key_hash(vk))).is_err() {
        land(r, "register bettor FN-DSA-512 key", &[mk::register_bettor_key_ix(&relayer.pubkey(), vk)], relayer, &[]);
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
        let sk = hex::decode(t.sk.as_ref().unwrap()).unwrap();
        let vk = hex::decode(t.vk.as_ref().unwrap()).unwrap();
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
    let st = mk::status(market, &m, &e.question, e.resolve_sig.clone(), (e.price_open, e.price_close), now(), mine);
    if json {
        println!("{}", serde_json::to_string_pretty(&st).unwrap());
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

/// Every market made here that belongs to this program version, newest close
/// first, in the public view (no side of any ticket). One RPC round trip.
fn markets() {
    let r = rpc();
    let s = load();
    let keys: Vec<Pubkey> = s.markets.iter().map(|e| pkey(&e.market)).collect();
    let mut out = vec![];
    for (chunk_keys, chunk) in keys.chunks(100).zip(s.markets.chunks(100)) {
        let accts = r.client.get_multiple_accounts(chunk_keys).unwrap_or_else(|e| die(&format!("rpc: {e}")));
        for ((k, e), a) in chunk_keys.iter().zip(chunk).zip(accts) {
            let Some(a) = a.filter(|a| a.owner == mk::MARKET_ID) else { continue };
            let Some(m) = MarketState::parse(&a.data) else { continue };
            out.push((mk::status(k, &m, &e.question, e.resolve_sig.clone(), (e.price_open, e.price_close), now(), None), e.asset()));
        }
    }
    out.sort_by_key(|(st, _)| std::cmp::Reverse(st.close_ts));
    let out: Vec<serde_json::Value> = out
        .into_iter()
        .map(|(st, asset)| {
            let mut v = serde_json::to_value(st).unwrap();
            v["asset"] = asset.into();
            v
        })
        .collect();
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
        out.push(serde_json::json!({
            "commitment": hex::encode(t.commitment),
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

/// A/USD points between `from` and `to` (at most two hours), CoinGecko Pro
/// when its key is on this machine, the public API otherwise.
fn price_history(asset: &str, from: i64, to: i64) {
    if from >= to || to - from > 7200 || from <= 0 {
        die("need 0 < from < to and a window of at most 7200 s");
    }
    let (_, cg_id, _) = asset_info(asset);
    let http = http_client(15);
    let pro_key = coingecko_key();
    let path = format!("coins/{cg_id}/market_chart/range?vs_currency=usd&from={from}&to={to}");
    let (req, source) = match &pro_key {
        Some(k) => (http.get(format!("https://pro-api.coingecko.com/api/v3/{path}")).header("x-cg-pro-api-key", k), "coingecko-pro"),
        None => (http.get(format!("https://api.coingecko.com/api/v3/{path}")), "coingecko"),
    };
    let v: serde_json::Value = req
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .unwrap_or_else(|e| die(&format!("price history: {}", e.without_url())));
    let points: Vec<serde_json::Value> = v["prices"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| Some(serde_json::json!([p[0].as_f64()? as i64 / 1000, p[1].as_f64()?])))
                .collect()
        })
        .unwrap_or_default();
    println!("{}", serde_json::json!({"asset": asset, "points": points, "source": source}));
}

// ---- the hourly oracle ---------------------------------------------------------

/// USD spot for every listed asset in one CoinGecko call (Pro when the key is
/// on this machine), falling back to Binance's USDT pairs when CoinGecko fails.
/// Never fails silently: an asset missing from both sources is left out.
fn usd_prices() -> Result<(Vec<(&'static str, f64)>, &'static str), String> {
    let http = http_client(10);
    let ids = ASSETS.iter().map(|a| a.1).collect::<Vec<_>>().join(",");
    let url = format!("simple/price?ids={ids}&vs_currencies=usd&precision=2");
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
        let px: Vec<(&str, f64)> = ASSETS.iter().filter_map(|(sym, id, _)| Some((*sym, v[*id]["usd"].as_f64()?))).collect();
        if px.len() == ASSETS.len() {
            return Ok((px, source));
        }
    }
    let mut px = vec![];
    let mut errs = vec![];
    for (sym, _, pair) in ASSETS {
        match http
            .get(format!("https://api.binance.com/api/v3/ticker/price?symbol={pair}"))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json::<serde_json::Value>())
        {
            Ok(v) => match v["price"].as_str().and_then(|p| p.parse::<f64>().ok()) {
                Some(p) => px.push((sym, p)),
                None => errs.push(format!("{sym}: no price")),
            },
            Err(e) => errs.push(format!("{sym}: {}", e.without_url())),
        }
    }
    if px.is_empty() {
        return Err(format!("coingecko: {}; binance: {}", cg.err().unwrap_or_else(|| "incomplete".into()), errs.join(", ")));
    }
    Ok((px, "binance"))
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

fn oracle_question(asset: &str, p: f64, close_ts: i64) -> String {
    let label = utc_label(close_ts);
    let (date, time) = label.rsplit_once(' ').unwrap();
    format!("Will {asset}/USD be above ${p:.2} at {time} UTC on {date}?")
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

/// The next top of the hour at least ORACLE_MIN_OPEN_SECS away.
fn next_close(t: i64) -> i64 {
    let next = (t / 3600 + 1) * 3600;
    if next - t < ORACLE_MIN_OPEN_SECS {
        next + 3600
    } else {
        next
    }
}

/// Hourly markets "Will SOL/USD be above $P at HH:00 UTC?", P = the price when
/// the market opens. At the close the oracle observes the price, YES iff it is
/// strictly above P, and signs the outcome with its FN-DSA-512 key; the program
/// verifies that signature. Then it reveals and claims this machine's own
/// winning tickets and sweeps the dust once every revealed winner is paid.
fn oracle(once: bool) {
    let _only_one = file_lock("oracle.lock");
    loop {
        oracle_tick();
        if once {
            break;
        }
        std::thread::sleep(Duration::from_secs(20));
    }
}

fn oracle_tick() {
    let r = rpc();
    let s = load();
    let t = now();
    let state = |m: &str| r.client.get_account(&pkey(m)).ok().filter(|a| a.owner == mk::MARKET_ID).and_then(|a| MarketState::parse(&a.data));
    // One price read per tick, for every asset.
    let prices = usd_prices();
    let price_of = |asset: &str| -> Result<(f64, &'static str), String> {
        match &prices {
            Ok((px, src)) => px.iter().find(|(a, _)| *a == asset).map(|(_, p)| (*p, *src)).ok_or_else(|| format!("no {asset} price")),
            Err(e) => Err(e.clone()),
        }
    };

    // 1. resolve every closed oracle market
    for e in s.markets.iter().filter(|e| e.oracle && e.resolve_sig.is_none() && e.close_ts.is_some_and(|c| t >= c)) {
        let Some(m) = state(&e.market) else { continue };
        if m.phase != 0 || t > m.resolve_deadline_ts {
            continue;
        }
        let (Some(p), Ok((close, source))) = (e.price_open, price_of(e.asset())) else {
            eprintln!("oracle: no price for {}, retrying", e.market);
            continue;
        };
        let outcome = if close > p { "yes" } else { "no" };
        match sub(&["resolve", "--market", &e.market, "--outcome", outcome, "--price-close", &close.to_string()]) {
            Ok(tx) => log_oracle(serde_json::json!({
                "event": "resolve", "asset": e.asset(), "market": e.market, "question": e.question, "price_open": p, "price_close": close,
                "source": source, "close_ts": m.close_ts, "observed_ts": t, "outcome": outcome, "resolve_sig": tx,
            })),
            Err(err) => eprintln!("oracle: resolve {} failed: {err}", e.market),
        }
    }

    // 2. keep one market open per asset for the next close
    let close_ts = next_close(t);
    let operator = key(&s.operator).pubkey();
    let op_lamports = r.client.get_balance(&operator).unwrap_or(0);
    eprintln!("oracle tick {t}: operator {operator} holds {} SOL", op_lamports as f64 / 1e9);
    for (asset, _, _) in ASSETS {
        if s.markets.iter().any(|e| e.oracle && e.asset() == asset && e.close_ts == Some(close_ts)) {
            continue;
        }
        if op_lamports < ORACLE_MIN_OPERATOR_LAMPORTS {
            log_oracle(serde_json::json!({
                "event": "skip_create", "asset": asset, "close_ts": close_ts, "reason": "operator low on SOL", "operator_lamports": op_lamports,
            }));
            continue;
        }
        match price_of(asset) {
            Ok((p, source)) => {
                let p = (p * 100.0).round() / 100.0;
                let q = oracle_question(asset, p, close_ts);
                let args = [
                    "create", "--question", &q, "--close-at", &close_ts.to_string(), "--deadline-in", &ORACLE_DEADLINE_MIN.to_string(),
                    "--window", &ORACLE_WINDOW_MIN.to_string(), "--price-open", &p.to_string(), "--asset", asset,
                ];
                match sub(&args) {
                    Ok(out) => log_oracle(serde_json::json!({
                        "event": "create", "asset": asset, "market": out.trim_start_matches("market ").trim(), "question": q,
                        "price_open": p, "source": source, "opened_ts": t, "close_ts": close_ts,
                    })),
                    Err(err) => eprintln!("oracle: create {asset} failed: {err}"),
                }
            }
            Err(err) => eprintln!("oracle: no {asset} price to open a market: {err}"),
        }
    }

    // 3. this machine's own tickets on recent oracle markets
    for e in s.markets.iter().filter(|e| e.oracle && e.resolve_sig.is_some() && e.close_ts.is_some_and(|c| t - c < 48 * 3600)) {
        let Some(m) = state(&e.market) else { continue };
        if m.phase != 1 {
            continue;
        }
        let mine = s.tickets.iter().any(|tk| tk.market == e.market && tk.is_v2());
        if t < m.reveal_end_ts() {
            if mine {
                let _ = sub(&["reveal", "--market", &e.market]).map_err(|err| eprintln!("oracle: reveal {}: {err}", e.market));
            }
            continue;
        }
        if mine {
            let _ = sub(&["claim", "--market", &e.market]).map_err(|err| eprintln!("oracle: claim {}: {err}", e.market));
        }
        if state(&e.market).is_some_and(|m| m.claimed == m.winners) {
            match sub(&["sweep", "--market", &e.market]) {
                Ok(_) => log_oracle(serde_json::json!({"event": "sweep", "market": e.market})),
                Err(err) => eprintln!("oracle: sweep {}: {err}", e.market),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_labels() {
        assert_eq!(utc_label(0), "Jan 1, 1970 00:00");
        // 1796686142 = 20:29:02 BRT on Dec 7, 2026 (market 3's close) = 23:29:02 UTC
        assert_eq!(utc_label(1_796_686_142), "Dec 7, 2026 23:29");
        assert_eq!(oracle_question("SOL", 59.634, 1_796_688_000), "Will SOL/USD be above $59.63 at 00:00 UTC on Dec 8, 2026?");
        assert_eq!(oracle_question("BTC", 97_123.456, 1_796_688_000), "Will BTC/USD be above $97123.46 at 00:00 UTC on Dec 8, 2026?");
    }

    #[test]
    fn next_close_keeps_twenty_minutes_open() {
        let h = 1_796_688_000; // a top of the hour
        assert_eq!(next_close(h), h + 3600);
        assert_eq!(next_close(h + 39 * 60), h + 3600);
        assert_eq!(next_close(h + 41 * 60), h + 7200);
    }
}
