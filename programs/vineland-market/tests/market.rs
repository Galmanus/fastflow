//! The sealed market's invariants, each pinned against the compiled `.so` in LiteSVM.
//!
//! Run: `cargo-build-sbf && cargo test` from `programs/vineland-market`.
//!
//! Every rejection asserts the exact error, so a test cannot pass because the
//! transaction failed for an unrelated reason. The Vineland pool, its verifier
//! buffers and nullifier records are written directly into accounts owned by the
//! real program ids, byte for byte in their layouts: these tests pin what the
//! market accepts; that the pool and verifier only write such accounts after a
//! proof verifies is pinned by their own tests.

use litesvm::LiteSVM;
use sha2::{Digest, Sha256};
use solana_sdk::{
    account::Account,
    clock::Clock,
    instruction::{AccountMeta, Instruction, InstructionError},
    program_pack::Pack,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    system_instruction, system_program,
    transaction::{Transaction, TransactionError},
};

const PROGRAM_ID: Pubkey = solana_sdk::pubkey!("BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N");
const VERIFIER_ID: Pubkey = solana_sdk::pubkey!("8vPHUTH27WXYNvNoaBTJGWWceNSVrNXHZSTYkaywkcYo");
const POOL_ID: Pubkey = solana_sdk::pubkey!("3W1FD5Q1ELFzVAoJUasSj3aZGmgs4zrRdgfZZV1K5VXi");
const NOTE: u64 = 1_000_000;
const FEE_BPS: u16 = 197;
const TICKET: u64 = 980_300; // NOTE - NOTE * 197 / 10_000
const DECIMALS: u8 = 6;
const VK_LEN: usize = 897;
const T0: i64 = 1_800_000_000;

// MarketError, Anchor numbers from 6000 in declaration order.
const AFTER_CLOSE: u32 = 6000;
const KEY_NOT_LOCKED: u32 = 6005;
const BEFORE_CLOSE: u32 = 6001;
const ALREADY_RESOLVED: u32 = 6002;
const BAD_SIGNATURE: u32 = 6004;
const KEY_LOCKED: u32 = 6006;
const WRONG_RESOLVER: u32 = 6007;
const PROOF_NOT_VERIFIED: u32 = 6008;
const PROOF_MISMATCH: u32 = 6009;
const NO_NULLIFIER_RECORD: u32 = 6010;
const UNDERFUNDED: u32 = 6011;
const NOT_RESOLVED: u32 = 6003;
const TICKET_NOT_SEALED: u32 = 6013;
const COMMITMENT_MISMATCH: u32 = 6014;
const LOSING_SIDE: u32 = 6015;
const REVEAL_WINDOW_OPEN: u32 = 6016;
const REVEAL_WINDOW_CLOSED: u32 = 6017;
const NOT_REVEALED: u32 = 6018;
const WRONG_PAYOUT_ACCOUNT: u32 = 6019;
const DEADLINE_NOT_PASSED: u32 = 6020;
const BAD_OUTCOME: u32 = 6021;
const BAD_CONFIG: u32 = 6022;
const PAST_DEADLINE: u32 = 6023;
const UNCLAIMED_WINNERS: u32 = 6024;
const BAD_BETTOR_KEY: u32 = 6025;
const WRONG_FUNDING_ACCOUNT: u32 = 6026;
const CONSTRAINT_SEEDS: u32 = 2006;

pub fn disc(name: &str) -> [u8; 8] {
    let h = Sha256::digest(format!("global:{name}").as_bytes());
    h[..8].try_into().unwrap()
}
pub fn acct_disc(name: &str) -> [u8; 8] {
    let h = Sha256::digest(format!("account:{name}").as_bytes());
    h[..8].try_into().unwrap()
}
pub fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &PROGRAM_ID).0
}

/// C = sha256("vsm-ticket-v2" ‖ market ‖ side ‖ salt ‖ key_hash), key_hash = sha256(FN-DSA-512 vk)
pub fn commitment(market: &Pubkey, side: u8, salt: &[u8; 32], key_hash: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vsm-ticket-v2");
    h.update(market.as_ref());
    h.update([side]);
    h.update(salt);
    h.update(key_hash);
    h.finalize().into()
}

/// What the bettor's Falcon key signs to release a ticket's money:
/// sha256("vsm-payout-v2" ‖ market ‖ C ‖ destination token account)
pub fn payout_digest(market: &Pubkey, c: &[u8; 32], destination: &Pubkey) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vsm-payout-v2");
    h.update(market.as_ref());
    h.update(c);
    h.update(destination.as_ref());
    h.finalize().into()
}

pub fn key_hash(vk: &[u8]) -> [u8; 32] {
    Sha256::digest(vk).into()
}

pub struct MarketView {
    pub authority: Pubkey,
    pub pool: Pubkey,
    pub mint: Pubkey,
    pub treasury: Pubkey,
    pub resolver: Pubkey,
    pub market_id: u64,
    pub question_hash: [u8; 32],
    pub close_ts: i64,
    pub resolve_deadline_ts: i64,
    pub reveal_window_secs: i64,
    pub ticket_amount: u64,
    pub phase: u8,
    pub outcome: u8,
    pub sealed_count: u32,
    pub winners: u32,
    pub pot: u64,
    pub share: u64,
    pub resolved_ts: i64,
    pub claimed: u32,
}

