//! `vsm`: drive the Vineland sealed forecast market on devnet.
//!
//!   vsm setup [--members N]                         fresh test dollar, pool, N deposited notes
//!   vsm resolver                                    FN-DSA-512 resolver key: keygen, register, lock
//!   vsm create --question <text> --close-in <min> [--deadline-in <min>] [--window <min>]
//!   vsm bet --market <pk> --side yes|no [--progress-json]
//!   vsm resolve --market <pk> --outcome yes|no
//!   vsm reveal --market <pk> [--ticket <C>]         reveal this machine's winning tickets
//!   vsm claim --market <pk> [--ticket <C>]          pay this machine's revealed tickets
//!   vsm sweep --market <pk>
//!   vsm status --market <pk> [--json] [--public]
//!   vsm close-buffer --buffer <pk>                  rent back from a bet interrupted mid-verification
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
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use vineland_client::market::{self as mk, MarketState, MyTicket, TicketSecret, TicketState};
use vineland_client::v2::{self, allow_ix, deposit_ix, insert_ixs, token_account_ixs, withdraw_ix, Rpc, VERIFIER_ID};
use vineland_client::{prove_withdraw_bound, staged_withdraw_txs, tree_from_deposits, Note};
use riverrun_m31_verifier::client as staged_client;

const NOTE: u64 = 1_000_000;
const FEE_BPS: u16 = 197;
const K_MIN: u32 = 3;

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
    s.parse().unwrap_or_else(|_| panic!("not a pubkey: {s}"))
}
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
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
        Err(e) => {
            eprintln!("  {label:<44} FAIL {}", v2::explain(e.lines().next().unwrap_or("")));
            std::process::exit(1);
        }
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
fn side_arg(s: &str) -> u8 {
    match s {
        "yes" => 1,
        "no" => 0,
        _ => {
            eprintln!("side/outcome must be yes or no");
            std::process::exit(2)
        }
    }
}
fn progress(json: bool, stage: &str, landed: usize, total: usize) {
    if json {
        println!("{}", serde_json::json!({"stage": stage, "landed": landed, "total": total}));
    }
}
fn market_state(r: &Rpc, m: &Pubkey) -> MarketState {
    let d = r.client.get_account_data(m).expect("market account");
    MarketState::parse(&d).expect("not a sealed market")
}
fn entry<'a>(s: &'a State, m: &Pubkey) -> &'a MarketEntry {
    s.markets.iter().find(|e| e.market == m.to_string()).expect("market not created from this machine")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("help");
    let cmd = if args.iter().any(|a| a == "--help" || a == "-h") { "help" } else { cmd };
    match cmd {
        "setup" => setup(arg(&args, "--members").map(|n| n.parse().unwrap()).unwrap_or(4)),
        "resolver" => resolver(),
        "create" => create(
            &need(&args, "--question"),
            need(&args, "--close-in").parse().unwrap(),
            arg(&args, "--deadline-in").map(|n| n.parse().unwrap()).unwrap_or(24 * 60),
            arg(&args, "--window").map(|n| n.parse().unwrap()).unwrap_or(60),
        ),
        "bet" => bet(&pkey(&need(&args, "--market")), side_arg(&need(&args, "--side")), args.iter().any(|a| a == "--progress-json")),
        "resolve" => resolve(&pkey(&need(&args, "--market")), side_arg(&need(&args, "--outcome"))),
        "reveal" => reveal(&pkey(&need(&args, "--market")), arg(&args, "--ticket")),
        "claim" => claim(&pkey(&need(&args, "--market")), arg(&args, "--ticket")),
        "sweep" => sweep(&pkey(&need(&args, "--market"))),
        "status" => status(&pkey(&need(&args, "--market")), args.iter().any(|a| a == "--json"), args.iter().any(|a| a == "--public")),
        "close-buffer" => close_buffer(&pkey(&need(&args, "--buffer"))),
        _ => {
            eprintln!("{}", include_str!("vsm.rs").lines().skip(2).take(11).map(|l| l.trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
            std::process::exit(if cmd == "help" || cmd == "--help" { 0 } else { 2 })
        }
    }
}

/// A fresh test dollar, treasury and pool, and `n` members who each deposit one note.
fn setup(n: usize) {
    let r = rpc();
    let mut s = load();
    assert!(s.pool.is_empty(), "already set up (state.json has a pool)");
    let home = std::env::var("HOME").unwrap();
    let payer = key(&format!("{home}/.config/solana/id.json"));
    let (operator, op_path) = new_key("operator");
    let (relayer, rl_path) = new_key("relayer");
    let mint = Keypair::new();
    let treasury = Keypair::new();
    let pool = v2::pool_address(&operator.pubkey(), &mint.pubkey());
    let ta_rent = r.client.get_minimum_balance_for_rent_exemption(165).unwrap();
    let mint_rent = r.client.get_minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN).unwrap();

    let members: Vec<(Keypair, String)> = (0..n).map(|i| new_key(&format!("member{i}"))).collect();
    let mut fund = vec![
        system_instruction::transfer(&payer.pubkey(), &operator.pubkey(), 150_000_000),
        system_instruction::transfer(&payer.pubkey(), &relayer.pubkey(), 1_700_000_000),
    ];
    for (m, _) in &members {
        fund.push(system_instruction::transfer(&payer.pubkey(), &m.pubkey(), 10_000_000));
    }
    land(&r, "fund operator, relayer, members", &fund, &payer, &[]);

    let mut ixs = vec![
        system_instruction::create_account(&operator.pubkey(), &mint.pubkey(), mint_rent, spl_token::state::Mint::LEN as u64, &spl_token::id()),
        spl_token::instruction::initialize_mint2(&spl_token::id(), &mint.pubkey(), &operator.pubkey(), None, 6).unwrap(),
    ];
    ixs.extend(token_account_ixs(&operator.pubkey(), &treasury.pubkey(), &mint.pubkey(), &operator.pubkey(), ta_rent));
    land(&r, "create test dollar + treasury", &ixs, &operator, &[&mint, &treasury]);
    land(&r, "initialize pool", &[v2::initialize_ix(&operator.pubkey(), &mint.pubkey(), &treasury.pubkey(), NOTE, FEE_BPS, K_MIN)], &operator, &[]);

    s.pool = pool.to_string();
    s.mint = mint.pubkey().to_string();
    s.treasury = treasury.pubkey().to_string();
    s.operator = op_path;
    s.relayer = rl_path;
    for (i, (m, path)) in members.iter().enumerate() {
        let note = Note::new(&pool);
        let ta = Keypair::new();
        let mut ixs = token_account_ixs(&operator.pubkey(), &ta.pubkey(), &mint.pubkey(), &m.pubkey(), ta_rent);
        ixs.push(spl_token::instruction::mint_to(&spl_token::id(), &mint.pubkey(), &ta.pubkey(), &operator.pubkey(), &[], NOTE).unwrap());
        land(&r, &format!("member {i}: token account + 1 test dollar"), &ixs, &operator, &[&ta]);
        land(&r, &format!("operator approves member {i}"), &[allow_ix(&pool, &operator.pubkey(), &m.pubkey())], &operator, &[]);
        land(&r, &format!("member {i} deposits one note"), &[deposit_ix(&pool, &mint.pubkey(), &m.pubkey(), &ta.pubkey(), note.commitment())], m, &[]);
        s.members.push(Member { keypair: path.clone(), token: ta.pubkey().to_string(), commitment: hex::encode(note.commitment()), note, spent: false });
        save(&s);
    }
    for (i, m) in s.members.iter().enumerate() {
        let c = m.note.commitment();
        for part in 0..3 {
            land(&r, &format!("fold leaf {i} ({}/3)", part + 1), &insert_ixs(&pool, c), &relayer, &[]);
        }
    }
    save(&s);
    println!("pool {pool}\nmint {}\nmembers {n}", mint.pubkey());
}

