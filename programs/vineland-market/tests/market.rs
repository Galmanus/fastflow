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

const PROGRAM_ID: Pubkey = solana_sdk::pubkey!("6kwvkZuQFu1sfurAxku5xQhXPitm65PYKe3ZoTF54YGD");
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
const BAD_CONFIG: u32 = 6022;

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

/// C = sha256("vsm-ticket-v1" ‖ market ‖ side ‖ salt ‖ payout)
pub fn commitment(market: &Pubkey, side: u8, salt: &[u8; 32], payout: &Pubkey) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vsm-ticket-v1");
    h.update(market.as_ref());
    h.update([side]);
    h.update(salt);
    h.update(payout.as_ref());
    h.finalize().into()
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
        }
    }
}

pub struct TicketView {
    pub market: Pubkey,
    pub commitment: [u8; 32],
    pub state: u8,
    pub payout: Pubkey,
}
impl TicketView {
    fn parse(d: &[u8]) -> Self {
        assert_eq!(&d[..8], &acct_disc("Ticket"));
        TicketView { market: pk(d, 8), commitment: d[40..72].try_into().unwrap(), state: d[72], payout: pk(d, 73) }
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
    let c = commitment(&m, 1, &[3u8; 32], &Pubkey::new_unique());
    let ix = ctx.open_ticket_ix(&m, &c);
    ctx.send(&[ix], &[]).expect("open_ticket");
    let t = ctx.ticket(&pda(&[b"ticket", m.as_ref(), &c]));
    assert_eq!((t.market, t.commitment, t.state, t.payout), (m, c, 0, Pubkey::default()));
    let escrow = pda(&[b"escrow", m.as_ref(), &c]);
    let a = spl_token::state::Account::unpack(&ctx.svm.get_account(&escrow).unwrap().data).unwrap();
    assert_eq!((a.owner, a.mint, a.amount), (m, ctx.mint, 0));
}

#[test]
fn open_ticket_after_close() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    warp(&mut ctx, T0 + 3_600);
    let c = commitment(&m, 0, &[4u8; 32], &Pubkey::new_unique());
    let ix = ctx.open_ticket_ix(&m, &c);
    expect_err(ctx.send(&[ix], &[]), AFTER_CLOSE);
}

#[test]
fn open_ticket_twice() {
    let mut ctx = setup();
    let m = create_market(&mut ctx, 3_600);
    let c = commitment(&m, 1, &[5u8; 32], &Pubkey::new_unique());
    let ix = ctx.open_ticket_ix(&m, &c);
    ctx.send(&[ix.clone()], &[]).expect("first open");
    match ctx.send(&[ix], &[]) {
        Err(TransactionError::InstructionError(0, _)) => {}
        other => panic!("second open must fail at the open ix, got {other:?}"),
    }
}