fn pk(d: &[u8], o: usize) -> Pubkey {
    Pubkey::new_from_array(d[o..o + 32].try_into().unwrap())
}
fn u64_at(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn i64_at(d: &[u8], o: usize) -> i64 {
    i64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

impl MarketView {
    fn parse(d: &[u8]) -> Self {
        assert_eq!(&d[..8], &acct_disc("Market"));
        MarketView {
            authority: pk(d, 8),
            pool: pk(d, 40),
            mint: pk(d, 72),
            treasury: pk(d, 104),
            resolver: pk(d, 136),
            market_id: u64_at(d, 168),
            question_hash: d[176..208].try_into().unwrap(),
            close_ts: i64_at(d, 208),
            resolve_deadline_ts: i64_at(d, 216),
            reveal_window_secs: i64_at(d, 224),
            ticket_amount: u64_at(d, 232),
            phase: d[240],
            outcome: d[241],
            sealed_count: u32_at(d, 242),
            winners: u32_at(d, 246),
            pot: u64_at(d, 250),
            share: u64_at(d, 258),
            resolved_ts: i64_at(d, 266),
            claimed: u32_at(d, 276),
        }
    }
}

pub struct TicketView {
    pub market: Pubkey,
    pub commitment: [u8; 32],
    pub state: u8,
    pub key_hash: [u8; 32],
}
impl TicketView {
    fn parse(d: &[u8]) -> Self {
        assert_eq!(&d[..8], &acct_disc("Ticket"));
        TicketView { market: pk(d, 8), commitment: d[40..72].try_into().unwrap(), state: d[72], key_hash: d[73..105].try_into().unwrap() }
    }
}

pub struct Ctx {
    pub svm: LiteSVM,
    pub authority: Keypair,
    pub mint: Pubkey,
    pub pool: Pubkey,
    pub treasury: Pubkey,
    pub resolver: Pubkey,
    pub next_id: u64,
}

pub fn setup() -> Ctx {
    let mut svm = LiteSVM::new();
    let so = concat!(env!("CARGO_MANIFEST_DIR"), "/target/deploy/vineland_market.so");
    svm.add_program_from_file(PROGRAM_ID, so).expect("run `cargo-build-sbf` first");
    let authority = Keypair::new();
    svm.airdrop(&authority.pubkey(), 100_000_000_000).unwrap();

    let mint = Keypair::new();
    let rent = svm.minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN);
    let ixs = [
        system_instruction::create_account(&authority.pubkey(), &mint.pubkey(), rent, spl_token::state::Mint::LEN as u64, &spl_token::id()),
        spl_token::instruction::initialize_mint2(&spl_token::id(), &mint.pubkey(), &authority.pubkey(), None, DECIMALS).unwrap(),
    ];
    let tx = Transaction::new_signed_with_payer(&ixs, Some(&authority.pubkey()), &[&authority, &mint], svm.latest_blockhash());
    svm.send_transaction(tx).unwrap();

    let mut ctx = Ctx {
        svm,
        authority,
        mint: mint.pubkey(),
        pool: Pubkey::new_unique(),
        treasury: Pubkey::default(),
        resolver: Pubkey::default(),
        next_id: 1,
    };
    warp(&mut ctx, T0);
    let owner = ctx.authority.pubkey();
    ctx.treasury = ctx.token_account(&owner);
    write_pool(&mut ctx);
    ctx.resolver = pda(&[b"resolver", owner.as_ref()]);
    write_resolver(&mut ctx, true);
    ctx
}

/// A Vineland `Pool` account as the pool program lays it out (lib.rs:429).
fn write_pool(ctx: &mut Ctx) {
    let mut d = vec![0u8; 173];
    d[..8].copy_from_slice(&acct_disc("Pool"));
    d[8..40].copy_from_slice(ctx.authority.pubkey().as_ref());
    d[40..72].copy_from_slice(ctx.mint.as_ref());
    d[72..104].copy_from_slice(ctx.treasury.as_ref());
    d[104..112].copy_from_slice(&NOTE.to_le_bytes());
    d[112..114].copy_from_slice(&FEE_BPS.to_le_bytes());
    let lamports = ctx.svm.minimum_balance_for_rent_exemption(d.len());
    ctx.svm.set_account(ctx.pool, Account { lamports, data: d, owner: POOL_ID, executable: false, rent_epoch: 0 }).unwrap();
}

/// A `ResolverKey` account (authority, len, locked, vk, bump) with a dummy key.
pub fn write_resolver(ctx: &mut Ctx, locked: bool) {
    let owner = ctx.authority.pubkey();
    let (key, bump) = Pubkey::find_program_address(&[b"resolver", owner.as_ref()], &PROGRAM_ID);
    let mut d = acct_disc("ResolverKey").to_vec();
    d.extend_from_slice(owner.as_ref());
    d.extend_from_slice(&(VK_LEN as u16).to_le_bytes());
    d.push(locked as u8);
    d.extend_from_slice(&[9u8; VK_LEN]);
    d.push(bump);
    let lamports = ctx.svm.minimum_balance_for_rent_exemption(d.len());
    ctx.svm.set_account(key, Account { lamports, data: d, owner: PROGRAM_ID, executable: false, rent_epoch: 0 }).unwrap();
}

pub fn warp(ctx: &mut Ctx, unix_ts: i64) {
    let mut c: Clock = ctx.svm.get_sysvar();
    c.unix_timestamp = unix_ts;
    ctx.svm.set_sysvar(&c);
}

pub fn expect_err(res: Result<u64, TransactionError>, code: u32) {
    match res {
        Err(TransactionError::InstructionError(_, InstructionError::Custom(c))) => assert_eq!(c, code, "wrong error code"),
        other => panic!("expected custom error {code}, got {other:?}"),
    }
}

impl Ctx {
    pub fn send(&mut self, ixs: &[Instruction], extra: &[&Keypair]) -> Result<u64, TransactionError> {
        let payer = self.authority.insecure_clone();
        let mut signers = vec![&payer];
        signers.extend_from_slice(extra);
        let tx = Transaction::new_signed_with_payer(ixs, Some(&payer.pubkey()), &signers, self.svm.latest_blockhash());
        let res = self.svm.send_transaction(tx).map(|m| m.compute_units_consumed).map_err(|f| f.err);
        self.svm.expire_blockhash();
        res
    }

    pub fn token_account(&mut self, owner: &Pubkey) -> Pubkey {
        let acct = Keypair::new();
        let rent = self.svm.minimum_balance_for_rent_exemption(spl_token::state::Account::LEN);
        let ixs = [
            system_instruction::create_account(&self.authority.pubkey(), &acct.pubkey(), rent, spl_token::state::Account::LEN as u64, &spl_token::id()),
            spl_token::instruction::initialize_account3(&spl_token::id(), &acct.pubkey(), &self.mint, owner).unwrap(),
        ];
        self.send(&ixs, &[&acct]).unwrap();
        acct.pubkey()
    }

    pub fn balance(&self, token: &Pubkey) -> u64 {
        let a = self.svm.get_account(token).expect("token account");
        spl_token::state::Account::unpack(&a.data).unwrap().amount
    }

    pub fn market(&self, m: &Pubkey) -> MarketView {
        MarketView::parse(&self.svm.get_account(m).expect("market").data)
    }

    pub fn ticket(&self, t: &Pubkey) -> TicketView {
        TicketView::parse(&self.svm.get_account(t).expect("ticket").data)
    }

    pub fn create_market_ix(&self, market_id: u64, close_ts: i64, deadline: i64, window: i64) -> (Instruction, Pubkey) {
        let owner = self.authority.pubkey();
        let market = pda(&[b"market", owner.as_ref(), &market_id.to_le_bytes()]);
        let pot = pda(&[b"pot", market.as_ref()]);
        let mut data = disc("create_market").to_vec();
        data.extend_from_slice(&market_id.to_le_bytes());
        data.extend_from_slice(&[7u8; 32]);
        data.extend_from_slice(&close_ts.to_le_bytes());
        data.extend_from_slice(&deadline.to_le_bytes());
        data.extend_from_slice(&window.to_le_bytes());
        let ix = Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(market, false),
                AccountMeta::new(pot, false),
                AccountMeta::new_readonly(self.pool, false),
                AccountMeta::new_readonly(self.mint, false),
                AccountMeta::new_readonly(self.treasury, false),
                AccountMeta::new_readonly(self.resolver, false),
                AccountMeta::new(owner, true),
                AccountMeta::new_readonly(spl_token::id(), false),
                AccountMeta::new_readonly(system_program::ID, false),
            ],
            data,
        };
        (ix, market)
    }

    pub fn open_ticket_ix(&self, market: &Pubkey, c: &[u8; 32]) -> Instruction {
        let mut data = disc("open_ticket").to_vec();
        data.extend_from_slice(c);
        Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![
                AccountMeta::new_readonly(*market, false),
                AccountMeta::new(pda(&[b"ticket", market.as_ref(), c]), false),
                AccountMeta::new(pda(&[b"escrow", market.as_ref(), c]), false),
                AccountMeta::new_readonly(self.mint, false),
                AccountMeta::new(self.authority.pubkey(), true),
                AccountMeta::new_readonly(spl_token::id(), false),
                AccountMeta::new_readonly(system_program::ID, false),
            ],
            data,
        }
    }
}

/// Creates a market closing `close_in` seconds from T0, resolve deadline 1 day after close, 1 hour reveal window.
pub fn create_market(ctx: &mut Ctx, close_in: i64) -> Pubkey {
    let id = ctx.next_id;
    ctx.next_id += 1;
    let (ix, m) = ctx.create_market_ix(id, T0 + close_in, T0 + close_in + 86_400, 3_600);
    ctx.send(&[ix], &[]).expect("create_market");
    m
}

// ---------------------------------------------------------------- Task 1

#[test]
fn create_market_stores_config() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let v = ctx.market(&m);
    assert_eq!(v.authority, ctx.authority.pubkey());
    assert_eq!(v.pool, ctx.pool);
    assert_eq!(v.mint, ctx.mint);
    assert_eq!(v.treasury, ctx.treasury);
    assert_eq!(v.resolver, ctx.resolver);
    assert_eq!(v.market_id, 1);
    assert_eq!(v.question_hash, [7u8; 32]);
    assert_eq!(v.close_ts, T0 + 3_600);
    assert_eq!(v.resolve_deadline_ts, T0 + 3_600 + 86_400);
    assert_eq!(v.reveal_window_secs, 3_600);
    assert_eq!(v.ticket_amount, TICKET);
    assert_eq!((v.phase, v.outcome, v.sealed_count, v.winners, v.pot, v.share, v.resolved_ts), (0, 0, 0, 0, 0, 0, 0));
    let pot = pda(&[b"pot", m.as_ref()]);
    let a = spl_token::state::Account::unpack(&ctx.svm.get_account(&pot).unwrap().data).unwrap();
    assert_eq!(a.owner, m);
    assert_eq!(a.mint, ctx.mint);
}

#[test]
fn create_market_requires_locked_resolver_key() {
    let mut ctx = setup();
    write_resolver(&mut ctx, false);
    let (ix, _) = ctx.create_market_ix(1, T0 + 3_600, T0 + 90_000, 3_600);
    expect_err(ctx.send(&[ix], &[]), KEY_NOT_LOCKED);
}

#[test]
fn create_market_bad_config() {
    let mut ctx = setup();
    // resolve deadline before close
    let (ix, _) = ctx.create_market_ix(1, T0 + 3_600, T0 + 3_000, 3_600);
    expect_err(ctx.send(&[ix], &[]), BAD_CONFIG);
    // close already passed
    let (ix, _) = ctx.create_market_ix(2, T0 - 1, T0 + 3_000, 3_600);
    expect_err(ctx.send(&[ix], &[]), BAD_CONFIG);
    // no reveal window
    let (ix, _) = ctx.create_market_ix(3, T0 + 3_600, T0 + 90_000, 0);
    expect_err(ctx.send(&[ix], &[]), BAD_CONFIG);
}