/// FN-DSA-512 resolver key: generated here, registered in two chunks, locked.
fn resolver() {
    let r = rpc();
    let mut s = load();
    assert!(s.resolver.is_none(), "resolver already registered");
    let operator = key(&s.operator);
    let (oracle, oracle_path) = new_key("oracle");
    let (sk, vk) = mk::falcon_keygen();
    let sk_path = dir().join("resolver-fndsa512.key");
    assert!(!sk_path.exists(), "refusing to overwrite {}", sk_path.display());
    std::fs::write(&sk_path, &sk).expect("write signing key");
    std::fs::write(dir().join("resolver-fndsa512.pub"), &vk).expect("write verifying key");
    land(&r, "fund oracle", &[system_instruction::transfer(&operator.pubkey(), &oracle.pubkey(), 20_000_000)], &operator, &[]);
    land(&r, "init resolver key", &[mk::init_resolver_key_ix(&oracle.pubkey())], &oracle, &[]);
    for (i, w) in mk::write_resolver_key_ixs(&oracle.pubkey(), &vk).into_iter().enumerate() {
        land(&r, &format!("write FN-DSA-512 key ({}/2)", i + 1), &[w], &oracle, &[]);
    }
    land(&r, "lock resolver key", &[mk::lock_resolver_key_ix(&oracle.pubkey())], &oracle, &[]);
    let resolver = mk::resolver_address(&oracle.pubkey());
    s.oracle = Some(oracle_path);
    s.resolver = Some(resolver.to_string());
    save(&s);
    println!("resolver {resolver}");
}