#[test]
fn open_ticket_while_open() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let c = commitment(&m, 1, &[3u8; 32], &[9u8; 32]);
    let ix = ctx.open_ticket_ix(&m, &c);
    ctx.send(&[ix], &[]).expect("open_ticket");
    let t = ctx.ticket(&pda(&[b"ticket", m.as_ref(), &c]));
    assert_eq!((t.market, t.commitment, t.state, t.key_hash), (m, c, 0, [0u8; 32]));
    let escrow = pda(&[b"escrow", m.as_ref(), &c]);
    let a = spl_token::state::Account::unpack(&ctx.svm.get_account(&escrow).unwrap().data).unwrap();
    assert_eq!((a.owner, a.mint, a.amount), (m, ctx.mint, 0));
}

#[test]
fn open_ticket_after_close() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600);
    let c = commitment(&m, 0, &[4u8; 32], &[9u8; 32]);
    let ix = ctx.open_ticket_ix(&m, &c);
    expect_err(ctx.send(&[ix], &[]), AFTER_CLOSE);
}

#[test]
fn open_ticket_twice() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let c = commitment(&m, 1, &[5u8; 32], &[9u8; 32]);
    let ix = ctx.open_ticket_ix(&m, &c);
    ctx.send(&[ix.clone()], &[]).expect("first open");
    match ctx.send(&[ix], &[]) {
        Err(TransactionError::InstructionError(0, _)) => {}
        other => panic!("second open must fail at the open ix, got {other:?}"),
    }
}

// ---------------------------------------------------------------- Task 2

use fn_dsa::{
    sign_key_size, signature_size, vrfy_key_size, KeyPairGenerator, KeyPairGeneratorStandard, SigningKey,
    SigningKeyStandard, DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW,
};
use rand_core::OsRng;
use solana_sdk::compute_budget::ComputeBudgetInstruction;

pub fn falcon_keypair() -> (Vec<u8>, Vec<u8>) {
    let mut kg = KeyPairGeneratorStandard::default();
    let mut sk = vec![0u8; sign_key_size(FN_DSA_LOGN_512)];
    let mut vk = vec![0u8; vrfy_key_size(FN_DSA_LOGN_512)];
    kg.keygen(FN_DSA_LOGN_512, &mut OsRng, &mut sk, &mut vk);
    (sk, vk)
}

/// sha256("vsm-resolve-v1" ‖ market ‖ outcome)
pub fn resolve_digest(market: &Pubkey, outcome: u8) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vsm-resolve-v1");
    h.update(market.as_ref());
    h.update([outcome]);
    h.finalize().into()
}

pub fn sign_resolve(sk: &[u8], market: &Pubkey, outcome: u8) -> Vec<u8> {
    let mut k = SigningKeyStandard::decode(sk).expect("signing key");
    let mut sig = vec![0u8; signature_size(k.get_logn())];
    k.sign(&mut OsRng, &DOMAIN_NONE, &HASH_ID_RAW, &resolve_digest(market, outcome), &mut sig);
    sig
}

impl Ctx {
    fn resolver_ix(&self, name: &str, oracle: &Pubkey, args: &[u8]) -> Instruction {
        let key = pda(&[b"resolver", oracle.as_ref()]);
        let mut data = disc(name).to_vec();
        data.extend_from_slice(args);
        let mut accounts = vec![AccountMeta::new(key, false), AccountMeta::new(*oracle, true)];
        if name == "init_resolver_key" {
            accounts.push(AccountMeta::new_readonly(system_program::ID, false));
        }
        Instruction { program_id: PROGRAM_ID, accounts, data }
    }

    /// init + write in two chunks + lock, signed by a fresh oracle keypair.
    /// Returns (oracle, resolver account). Does not touch `self.resolver`.
    pub fn register_resolver(&mut self, vk: &[u8]) -> (Keypair, Pubkey) {
        let oracle = Keypair::new();
        self.svm.airdrop(&oracle.pubkey(), 1_000_000_000).unwrap();
        let o = oracle.pubkey();
        let init = self.resolver_ix("init_resolver_key", &o, &[]);
        self.send(&[init], &[&oracle]).expect("init_resolver_key");
        for (off, chunk) in [(0usize, &vk[..450]), (450, &vk[450..])] {
            let mut a = (off as u16).to_le_bytes().to_vec();
            a.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            a.extend_from_slice(chunk);
            let w = self.resolver_ix("write_resolver_key", &o, &a);
            self.send(&[w], &[&oracle]).expect("write_resolver_key");
        }
        let lock = self.resolver_ix("lock_resolver_key", &o, &[]);
        self.send(&[lock], &[&oracle]).expect("lock_resolver_key");
        (oracle, pda(&[b"resolver", o.as_ref()]))
    }

    pub fn resolve_ix(&self, market: &Pubkey, resolver: &Pubkey, outcome: u8, sig: &[u8]) -> Vec<Instruction> {
        let mut data = disc("resolve").to_vec();
        data.push(outcome);
        data.extend_from_slice(&(sig.len() as u32).to_le_bytes());
        data.extend_from_slice(sig);
        vec![
            ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
            Instruction {
                program_id: PROGRAM_ID,
                accounts: vec![AccountMeta::new(*market, false), AccountMeta::new_readonly(*resolver, false)],
                data,
            },
        ]
    }
}

/// A market whose resolver is a real FN-DSA-512 key; returns (market, sk, resolver account).
pub fn falcon_market(ctx: &mut Ctx, close_in: i64) -> (Pubkey, Vec<u8>, Pubkey) {
    let (sk, vk) = falcon_keypair();
    let (_oracle, r) = ctx.register_resolver(&vk);
    ctx.resolver = r;
    let m = create_market(ctx, close_in);
    (m, sk, r)
}

#[test]
fn resolve_with_valid_falcon_signature() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600);
    let ixs = ctx.resolve_ix(&m, &r, 1, &sign_resolve(&sk, &m, 1));
    let cu = ctx.send(&ixs, &[]).expect("resolve");
    println!("resolve CU = {cu}");
    assert!(cu < 1_400_000);
    let v = ctx.market(&m);
    assert_eq!((v.phase, v.outcome, v.resolved_ts), (1, 1, T0 + 3_600));
}

#[test]
fn resolve_bad_signature() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600);
    let mut sig = sign_resolve(&sk, &m, 1);
    sig[300] ^= 1;
    let ixs = ctx.resolve_ix(&m, &r, 1, &sig);
    expect_err(ctx.send(&ixs, &[]), BAD_SIGNATURE);
}

#[test]
fn resolve_wrong_outcome_signed() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600);
    let ixs = ctx.resolve_ix(&m, &r, 0, &sign_resolve(&sk, &m, 1));
    expect_err(ctx.send(&ixs, &[]), BAD_SIGNATURE);
}

#[test]
fn resolve_before_close() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    let ixs = ctx.resolve_ix(&m, &r, 1, &sign_resolve(&sk, &m, 1));
    expect_err(ctx.send(&ixs, &[]), BEFORE_CLOSE);
}

#[test]
fn resolve_twice() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600);
    let ixs = ctx.resolve_ix(&m, &r, 1, &sign_resolve(&sk, &m, 1));
    ctx.send(&ixs, &[]).expect("first resolve");
    let ixs = ctx.resolve_ix(&m, &r, 0, &sign_resolve(&sk, &m, 0));
    expect_err(ctx.send(&ixs, &[]), ALREADY_RESOLVED);
}

#[test]
fn resolve_outcome_out_of_range() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600);
    let ixs = ctx.resolve_ix(&m, &r, 2, &sign_resolve(&sk, &m, 2));
    expect_err(ctx.send(&ixs, &[]), BAD_OUTCOME);
}

#[test]
fn resolve_after_deadline() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600 + 86_400 + 1);
    let ixs = ctx.resolve_ix(&m, &r, 1, &sign_resolve(&sk, &m, 1));
    expect_err(ctx.send(&ixs, &[]), PAST_DEADLINE);
}

#[test]
fn resolve_with_other_resolver_account() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    // a different, valid, locked key signs a valid resolution for this market
    let (sk2, vk2) = falcon_keypair();
    let (_o2, r2) = ctx.register_resolver(&vk2);
    warp(&mut ctx, T0 + 3_600);
    let ixs = ctx.resolve_ix(&m, &r2, 1, &sign_resolve(&sk2, &m, 1));
    expect_err(ctx.send(&ixs, &[]), WRONG_RESOLVER);
}

#[test]
fn write_after_lock() {
    let mut ctx = setup();
    let (_sk, vk) = falcon_keypair();
    let (oracle, _r) = ctx.register_resolver(&vk);
    let mut a = 0u16.to_le_bytes().to_vec();
    a.extend_from_slice(&1u32.to_le_bytes());
    a.push(0);
    let w = ctx.resolver_ix("write_resolver_key", &oracle.pubkey(), &a);
    expect_err(ctx.send(&[w], &[&oracle]), KEY_LOCKED);
}

#[test]
fn lock_refuses_malformed_key() {
    let mut ctx = setup();
    let oracle = Keypair::new();
    ctx.svm.airdrop(&oracle.pubkey(), 1_000_000_000).unwrap();
    let o = oracle.pubkey();
    let init = ctx.resolver_ix("init_resolver_key", &o, &[]);
    ctx.send(&[init], &[&oracle]).unwrap();
    // nothing written: an all-zero key does not decode
    let lock = ctx.resolver_ix("lock_resolver_key", &o, &[]);
    expect_err(ctx.send(&[lock], &[&oracle]), BAD_SIGNATURE);
}

// ---------------------------------------------------------------- Task 3

// Verifier buffer layout (riverrun-m31-verifier/src/staged.rs at ce5e8c7;
// the same constants as programs/vineland-pool/src/lib.rs:78-91).
const B_FINALIZED: usize = 40;
const B_NULLIFIER: usize = 73;
const B_RECIPIENT: usize = 153;
const B_VERSION: usize = 185;
const B_KIND: usize = 186;
const B_PROOFS: usize = 2432;
const ACCOUNT_NOT_INITIALIZED: u32 = 3012;

/// A verifier buffer, owned by `owner` (the verifier for a real one).
pub fn write_buffer_owned(ctx: &mut Ctx, owner: Pubkey, recipient: &Pubkey, nullifier: &[u8; 32], finalized: u8) -> Pubkey {
    let key = Pubkey::new_unique();
    let mut d = vec![0u8; B_PROOFS + 64];
    d[B_FINALIZED] = finalized;
    d[B_NULLIFIER..B_NULLIFIER + 32].copy_from_slice(nullifier);
    d[B_RECIPIENT..B_RECIPIENT + 32].copy_from_slice(recipient.as_ref());
    d[B_VERSION] = 1;
    d[B_KIND] = 0x83;
    let lamports = ctx.svm.minimum_balance_for_rent_exemption(d.len());
    ctx.svm.set_account(key, Account { lamports, data: d, owner, executable: false, rent_epoch: 0 }).unwrap();
    key
}
pub fn write_buffer(ctx: &mut Ctx, recipient: &Pubkey, nullifier: &[u8; 32], finalized: u8) -> Pubkey {
    write_buffer_owned(ctx, VERIFIER_ID, recipient, nullifier, finalized)
}

pub fn nullifier_record_address(pool: &Pubkey, nullifier: &[u8; 32]) -> Pubkey {
    Pubkey::find_program_address(&[b"nullifier", pool.as_ref(), nullifier], &POOL_ID).0
}

/// The pool's spent-nullifier record (`NullifierRecord { bump }`, 9 bytes).
pub fn write_nullifier_record(ctx: &mut Ctx, nullifier: &[u8; 32]) -> Pubkey {
    let (key, bump) = Pubkey::find_program_address(&[b"nullifier", ctx.pool.as_ref(), nullifier], &POOL_ID);
    let mut d = acct_disc("NullifierRecord").to_vec();
    d.push(bump);
    let lamports = ctx.svm.minimum_balance_for_rent_exemption(d.len());
    ctx.svm.set_account(key, Account { lamports, data: d, owner: POOL_ID, executable: false, rent_epoch: 0 }).unwrap();
    key
}

impl Ctx {
    pub fn fund(&mut self, token: &Pubkey, amount: u64) {
        let ix = spl_token::instruction::mint_to(&spl_token::id(), &self.mint, token, &self.authority.pubkey(), &[], amount).unwrap();
        self.send(&[ix], &[]).unwrap();
    }

    pub fn seal_ix(&self, market: &Pubkey, c: &[u8; 32], buffer: &Pubkey, record: &Pubkey, nullifier: &[u8; 32]) -> Instruction {
        let mut data = disc("seal_ticket").to_vec();
        data.extend_from_slice(nullifier);
        Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(*market, false),
                AccountMeta::new(pda(&[b"ticket", market.as_ref(), c]), false),
                AccountMeta::new(pda(&[b"escrow", market.as_ref(), c]), false),
                AccountMeta::new(pda(&[b"pot", market.as_ref()]), false),
                AccountMeta::new_readonly(*buffer, false),
                AccountMeta::new_readonly(*record, false),
                AccountMeta::new_readonly(self.mint, false),
                AccountMeta::new(self.treasury, false),
                AccountMeta::new(self.authority.pubkey(), true),
                AccountMeta::new_readonly(spl_token::id(), false),
            ],
            data,
        }
    }
}

/// An open ticket whose escrow got `amount` from a "Vineland withdrawal":
/// a finalized verifier buffer bound to the escrow, and the pool's nullifier record.
/// The bettor holds an FN-DSA-512 key; only its hash is inside C.
pub struct Bet {
    pub c: [u8; 32],
    pub side: u8,
    pub salt: [u8; 32],
    pub sk: Vec<u8>,
    pub vk: Vec<u8>,
    pub key_hash: [u8; 32],
    pub nullifier: [u8; 32],
    pub buffer: Pubkey,
    pub record: Pubkey,
}

pub fn paid_ticket(ctx: &mut Ctx, m: &Pubkey, side: u8, amount: u64) -> Bet {
    let salt: [u8; 32] = Pubkey::new_unique().to_bytes();
    let (sk, vk) = falcon_keypair();
    let key_hash = key_hash(&vk);
    let c = commitment(m, side, &salt, &key_hash);
    let ix = ctx.open_ticket_ix(m, &c);
    ctx.send(&[ix], &[]).expect("open_ticket");
    let escrow = pda(&[b"escrow", m.as_ref(), &c]);
    ctx.fund(&escrow, amount);
    let nullifier = Pubkey::new_unique().to_bytes();
    let buffer = write_buffer(ctx, &escrow, &nullifier, 1);
    let record = write_nullifier_record(ctx, &nullifier);
    Bet { c, side, salt, sk, vk, key_hash, nullifier, buffer, record }
}

pub fn seal(ctx: &mut Ctx, m: &Pubkey, b: &Bet) -> Result<u64, TransactionError> {
    let ix = ctx.seal_ix(m, &b.c, &b.buffer, &b.record, &b.nullifier);
    ctx.send(&[ix], &[])
}

#[test]
fn seal_with_proof_and_record() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 1, TICKET);
    seal(&mut ctx, &m, &b).expect("seal");
    let v = ctx.market(&m);
    assert_eq!((v.pot, v.sealed_count), (TICKET, 1));
    assert_eq!(ctx.balance(&pda(&[b"pot", m.as_ref()])), TICKET);
    assert_eq!(ctx.ticket(&pda(&[b"ticket", m.as_ref(), &b.c])).state, 1);
    assert!(ctx.svm.get_account(&pda(&[b"escrow", m.as_ref(), &b.c])).map_or(true, |a| a.lamports == 0), "escrow closed");
}

#[test]
fn seal_excess_goes_to_treasury() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let before = ctx.balance(&ctx.treasury.clone());
    let b = paid_ticket(&mut ctx, &m, 1, TICKET + 5);
    seal(&mut ctx, &m, &b).expect("seal");
    assert_eq!(ctx.market(&m).pot, TICKET);
    assert_eq!(ctx.balance(&ctx.treasury.clone()) - before, 5);
}

#[test]
fn seal_plain_transfer_no_buffer() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let mut b = paid_ticket(&mut ctx, &m, 1, TICKET);
    // same bytes, but not written by the verifier program
    let escrow = pda(&[b"escrow", m.as_ref(), &b.c]);
    b.buffer = write_buffer_owned(&mut ctx, Pubkey::new_unique(), &escrow, &b.nullifier, 1);
    expect_err(seal(&mut ctx, &m, &b), PROOF_NOT_VERIFIED);
}

#[test]
fn seal_buffer_not_finalized() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let mut b = paid_ticket(&mut ctx, &m, 1, TICKET);
    let escrow = pda(&[b"escrow", m.as_ref(), &b.c]);
    b.buffer = write_buffer(&mut ctx, &escrow, &b.nullifier, 0);
    expect_err(seal(&mut ctx, &m, &b), PROOF_NOT_VERIFIED);
}

#[test]
fn seal_buffer_bound_to_other_escrow() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let mut b = paid_ticket(&mut ctx, &m, 1, TICKET);
    b.buffer = write_buffer(&mut ctx, &Pubkey::new_unique(), &b.nullifier, 1);
    expect_err(seal(&mut ctx, &m, &b), PROOF_MISMATCH);
}

#[test]
fn seal_buffer_nullifier_mismatch() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let mut b = paid_ticket(&mut ctx, &m, 1, TICKET);
    // the record and the argument name a nullifier the buffer does not carry
    b.nullifier = Pubkey::new_unique().to_bytes();
    b.record = write_nullifier_record(&mut ctx, &b.nullifier);
    expect_err(seal(&mut ctx, &m, &b), PROOF_MISMATCH);
}