fn create(question: &str, close_in_min: i64, deadline_in_min: i64, window_min: i64) {
    let r = rpc();
    let mut s = load();
    let operator = key(&s.operator);
    let id = s.markets.len() as u64 + 1;
    let qh: [u8; 32] = Sha256::digest(question.as_bytes()).into();
    let t = now();
    let ix = mk::create_market_ix(
        &operator.pubkey(),
        id,
        qh,
        t + close_in_min * 60,
        t + deadline_in_min * 60,
        window_min * 60,
        &pkey(&s.pool),
        &pkey(&s.mint),
        &pkey(&s.treasury),
        &pkey(s.resolver.as_ref().expect("run `vsm resolver` first")),
    );
    land(&r, "create market", &[ix], &operator, &[]);
    let m = mk::market_address(&operator.pubkey(), id);
    s.markets.push(MarketEntry { market: m.to_string(), market_id: id, question: question.into(), resolve_sig: None });
    save(&s);
    println!("market {m}");
}

/// One sealed bet: open the ticket, prove on this machine (bound to the
/// ticket's escrow), verify on Solana, withdraw + seal in one transaction.
fn bet(market: &Pubkey, side: u8, json: bool) {
    let r = rpc();
    let mut s = load();
    let relayer = key(&s.relayer);
    let pool = pkey(&s.pool);
    let mint = pkey(&s.mint);
    let treasury = pkey(&s.treasury);
    let mi = s.members.iter().position(|m| !m.spent).expect("no unspent note left: run setup again with more members");

    progress(json, "opening", 0, 0);
    let (payout, payout_path) = new_key(&format!("payout-{}", &hex::encode(Sha256::digest(Keypair::new().pubkey().as_ref()))[..12]));
    let salt: [u8; 32] = rand_bytes();
    let c = mk::commitment(market, side, &salt, &payout.pubkey());
    land(&r, "open ticket (commitment on chain)", &[mk::open_ticket_ix(&relayer.pubkey(), market, &mint, &c)], &relayer, &[]);
    s.tickets.push(TicketSecret {
        market: market.to_string(),
        commitment: hex::encode(c),
        side,
        salt,
        payout: payout.pubkey().to_string(),
        payout_keypair: payout_path,
        claim_sig: None,
    });
    save(&s);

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
        land(&r, "seal ticket", &[seal], &relayer, &[]);
    } else {
        eprintln!("  withdraw into escrow + seal ticket (one tx)");
    }
    land(&r, "close verifier buffer (rent back)", &[staged_client::close(&VERIFIER_ID, &buffer.pubkey(), &relayer.pubkey(), &relayer.pubkey())], &relayer, &[]);
    s.members[mi].spent = true;
    save(&s);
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