#[test]
fn seal_without_nullifier_record() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let mut b = paid_ticket(&mut ctx, &m, 1, TICKET);
    // the right address, but the pool never spent this nullifier
    let fresh = Pubkey::new_unique().to_bytes();
    let escrow = pda(&[b"escrow", m.as_ref(), &b.c]);
    b.buffer = write_buffer(&mut ctx, &escrow, &fresh, 1);
    b.nullifier = fresh;
    b.record = nullifier_record_address(&ctx.pool, &fresh);
    expect_err(seal(&mut ctx, &m, &b), NO_NULLIFIER_RECORD);
}

#[test]
fn seal_with_record_at_wrong_address() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let mut b = paid_ticket(&mut ctx, &m, 1, TICKET);
    // a real record of another nullifier cannot stand in
    let other = Pubkey::new_unique().to_bytes();
    b.record = write_nullifier_record(&mut ctx, &other);
    expect_err(seal(&mut ctx, &m, &b), NO_NULLIFIER_RECORD);
}

#[test]
fn seal_underfunded() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 1, TICKET - 1);
    expect_err(seal(&mut ctx, &m, &b), UNDERFUNDED);
}

#[test]
fn seal_twice() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 1, TICKET);
    seal(&mut ctx, &m, &b).expect("first seal");
    // the escrow was closed by the first seal: the second fails on it
    expect_err(seal(&mut ctx, &m, &b), ACCOUNT_NOT_INITIALIZED);
    assert_eq!(ctx.market(&m).sealed_count, 1);
}

#[test]
fn seal_after_close_for_ticket_opened_while_open() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 0, TICKET);
    warp(&mut ctx, T0 + 3_600 + 600);
    seal(&mut ctx, &m, &b).expect("late seal of an in-flight payment");
    assert_eq!(ctx.market(&m).sealed_count, 1);
}

#[test]
fn seal_after_resolve() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 1, TICKET);
    warp(&mut ctx, T0 + 3_600);
    let ixs = ctx.resolve_ix(&m, &r, 1, &sign_resolve(&sk, &m, 1));
    ctx.send(&ixs, &[]).expect("resolve");
    expect_err(seal(&mut ctx, &m, &b), ALREADY_RESOLVED);
}

// ---------------------------------------------------------------- Task 4

const CLOSE: i64 = T0 + 3_600;
const REVEAL_END: i64 = CLOSE + 3_600; // resolved at CLOSE, 1 h window
const DEADLINE: i64 = CLOSE + 86_400;

pub fn sign_payout(sk: &[u8], market: &Pubkey, c: &[u8; 32], destination: &Pubkey) -> Vec<u8> {
    let mut k = SigningKeyStandard::decode(sk).expect("signing key");
    let mut sig = vec![0u8; signature_size(k.get_logn())];
    k.sign(&mut OsRng, &DOMAIN_NONE, &HASH_ID_RAW, &payout_digest(market, c, destination), &mut sig);
    sig
}

fn vec_arg(v: &[u8]) -> Vec<u8> {
    let mut a = (v.len() as u32).to_le_bytes().to_vec();
    a.extend_from_slice(v);
    a
}

impl Ctx {
    fn preimage_args(side: u8, salt: &[u8; 32], key_hash: &[u8; 32]) -> Vec<u8> {
        let mut a = vec![side];
        a.extend_from_slice(salt);
        a.extend_from_slice(key_hash);
        a
    }

    pub fn register_bettor_ix(&self, key_hash: &[u8; 32], vk: &[u8]) -> Instruction {
        let mut data = disc("register_bettor_key").to_vec();
        data.extend_from_slice(key_hash);
        data.extend_from_slice(&vec_arg(vk));
        Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(pda(&[b"bettor", key_hash]), false),
                AccountMeta::new(self.authority.pubkey(), true),
                AccountMeta::new_readonly(system_program::ID, false),
            ],
            data,
        }
    }

    /// The bettor's vk goes on chain (in one transaction) only when it is needed.
    pub fn register_bettor(&mut self, b: &Bet) {
        if self.svm.get_account(&pda(&[b"bettor", &b.key_hash])).is_none() {
            let ix = self.register_bettor_ix(&b.key_hash, &b.vk);
            self.send(&[ix], &[]).expect("register_bettor_key");
        }
    }

    pub fn reveal_ix(&self, market: &Pubkey, ticket: &Pubkey, side: u8, salt: &[u8; 32], key_hash: &[u8; 32]) -> Instruction {
        let mut data = disc("reveal").to_vec();
        data.extend_from_slice(&Self::preimage_args(side, salt, key_hash));
        Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![AccountMeta::new(*market, false), AccountMeta::new(*ticket, false)],
            data,
        }
    }

    /// `key_hash` names the BettorKey account; the program checks it is the ticket's.
    pub fn claim_ix(&self, market: &Pubkey, c: &[u8; 32], key_hash: &[u8; 32], destination: &Pubkey, sig: &[u8]) -> Vec<Instruction> {
        let mut data = disc("claim").to_vec();
        data.extend_from_slice(&vec_arg(sig));
        vec![
            ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
            Instruction {
                program_id: PROGRAM_ID,
                accounts: vec![
                    AccountMeta::new(*market, false),
                    AccountMeta::new(pda(&[b"ticket", market.as_ref(), c]), false),
                    AccountMeta::new(pda(&[b"pot", market.as_ref()]), false),
                    AccountMeta::new(*destination, false),
                    AccountMeta::new_readonly(self.mint, false),
                    AccountMeta::new_readonly(pda(&[b"bettor", key_hash]), false),
                    AccountMeta::new_readonly(spl_token::id(), false),
                ],
                data,
            },
        ]
    }

    pub fn sweep_ix(&self, market: &Pubkey) -> Instruction {
        Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(*market, false),
                AccountMeta::new(pda(&[b"pot", market.as_ref()]), false),
                AccountMeta::new(self.treasury, false),
                AccountMeta::new_readonly(self.mint, false),
                AccountMeta::new_readonly(spl_token::id(), false),
            ],
            data: disc("sweep").to_vec(),
        }
    }

    pub fn refund_ix(&self, market: &Pubkey, b: &Bet, destination: &Pubkey, sig: &[u8]) -> Vec<Instruction> {
        let mut data = disc("refund").to_vec();
        data.extend_from_slice(&Self::preimage_args(b.side, &b.salt, &b.key_hash));
        data.extend_from_slice(&vec_arg(sig));
        vec![
            ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
            Instruction {
                program_id: PROGRAM_ID,
                accounts: vec![
                    AccountMeta::new(*market, false),
                    AccountMeta::new(pda(&[b"ticket", market.as_ref(), &b.c]), false),
                    AccountMeta::new(pda(&[b"pot", market.as_ref()]), false),
                    AccountMeta::new(*destination, false),
                    AccountMeta::new_readonly(self.mint, false),
                    AccountMeta::new_readonly(pda(&[b"bettor", &b.key_hash]), false),
                    AccountMeta::new_readonly(spl_token::id(), false),
                ],
                data,
            },
        ]
    }

    pub fn refund_unsealed_ix(&self, market: &Pubkey, b: &Bet, destination: &Pubkey, sig: &[u8]) -> Vec<Instruction> {
        let mut data = disc("refund_unsealed").to_vec();
        data.extend_from_slice(&Self::preimage_args(b.side, &b.salt, &b.key_hash));
        data.extend_from_slice(&vec_arg(sig));
        vec![
            ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
            Instruction {
                program_id: PROGRAM_ID,
                accounts: vec![
                    AccountMeta::new_readonly(*market, false),
                    AccountMeta::new(pda(&[b"ticket", market.as_ref(), &b.c]), false),
                    AccountMeta::new(pda(&[b"escrow", market.as_ref(), &b.c]), false),
                    AccountMeta::new(*destination, false),
                    AccountMeta::new_readonly(self.mint, false),
                    AccountMeta::new_readonly(pda(&[b"bettor", &b.key_hash]), false),
                    AccountMeta::new(self.authority.pubkey(), true),
                    AccountMeta::new_readonly(spl_token::id(), false),
                ],
                data,
            },
        ]
    }

    pub fn reveal(&mut self, m: &Pubkey, b: &Bet) -> Result<u64, TransactionError> {
        let t = pda(&[b"ticket", m.as_ref(), &b.c]);
        let ix = self.reveal_ix(m, &t, b.side, &b.salt, &b.key_hash);
        self.send(&[ix], &[])
    }

    /// The bettor registers its key, picks a fresh destination and signs it.
    pub fn claim(&mut self, m: &Pubkey, b: &Bet) -> (Result<u64, TransactionError>, Pubkey) {
        self.register_bettor(b);
        let tok = self.token_account(&Pubkey::new_unique());
        let ixs = self.claim_ix(m, &b.c, &b.key_hash, &tok, &sign_payout(&b.sk, m, &b.c, &tok));
        (self.send(&ixs, &[]), tok)
    }

    pub fn refund(&mut self, m: &Pubkey, b: &Bet) -> (Result<u64, TransactionError>, Pubkey) {
        self.register_bettor(b);
        let tok = self.token_account(&Pubkey::new_unique());
        let ixs = self.refund_ix(m, b, &tok, &sign_payout(&b.sk, m, &b.c, &tok));
        (self.send(&ixs, &[]), tok)
    }

    pub fn refund_unsealed(&mut self, m: &Pubkey, b: &Bet) -> (Result<u64, TransactionError>, Pubkey) {
        self.register_bettor(b);
        let tok = self.token_account(&Pubkey::new_unique());
        let ixs = self.refund_unsealed_ix(m, b, &tok, &sign_payout(&b.sk, m, &b.c, &tok));
        (self.send(&ixs, &[]), tok)
    }

    /// Bytes on the wire, signed by one fee payer: what a validator sees.
    pub fn wire_len(&self, ixs: &[Instruction]) -> usize {
        let tx = Transaction::new_signed_with_payer(ixs, Some(&self.authority.pubkey()), &[&self.authority], self.svm.latest_blockhash());
        bincode::serialize(&tx).unwrap().len()
    }
}

/// A Falcon market with sealed bets on `sides`; returns (market, bets, sk, resolver).
pub fn sealed_market(ctx: &mut Ctx, sides: &[u8]) -> (Pubkey, Vec<Bet>, Vec<u8>, Pubkey) {
    let (m, sk, r) = falcon_market(ctx, 3_600);
    let bets: Vec<Bet> = sides
        .iter()
        .map(|&s| {
            let b = paid_ticket(ctx, &m, s, TICKET);
            seal(ctx, &m, &b).expect("seal");
            b
        })
        .collect();
    (m, bets, sk, r)
}

pub fn resolve_now(ctx: &mut Ctx, m: &Pubkey, sk: &[u8], r: &Pubkey, outcome: u8) {
    warp(ctx, CLOSE);
    let ixs = ctx.resolve_ix(m, r, outcome, &sign_resolve(sk, m, outcome));
    ctx.send(&ixs, &[]).expect("resolve");
}

#[test]
fn reveal_winner() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1, 0]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    ctx.reveal(&m, &bets[0]).expect("reveal");
    let t = ctx.ticket(&pda(&[b"ticket", m.as_ref(), &bets[0].c]));
    assert_eq!((t.state, t.key_hash), (2, bets[0].key_hash));
    assert_eq!(ctx.market(&m).winners, 1);
}

#[test]
fn reveal_wrong_salt() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    let b = &bets[0];
    let t = pda(&[b"ticket", m.as_ref(), &b.c]);
    let ix = ctx.reveal_ix(&m, &t, b.side, &[0u8; 32], &b.key_hash);
    expect_err(ctx.send(&[ix], &[]), COMMITMENT_MISMATCH);
}

#[test]
fn reveal_with_other_key_is_a_mismatch() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    let b = &bets[0];
    let t = pda(&[b"ticket", m.as_ref(), &b.c]);
    let ix = ctx.reveal_ix(&m, &t, b.side, &b.salt, &[7u8; 32]);
    expect_err(ctx.send(&[ix], &[]), COMMITMENT_MISMATCH);
}

#[test]
fn reveal_losing_side() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[0]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    expect_err(ctx.reveal(&m, &bets[0]), LOSING_SIDE);
}

#[test]
fn reveal_unsealed() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 1, TICKET);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    expect_err(ctx.reveal(&m, &b), TICKET_NOT_SEALED);
}

#[test]
fn reveal_before_resolve() {
    let mut ctx = setup();
    let (m, bets, _sk, _r) = sealed_market(&mut ctx, &[1]);
    warp(&mut ctx, CLOSE);
    expect_err(ctx.reveal(&m, &bets[0]), NOT_RESOLVED);
}

#[test]
fn reveal_after_window() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    warp(&mut ctx, REVEAL_END);
    expect_err(ctx.reveal(&m, &bets[0]), REVEAL_WINDOW_CLOSED);
}

/// A stranger who copies the reveal gets nothing: the money only moves on a
/// signature by the bettor's own Falcon key.
#[test]
fn reveal_copied_by_third_party_cannot_redirect() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    let b = &bets[0];
    let stranger = Keypair::new();
    ctx.svm.airdrop(&stranger.pubkey(), 1_000_000_000).unwrap();
    let t = pda(&[b"ticket", m.as_ref(), &b.c]);
    let ix = ctx.reveal_ix(&m, &t, b.side, &b.salt, &b.key_hash);
    let tx = Transaction::new_signed_with_payer(&[ix], Some(&stranger.pubkey()), &[&stranger], ctx.svm.latest_blockhash());
    ctx.svm.send_transaction(tx).expect("stranger reveal");
    assert_eq!(ctx.ticket(&t).key_hash, b.key_hash);
    warp(&mut ctx, REVEAL_END);
    ctx.register_bettor(b);
    // the stranger signs its own destination with its own Falcon key
    let (their_sk, _) = falcon_keypair();
    let theirs = ctx.token_account(&stranger.pubkey());
    let ixs = ctx.claim_ix(&m, &b.c, &b.key_hash, &theirs, &sign_payout(&their_sk, &m, &b.c, &theirs));
    expect_err(ctx.send(&ixs, &[]), BAD_SIGNATURE);
    assert_eq!(ctx.balance(&theirs), 0);
}

/// The copy bot's best move: take the bettor's claim signature from the
/// mempool and resubmit it with its own destination. The signature covers the
/// destination, so the program refuses it.
#[test]
fn claim_replayed_signature_to_other_destination() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    let b = &bets[0];
    ctx.reveal(&m, b).unwrap();
    warp(&mut ctx, REVEAL_END);
    ctx.register_bettor(b);
    let mine = ctx.token_account(&Pubkey::new_unique());
    let sig = sign_payout(&b.sk, &m, &b.c, &mine);
    let bots = ctx.token_account(&Pubkey::new_unique());
    let ixs = ctx.claim_ix(&m, &b.c, &b.key_hash, &bots, &sig);
    expect_err(ctx.send(&ixs, &[]), BAD_SIGNATURE);
    // the bettor's own transaction still lands
    let ixs = ctx.claim_ix(&m, &b.c, &b.key_hash, &mine, &sig);
    ctx.send(&ixs, &[]).expect("bettor claim");
    assert_eq!((ctx.balance(&mine), ctx.balance(&bots)), (960_694, 0)); // the pot less the 2% fee
}

#[test]
fn claim_with_bettor_key_of_other_ticket() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1, 1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    ctx.reveal(&m, &bets[0]).unwrap();
    warp(&mut ctx, REVEAL_END);
    // bettor 1 signs for ticket 0 and names its own (registered) key account
    ctx.register_bettor(&bets[1]);
    let tok = ctx.token_account(&Pubkey::new_unique());
    let sig = sign_payout(&bets[1].sk, &m, &bets[0].c, &tok);
    let ixs = ctx.claim_ix(&m, &bets[0].c, &bets[1].key_hash, &tok, &sig);
    expect_err(ctx.send(&ixs, &[]), CONSTRAINT_SEEDS);
}

#[test]
fn claim_without_registered_key() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    let b = &bets[0];
    ctx.reveal(&m, b).unwrap();
    warp(&mut ctx, REVEAL_END);
    let tok = ctx.token_account(&Pubkey::new_unique());
    let ixs = ctx.claim_ix(&m, &b.c, &b.key_hash, &tok, &sign_payout(&b.sk, &m, &b.c, &tok));
    expect_err(ctx.send(&ixs, &[]), ACCOUNT_NOT_INITIALIZED);
}

#[test]
fn claim_before_window_end() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    ctx.reveal(&m, &bets[0]).unwrap();
    expect_err(ctx.claim(&m, &bets[0]).0, REVEAL_WINDOW_OPEN);
}

#[test]
fn claim_pays_share_once() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1, 0]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    ctx.reveal(&m, &bets[0]).unwrap();
    warp(&mut ctx, REVEAL_END);
    let (res, tok) = ctx.claim(&m, &bets[0]);
    let cu = res.expect("claim");
    println!("claim with FN-DSA-512 verification: {cu} CU");
    assert!(cu < 1_400_000);
    // 2% of the pot is the market's fee: the winner gets the other 98%
    assert_eq!(ctx.balance(&tok), 1_921_388);
    let b = &bets[0];
    let ixs = ctx.claim_ix(&m, &b.c, &b.key_hash, &tok, &sign_payout(&b.sk, &m, &b.c, &tok));
    expect_err(ctx.send(&ixs, &[]), NOT_REVEALED);
    let v = ctx.market(&m);
    assert_eq!((v.share, v.claimed), (1_921_388, 1));
    // the fee stays in the pot and goes to the treasury on sweep
    let treasury = ctx.treasury;
    let before = ctx.balance(&treasury);
    let ix = ctx.sweep_ix(&m);
    ctx.send(&[ix], &[]).expect("sweep");
    assert_eq!(ctx.balance(&treasury) - before, 39_212);
    assert_eq!(1_921_388 + 39_212, 2 * TICKET);
}