fn resolve(market: &Pubkey, outcome: u8) {
    let r = rpc();
    let mut s = load();
    let relayer = key(&s.relayer);
    let sk = std::fs::read(dir().join("resolver-fndsa512.key")).expect("resolver signing key");
    let sig = mk::falcon_sign_resolution(&sk, market, outcome).expect("sign");
    let resolver = pkey(s.resolver.as_ref().expect("no resolver"));
    let tx = land(&r, &format!("resolve {} (FN-DSA-512 verified on chain)", mk::side_name(outcome)), &mk::resolve_ixs(market, &resolver, outcome, &sig), &relayer, &[]);
    let e = s.markets.iter_mut().find(|e| e.market == market.to_string()).expect("market");
    e.resolve_sig = Some(tx.to_string());
    save(&s);
}

fn my_tickets<'a>(s: &'a State, market: &Pubkey) -> Vec<(usize, &'a TicketSecret)> {
    s.tickets.iter().enumerate().filter(|(_, t)| t.market == market.to_string()).collect()
}
/// `--ticket <C hex prefix>` narrows reveal/claim to one ticket.
fn picked<'a>(s: &'a State, market: &Pubkey, only: &Option<String>) -> Vec<(usize, &'a TicketSecret)> {
    my_tickets(s, market).into_iter().filter(|(_, t)| only.as_ref().is_none_or(|p| t.commitment.starts_with(p.as_str()))).collect()
}
fn c_of(t: &TicketSecret) -> [u8; 32] {
    hex::decode(&t.commitment).unwrap().try_into().unwrap()
}
fn ticket_state(r: &Rpc, market: &Pubkey, c: &[u8; 32]) -> Option<TicketState> {
    r.client.get_account_data(&mk::ticket_address(market, c)).ok().and_then(|d| TicketState::parse(&d))
}

fn reveal(market: &Pubkey, only: Option<String>) {
    let r = rpc();
    let s = load();
    let relayer = key(&s.relayer);
    let m = market_state(&r, market);
    for (_, t) in picked(&s, market, &only) {
        let c = c_of(t);
        match ticket_state(&r, market, &c) {
            Some(ts) if ts.state == 1 && t.side == m.outcome => {
                land(&r, &format!("reveal winning ticket {}", &t.commitment[..12]), &[mk::reveal_ix(market, &c, t.side, &t.salt, &pkey(&t.payout))], &relayer, &[]);
            }
            Some(ts) if ts.state == 1 => eprintln!("  ticket {} lost: stays sealed forever", &t.commitment[..12]),
            _ => {}
        }
    }
}

fn claim(market: &Pubkey, only: Option<String>) {
    let r = rpc();
    let mut s = load();
    let relayer = key(&s.relayer);
    let m = market_state(&r, market);
    let ta_rent = r.client.get_minimum_balance_for_rent_exemption(165).unwrap();
    for (i, t) in picked(&s, market, &only).into_iter().map(|(i, t)| (i, t.clone())).collect::<Vec<_>>() {
        let c = c_of(&t);
        if ticket_state(&r, market, &c).map(|ts| ts.state) != Some(2) {
            continue;
        }
        let tok = Keypair::new();
        land(&r, "open payout token account (fresh wallet)", &token_account_ixs(&relayer.pubkey(), &tok.pubkey(), &m.mint, &pkey(&t.payout), ta_rent), &relayer, &[&tok]);
        let sig = land(&r, &format!("claim ticket {}", &t.commitment[..12]), &[mk::claim_ix(market, &m.mint, &c, &tok.pubkey())], &relayer, &[]);
        s.tickets[i].claim_sig = Some(sig.to_string());
        save(&s);
    }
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
                    payout: t.payout.clone(),
                    claim_sig: t.claim_sig.clone(),
                }
            })
            .collect()
    });
    let st = mk::status(market, &m, &e.question, e.resolve_sig.clone(), now(), mine);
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