#[test]
fn claim_to_token_account_of_other_mint() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    let b = &bets[0];
    ctx.reveal(&m, b).unwrap();
    warp(&mut ctx, REVEAL_END);
    ctx.register_bettor(b);
    // a second mint and a token account of it
    let other = Keypair::new();
    let acct = Keypair::new();
    let a = ctx.authority.pubkey();
    let mint_rent = ctx.svm.minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN);
    let acct_rent = ctx.svm.minimum_balance_for_rent_exemption(spl_token::state::Account::LEN);
    let ixs = [
        system_instruction::create_account(&a, &other.pubkey(), mint_rent, spl_token::state::Mint::LEN as u64, &spl_token::id()),
        spl_token::instruction::initialize_mint2(&spl_token::id(), &other.pubkey(), &a, None, DECIMALS).unwrap(),
        system_instruction::create_account(&a, &acct.pubkey(), acct_rent, spl_token::state::Account::LEN as u64, &spl_token::id()),
        spl_token::instruction::initialize_account3(&spl_token::id(), &acct.pubkey(), &other.pubkey(), &a).unwrap(),
    ];
    ctx.send(&ixs, &[&other, &acct]).unwrap();
    let dest = acct.pubkey();
    let ixs = ctx.claim_ix(&m, &b.c, &b.key_hash, &dest, &sign_payout(&b.sk, &m, &b.c, &dest));
    expect_err(ctx.send(&ixs, &[]), WRONG_PAYOUT_ACCOUNT);
}

#[test]
fn three_winners_uneven_pot() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1, 1, 1, 0]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    for b in &bets[..3] {
        ctx.reveal(&m, b).unwrap();
    }
    warp(&mut ctx, REVEAL_END);
    let treasury = ctx.treasury;
    let before = ctx.balance(&treasury);
    // sweeping before every revealed winner is paid is refused
    let ix = ctx.sweep_ix(&m);
    expect_err(ctx.send(&[ix], &[]), UNCLAIMED_WINNERS);
    for b in &bets[..3] {
        let (res, tok) = ctx.claim(&m, b);
        res.expect("claim");
        assert_eq!(ctx.balance(&tok), 1_280_925);
    }
    let ix = ctx.sweep_ix(&m);
    ctx.send(&[ix], &[]).expect("sweep");
    let dust = ctx.balance(&treasury) - before;
    let v = ctx.market(&m);
    // fee (2% of the pot) plus rounding dust
    assert_eq!((v.pot, v.share, dust, v.phase), (4 * TICKET, 1_280_925, 78_425, 2));
    assert_eq!(v.share * 3 + dust, v.pot);
    assert_eq!(ctx.balance(&pda(&[b"pot", m.as_ref()])), 0);
}

#[test]
fn register_bettor_key_stores_vk() {
    let mut ctx = setup();
    let (_sk, vk) = falcon_keypair();
    let h = key_hash(&vk);
    let ix = ctx.register_bettor_ix(&h, &vk);
    ctx.send(&[ix], &[]).expect("register");
    let d = ctx.svm.get_account(&pda(&[b"bettor", &h])).expect("bettor key").data;
    assert_eq!(&d[..8], &acct_disc("BettorKey"));
    assert_eq!((&d[8..40], &d[40..40 + VK_LEN]), (&h[..], &vk[..]));
}

#[test]
fn register_bettor_key_hash_mismatch() {
    let mut ctx = setup();
    let (_sk, vk) = falcon_keypair();
    let ix = ctx.register_bettor_ix(&[7u8; 32], &vk);
    expect_err(ctx.send(&[ix], &[]), BAD_BETTOR_KEY);
}

#[test]
fn register_bettor_key_not_falcon() {
    let mut ctx = setup();
    let vk = vec![0xffu8; VK_LEN];
    let ix = ctx.register_bettor_ix(&key_hash(&vk), &vk);
    expect_err(ctx.send(&[ix], &[]), BAD_BETTOR_KEY);
}

#[test]
fn seal_after_resolve_then_refund_unsealed() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    // opened while open, payment lands after the resolution
    let b = paid_ticket(&mut ctx, &m, 1, TICKET);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    expect_err(seal(&mut ctx, &m, &b), ALREADY_RESOLVED);
    let (res, tok) = ctx.refund_unsealed(&m, &b);
    res.expect("refund_unsealed");
    assert_eq!(ctx.balance(&tok), TICKET);
    let t = ctx.ticket(&pda(&[b"ticket", m.as_ref(), &b.c]));
    assert_eq!((t.state, t.key_hash), (4, b.key_hash));
}

#[test]
fn refund_unsealed_while_open_refused() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 1, TICKET);
    expect_err(ctx.refund_unsealed(&m, &b).0, DEADLINE_NOT_PASSED);
}

#[test]
fn refund_unsealed_replayed_signature_to_other_destination() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    let b = paid_ticket(&mut ctx, &m, 1, TICKET);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    ctx.register_bettor(&b);
    let mine = ctx.token_account(&Pubkey::new_unique());
    let bots = ctx.token_account(&Pubkey::new_unique());
    let ixs = ctx.refund_unsealed_ix(&m, &b, &bots, &sign_payout(&b.sk, &m, &b.c, &mine));
    expect_err(ctx.send(&ixs, &[]), BAD_SIGNATURE);
}

#[test]
fn zero_tickets_and_zero_winners_sweep() {
    let mut ctx = setup();
    // no tickets at all
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    warp(&mut ctx, REVEAL_END);
    let ix = ctx.sweep_ix(&m);
    ctx.send(&[ix], &[]).expect("sweep empty");
    assert_eq!(ctx.market(&m).phase, 2);
    // tickets, nobody on the winning side reveals
    let mut ctx = setup();
    let (m, _bets, sk, r) = sealed_market(&mut ctx, &[0, 0]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    warp(&mut ctx, REVEAL_END);
    let treasury = ctx.treasury;
    let before = ctx.balance(&treasury);
    let ix = ctx.sweep_ix(&m);
    ctx.send(&[ix], &[]).expect("sweep no winners");
    assert_eq!(ctx.balance(&treasury) - before, 2 * TICKET);
}

#[test]
fn sweep_before_window_end() {
    let mut ctx = setup();
    let (m, _bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    let ix = ctx.sweep_ix(&m);
    expect_err(ctx.send(&[ix], &[]), REVEAL_WINDOW_OPEN);
}

#[test]
fn refund_before_deadline() {
    let mut ctx = setup();
    let (m, bets, _sk, _r) = sealed_market(&mut ctx, &[1]);
    warp(&mut ctx, DEADLINE);
    expect_err(ctx.refund(&m, &bets[0]).0, DEADLINE_NOT_PASSED);
}

#[test]
fn refund_after_deadline_pays_ticket_amount() {
    let mut ctx = setup();
    let (m, bets, _sk, _r) = sealed_market(&mut ctx, &[1, 0]);
    warp(&mut ctx, DEADLINE + 1);
    for b in &bets {
        let (res, tok) = ctx.refund(&m, b);
        res.expect("refund");
        assert_eq!(ctx.balance(&tok), TICKET);
        expect_err(ctx.refund(&m, b).0, TICKET_NOT_SEALED);
    }
    assert_eq!(ctx.balance(&pda(&[b"pot", m.as_ref()])), 0);
}

#[test]
fn refund_replayed_signature_to_other_destination() {
    let mut ctx = setup();
    let (m, bets, _sk, _r) = sealed_market(&mut ctx, &[1]);
    warp(&mut ctx, DEADLINE + 1);
    let b = &bets[0];
    ctx.register_bettor(b);
    let mine = ctx.token_account(&Pubkey::new_unique());
    let bots = ctx.token_account(&Pubkey::new_unique());
    let ixs = ctx.refund_ix(&m, b, &bots, &sign_payout(&b.sk, &m, &b.c, &mine));
    expect_err(ctx.send(&ixs, &[]), BAD_SIGNATURE);
}

#[test]
fn refund_of_resolved_market_refused() {
    let mut ctx = setup();
    let (m, bets, sk, r) = sealed_market(&mut ctx, &[1]);
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    warp(&mut ctx, DEADLINE + 1);
    expect_err(ctx.refund(&m, &bets[0]).0, ALREADY_RESOLVED);
}

/// The vk (897 B) and a signature (up to 666 B) never travel together, and each
/// payout transaction fits the 1232-byte packet with a compute-budget instruction.
#[test]
fn falcon_transactions_fit_in_a_packet() {
    let mut ctx = setup();
    let (m, bets, _sk, _r) = sealed_market(&mut ctx, &[1]);
    let b = &bets[0];
    let dest = Pubkey::new_unique();
    let sig = vec![0u8; signature_size(FN_DSA_LOGN_512)];
    let sizes = [
        ("register_bettor_key", ctx.wire_len(&[ctx.register_bettor_ix(&b.key_hash, &b.vk)])),
        ("claim", ctx.wire_len(&ctx.claim_ix(&m, &b.c, &b.key_hash, &dest, &sig))),
        ("refund", ctx.wire_len(&ctx.refund_ix(&m, b, &dest, &sig))),
        ("refund_unsealed", ctx.wire_len(&ctx.refund_unsealed_ix(&m, b, &dest, &sig))),
    ];
    for (name, len) in sizes {
        println!("{name}: {len} bytes");
        assert!(len <= 1232, "{name} is {len} bytes");
    }
}

#[test]
fn vectors_match_client() {
    let m = Pubkey::new_from_array([1; 32]);
    let hex = |b: [u8; 32]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    // computed independently with Python hashlib (07/12)
    assert_eq!(hex(commitment(&m, 1, &[2; 32], &[3; 32])), "479c7bc6c5757048d5c88f0445d8ae370d430ca0cc5a96b41cf1fc3597bb3354");
    assert_eq!(hex(payout_digest(&m, &[5; 32], &Pubkey::new_from_array([4; 32]))), "0125fe7dac80c1ebb993b0ab967b38f43e07ccd8caa5bcc6ed3ebf787dcfbbc8");
    assert_eq!(hex(resolve_digest(&m, 1)), "835a4dda2280067cee0273fb13120d5909b1198a3c6707cd960c9af5e3206025");
}

// ---- fast path: a sealed bet in one transaction, no STARK ------------------
// The side is hidden by the commitment; the money only moves on the bettor's
// Falcon signature (claim, refund). What it does not hide: the funding wallet.

impl Ctx {
    pub fn bet_direct_ix(&self, market: &Pubkey, c: &[u8; 32], funding: &Pubkey, funder: &Pubkey) -> Instruction {
        let mut data = disc("bet_direct").to_vec();
        data.extend_from_slice(c);
        Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![
                AccountMeta::new(*market, false),
                AccountMeta::new(pda(&[b"ticket", market.as_ref(), c]), false),
                AccountMeta::new(pda(&[b"pot", market.as_ref()]), false),
                AccountMeta::new(*funding, false),
                AccountMeta::new_readonly(self.mint, false),
                AccountMeta::new_readonly(*funder, true),
                AccountMeta::new(self.authority.pubkey(), true),
                AccountMeta::new_readonly(spl_token::id(), false),
                AccountMeta::new_readonly(system_program::ID, false),
            ],
            data,
        }
    }
}

/// A direct bet funded from a token account the authority owns.
pub fn direct_bet(ctx: &mut Ctx, m: &Pubkey, side: u8, fund: u64) -> (Bet, Result<u64, TransactionError>, Pubkey) {
    let salt: [u8; 32] = Pubkey::new_unique().to_bytes();
    let (sk, vk) = falcon_keypair();
    let key_hash = key_hash(&vk);
    let c = commitment(m, side, &salt, &key_hash);
    let owner = ctx.authority.pubkey();
    let funding = ctx.token_account(&owner);
    if fund > 0 {
        ctx.fund(&funding, fund);
    }
    let ix = ctx.bet_direct_ix(m, &c, &funding, &owner);
    let res = ctx.send(&[ix], &[]);
    let none = Pubkey::default();
    (Bet { c, side, salt, sk, vk, key_hash, nullifier: [0; 32], buffer: none, record: none }, res, funding)
}

#[test]
fn bet_direct_seals_in_one_transaction() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    let (b, res, funding) = direct_bet(&mut ctx, &m, 1, TICKET);
    let cu = res.expect("bet_direct");
    let ix = ctx.bet_direct_ix(&m, &b.c, &funding, &ctx.authority.pubkey());
    println!("bet_direct: {cu} CU, {} bytes", ctx.wire_len(&[ix]));
    let t = ctx.ticket(&pda(&[b"ticket", m.as_ref(), &b.c]));
    assert_eq!((t.state, t.commitment, t.key_hash), (1, b.c, [0u8; 32]));
    assert_eq!(ctx.balance(&pda(&[b"pot", m.as_ref()])), TICKET);
    assert_eq!(ctx.balance(&funding), 0);
    let v = ctx.market(&m);
    assert_eq!((v.pot, v.sealed_count), (TICKET, 1));
}

#[test]
fn bet_direct_winner_claims_with_falcon() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    let (yes, res, _) = direct_bet(&mut ctx, &m, 1, TICKET);
    res.unwrap();
    let (_no, res, _) = direct_bet(&mut ctx, &m, 0, TICKET);
    res.unwrap();
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    ctx.reveal(&m, &yes).unwrap();
    warp(&mut ctx, REVEAL_END);
    let (res, tok) = ctx.claim(&m, &yes);
    res.expect("claim");
    assert_eq!(ctx.balance(&tok), 1_921_388); // both tickets less the 2% fee
}

#[test]
fn bet_direct_replayed_payout_signature_to_other_destination() {
    let mut ctx = setup();
    let (m, sk, r) = falcon_market(&mut ctx, 3_600);
    let (b, res, _) = direct_bet(&mut ctx, &m, 1, TICKET);
    res.unwrap();
    resolve_now(&mut ctx, &m, &sk, &r, 1);
    ctx.reveal(&m, &b).unwrap();
    warp(&mut ctx, REVEAL_END);
    ctx.register_bettor(&b);
    let owner = ctx.authority.pubkey();
    let (mine, thief) = (ctx.token_account(&owner), ctx.token_account(&Pubkey::new_unique()));
    let sig = sign_payout(&b.sk, &m, &b.c, &mine);
    expect_err(ctx.send(&ctx.claim_ix(&m, &b.c, &b.key_hash, &thief, &sig), &[]), BAD_SIGNATURE);
    ctx.send(&ctx.claim_ix(&m, &b.c, &b.key_hash, &mine, &sig), &[]).expect("own claim");
}

#[test]
fn bet_direct_after_close() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    warp(&mut ctx, CLOSE);
    expect_err(direct_bet(&mut ctx, &m, 1, TICKET).1, AFTER_CLOSE);
}

#[test]
fn bet_direct_underfunded() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    // spl-token InsufficientFunds = 1
    expect_err(direct_bet(&mut ctx, &m, 1, TICKET - 1).1, 1);
    assert_eq!(ctx.market(&m).sealed_count, 0);
}

#[test]
fn bet_direct_same_commitment_twice() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    let (b, res, _) = direct_bet(&mut ctx, &m, 1, TICKET);
    res.unwrap();
    let owner = ctx.authority.pubkey();
    let funding = ctx.token_account(&owner);
    ctx.fund(&funding, TICKET);
    ctx.svm.expire_blockhash();
    assert!(ctx.send(&[ctx.bet_direct_ix(&m, &b.c, &funding, &owner)], &[]).is_err());
    assert_eq!(ctx.market(&m).sealed_count, 1);
}

#[test]
fn bet_direct_funding_of_other_mint() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    let owner = ctx.authority.pubkey();
    let other = Keypair::new();
    let rent = ctx.svm.minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN);
    let ixs = [
        system_instruction::create_account(&owner, &other.pubkey(), rent, spl_token::state::Mint::LEN as u64, &spl_token::id()),
        spl_token::instruction::initialize_mint2(&spl_token::id(), &other.pubkey(), &owner, None, DECIMALS).unwrap(),
    ];
    ctx.send(&ixs, &[&other]).unwrap();
    let acct = Keypair::new();
    let rent = ctx.svm.minimum_balance_for_rent_exemption(spl_token::state::Account::LEN);
    let ixs = [
        system_instruction::create_account(&owner, &acct.pubkey(), rent, spl_token::state::Account::LEN as u64, &spl_token::id()),
        spl_token::instruction::initialize_account3(&spl_token::id(), &acct.pubkey(), &other.pubkey(), &owner).unwrap(),
        spl_token::instruction::mint_to(&spl_token::id(), &other.pubkey(), &acct.pubkey(), &owner, &[], TICKET).unwrap(),
    ];
    ctx.send(&ixs, &[&acct]).unwrap();
    let c = commitment(&m, 1, &[7; 32], &[8; 32]);
    expect_err(ctx.send(&[ctx.bet_direct_ix(&m, &c, &acct.pubkey(), &owner)], &[]), WRONG_FUNDING_ACCOUNT);
}

#[test]
fn bet_direct_refund_after_deadline() {
    let mut ctx = setup();
    let (m, _sk, _r) = falcon_market(&mut ctx, 3_600);
    let (b, res, _) = direct_bet(&mut ctx, &m, 0, TICKET);
    res.unwrap();
    warp(&mut ctx, DEADLINE + 1);
    let (res, tok) = ctx.refund(&m, &b);
    res.expect("refund");
    assert_eq!(ctx.balance(&tok), TICKET);
}
