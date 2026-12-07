//! The client's own instruction builders (src/market.rs, what `vsm` and the
//! node send to devnet) against the real v2 program binary, in LiteSVM.
//! The program's tests use their own builders; this pins that the client's
//! account order and data layout agree with the program. `seal_ticket` needs
//! the riverrun verifier, so a sealed ticket is written into the account here
//! (state byte, pot, sealed count) instead of proven.
//!
//! Needs programs/vineland-market/target/deploy/vineland_market.so (cargo-build-sbf).

use litesvm::LiteSVM;
use solana_sdk::{
    account::Account,
    clock::Clock,
    instruction::{Instruction, InstructionError},
    program_pack::Pack,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    system_instruction,
    transaction::{Transaction, TransactionError},
};
use vineland_client::market::{self as mk, MarketState, TicketState};
use vineland_client::v2;

const T0: i64 = 1_800_000_000;
const NOTE: u64 = 1_000_000;
const FEE_BPS: u16 = 197;
const BAD_SIGNATURE: u32 = 6004;
const COMMITMENT_MISMATCH: u32 = 6014;
const LOSING_SIDE: u32 = 6015;
const ACCOUNT_NOT_INITIALIZED: u32 = 3012;

struct Ctx {
    svm: LiteSVM,
    payer: Keypair,
    mint: Pubkey,
    pool: Pubkey,
    treasury: Pubkey,
    oracle_sk: Vec<u8>,
}

struct Bet {
    side: u8,
    salt: [u8; 32],
    sk: Vec<u8>,
    vk: Vec<u8>,
    kh: [u8; 32],
    c: [u8; 32],
}

fn acct_disc(name: &str) -> [u8; 8] {
    use sha2::{Digest, Sha256};
    Sha256::digest(format!("account:{name}").as_bytes())[..8].try_into().unwrap()
}

impl Ctx {
    fn new() -> Ctx {
        let mut svm = LiteSVM::new();
        let so = concat!(env!("CARGO_MANIFEST_DIR"), "/../programs/vineland-market/target/deploy/vineland_market.so");
        svm.add_program_from_file(mk::MARKET_ID, so).expect("build the program first (cargo-build-sbf)");
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 100_000_000_000).unwrap();
        let mint = Keypair::new();
        let rent = svm.minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN);
        let ixs = [
            system_instruction::create_account(&payer.pubkey(), &mint.pubkey(), rent, spl_token::state::Mint::LEN as u64, &spl_token::id()),
            spl_token::instruction::initialize_mint2(&spl_token::id(), &mint.pubkey(), &payer.pubkey(), None, 6).unwrap(),
        ];
        let tx = Transaction::new_signed_with_payer(&ixs, Some(&payer.pubkey()), &[&payer, &mint], svm.latest_blockhash());
        svm.send_transaction(tx).unwrap();
        let (oracle_sk, oracle_vk) = mk::falcon_keygen();
        let mut ctx = Ctx { svm, payer, mint: mint.pubkey(), pool: Pubkey::new_unique(), treasury: Pubkey::default(), oracle_sk };
        ctx.warp(T0);
        let owner = ctx.payer.pubkey();
        ctx.treasury = ctx.token_account(&owner);

        // A Vineland `Pool` account as the pool program lays it out (same bytes as the program's tests).
        let mut d = vec![0u8; 173];
        d[..8].copy_from_slice(&acct_disc("Pool"));
        d[8..40].copy_from_slice(owner.as_ref());
        d[40..72].copy_from_slice(ctx.mint.as_ref());
        d[72..104].copy_from_slice(ctx.treasury.as_ref());
        d[104..112].copy_from_slice(&NOTE.to_le_bytes());
        d[112..114].copy_from_slice(&FEE_BPS.to_le_bytes());
        ctx.put(ctx.pool, d, v2::POOL_ID);

        // The resolver key, locked, holding a real FN-DSA-512 key (the registration path
        // is the v1 one, unchanged and run on devnet; this test is about v2).
        let (key, bump) = Pubkey::find_program_address(&[b"resolver", owner.as_ref()], &mk::MARKET_ID);
        let mut d = acct_disc("ResolverKey").to_vec();
        d.extend_from_slice(owner.as_ref());
        d.extend_from_slice(&(mk::VK_LEN as u16).to_le_bytes());
        d.push(1);
        d.extend_from_slice(&oracle_vk);
        d.push(bump);
        ctx.put(key, d, mk::MARKET_ID);
        ctx
    }

    fn put(&mut self, key: Pubkey, data: Vec<u8>, owner: Pubkey) {
        let lamports = self.svm.minimum_balance_for_rent_exemption(data.len());
        self.svm.set_account(key, Account { lamports, data, owner, executable: false, rent_epoch: 0 }).unwrap();
    }

    fn patch(&mut self, key: &Pubkey, f: impl FnOnce(&mut Vec<u8>)) {
        let mut a = self.svm.get_account(key).unwrap();
        f(&mut a.data);
        self.svm.set_account(*key, a).unwrap();
    }

    fn warp(&mut self, t: i64) {
        let mut c: Clock = self.svm.get_sysvar();
        c.unix_timestamp = t;
        self.svm.set_sysvar(&c);
    }

    fn send(&mut self, ixs: &[Instruction]) -> Result<u64, TransactionError> {
        let tx = Transaction::new_signed_with_payer(ixs, Some(&self.payer.pubkey()), &[&self.payer], self.svm.latest_blockhash());
        let res = self.svm.send_transaction(tx).map(|m| m.compute_units_consumed).map_err(|f| f.err);
        self.svm.expire_blockhash();
        res
    }

    fn wire_len(&self, ixs: &[Instruction]) -> usize {
        let tx = Transaction::new_signed_with_payer(ixs, Some(&self.payer.pubkey()), &[&self.payer], self.svm.latest_blockhash());
        bincode::serialize(&tx).unwrap().len()
    }

    fn token_account(&mut self, owner: &Pubkey) -> Pubkey {
        let acct = Keypair::new();
        let rent = self.svm.minimum_balance_for_rent_exemption(spl_token::state::Account::LEN);
        let ixs = [
            system_instruction::create_account(&self.payer.pubkey(), &acct.pubkey(), rent, spl_token::state::Account::LEN as u64, &spl_token::id()),
            spl_token::instruction::initialize_account3(&spl_token::id(), &acct.pubkey(), &self.mint, owner).unwrap(),
        ];
        let tx = Transaction::new_signed_with_payer(&ixs, Some(&self.payer.pubkey()), &[&self.payer, &acct], self.svm.latest_blockhash());
        self.svm.send_transaction(tx).unwrap();
        self.svm.expire_blockhash();
        acct.pubkey()
    }

    fn mint_to(&mut self, to: &Pubkey, amount: u64) {
        let ix = spl_token::instruction::mint_to(&spl_token::id(), &self.mint, to, &self.payer.pubkey(), &[], amount).unwrap();
        self.send(&[ix]).unwrap();
    }

    fn balance(&self, token: &Pubkey) -> u64 {
        spl_token::state::Account::unpack(&self.svm.get_account(token).unwrap().data).unwrap().amount
    }

    fn market(&self, m: &Pubkey) -> MarketState {
        MarketState::parse(&self.svm.get_account(m).unwrap().data).unwrap()
    }

    fn ticket(&self, m: &Pubkey, c: &[u8; 32]) -> TicketState {
        TicketState::parse(&self.svm.get_account(&mk::ticket_address(m, c)).unwrap().data).unwrap()
    }

    /// mk::create_market_ix, as `vsm create` sends it.
    fn create_market(&mut self, id: u64, close: i64, deadline: i64, window: i64) -> Pubkey {
        let owner = self.payer.pubkey();
        let resolver = mk::resolver_address(&owner);
        let ix = mk::create_market_ix(&owner, id, [7; 32], close, deadline, window, &self.pool, &self.mint, &self.treasury, &resolver);
        self.send(&[ix]).expect("create_market (client builder)");
        mk::market_address(&owner, id)
    }

    /// mk::open_ticket_ix with a v2 commitment made by the client's own functions.
    fn open(&mut self, m: &Pubkey, side: u8) -> Bet {
        let (sk, vk) = mk::falcon_keygen();
        let kh = mk::key_hash(&vk);
        let salt: [u8; 32] = std::array::from_fn(|i| i as u8 ^ side ^ 0x5a);
        let c = mk::commitment(m, side, &salt, &kh);
        let ix = mk::open_ticket_ix(&self.payer.pubkey(), m, &self.mint, &c);
        self.send(&[ix]).expect("open_ticket (client builder)");
        Bet { side, salt, sk, vk, kh, c }
    }

    /// What a verified Vineland withdrawal + seal_ticket would leave behind.
    fn fake_seal(&mut self, m: &Pubkey, b: &Bet) {
        let amount = self.market(m).ticket_amount;
        self.patch(&mk::ticket_address(m, &b.c), |d| d[72] = 1);
        self.patch(m, |d| {
            let sealed = u32::from_le_bytes(d[242..246].try_into().unwrap()) + 1;
            let pot = u64::from_le_bytes(d[250..258].try_into().unwrap()) + amount;
            d[242..246].copy_from_slice(&sealed.to_le_bytes());
            d[250..258].copy_from_slice(&pot.to_le_bytes());
        });
        let pot = mk::pot_address(m);
        self.mint_to(&pot, amount);
    }
}

fn expect_code(res: Result<u64, TransactionError>, code: u32) {
    match res {
        Err(TransactionError::InstructionError(_, InstructionError::Custom(c))) => assert_eq!(c, code, "wrong error code"),
        other => panic!("expected custom error {code}, got {other:?}"),
    }
}

#[test]
fn client_builders_drive_resolve_reveal_register_claim() {
    let mut ctx = Ctx::new();
    let (close, window) = (T0 + 3600, 600);
    let m = ctx.create_market(1, close, T0 + 86_400, window);
    let yes = ctx.open(&m, 1);
    let no = ctx.open(&m, 0);
    ctx.fake_seal(&m, &yes);
    ctx.fake_seal(&m, &no);
    let amount = ctx.market(&m).ticket_amount;
    assert!(amount > 0 && amount < NOTE, "ticket amount is the note net of the pool fee");

    // The oracle's FN-DSA-512 resolution, through mk::resolve_ixs.
    ctx.warp(close + 5);
    let sig = mk::falcon_sign_resolution(&ctx.oracle_sk, &m, 1).unwrap();
    let ixs = mk::resolve_ixs(&m, &mk::resolver_address(&ctx.payer.pubkey()), 1, &sig);
    ctx.send(&ixs).expect("resolve (client builder)");
    let st = ctx.market(&m);
    assert_eq!((st.phase, st.outcome), (1, 1));

    // Reveal: a loser is refused, a wrong key hash does not open C, the winner opens.
    expect_code(ctx.send(&[mk::reveal_ix(&m, &no.c, no.side, &no.salt, &no.kh)]), LOSING_SIDE);
    expect_code(ctx.send(&[mk::reveal_ix(&m, &yes.c, yes.side, &yes.salt, &no.kh)]), COMMITMENT_MISMATCH);
    ctx.send(&[mk::reveal_ix(&m, &yes.c, yes.side, &yes.salt, &yes.kh)]).expect("reveal (client builder)");
    let t = ctx.ticket(&m, &yes.c);
    assert_eq!((t.state, t.key_hash), (2, yes.kh));

    // Claim after the window, to the winner's associated token account (what `vsm destination` opens).
    ctx.warp(close + 5 + window);
    let owner = Pubkey::new_unique();
    ctx.send(&[v2::create_ata_ix(&ctx.payer.pubkey(), &owner, &ctx.mint)]).expect("create ATA");
    ctx.send(&[v2::create_ata_ix(&ctx.payer.pubkey(), &owner, &ctx.mint)]).expect("create ATA again is a no-op (idempotent)");
    let dest = v2::ata(&owner, &ctx.mint);
    let thief = ctx.token_account(&Pubkey::new_unique());
    let good = mk::falcon_sign_payout(&yes.sk, &m, &yes.c, &dest).unwrap();
    assert!(mk::falcon_verify_payout(&yes.vk, &m, &yes.c, &dest, &good));

    // No key on chain yet: the BettorKey account the client names does not exist.
    match ctx.send(&mk::claim_ixs(&m, &ctx.mint, &yes.c, &yes.kh, &dest, &good)) {
        Err(TransactionError::InstructionError(_, InstructionError::Custom(ACCOUNT_NOT_INITIALIZED))) => {}
        other => panic!("expected AccountNotInitialized, got {other:?}"),
    }
    let reg = mk::register_bettor_key_ix(&ctx.payer.pubkey(), &yes.vk);
    let reg_len = ctx.wire_len(&[reg.clone()]);
    ctx.send(&[reg]).expect("register_bettor_key (client builder)");

    // The winner's signature replayed with another destination: refused on chain.
    expect_code(ctx.send(&mk::claim_ixs(&m, &ctx.mint, &yes.c, &yes.kh, &thief, &good)), BAD_SIGNATURE);
    let claim = mk::claim_ixs(&m, &ctx.mint, &yes.c, &yes.kh, &dest, &good);
    let claim_len = ctx.wire_len(&claim);
    let cu = ctx.send(&claim).expect("claim (client builder)");
    assert_eq!(ctx.balance(&dest), 2 * amount, "one winner takes the whole pot of two tickets");
    assert_eq!(ctx.balance(&thief), 0);
    assert_eq!(ctx.ticket(&m, &yes.c).state, 3);
    assert!(reg_len <= 1232 && claim_len <= 1232, "register {reg_len} B, claim {claim_len} B");
    println!("client claim: {cu} CU, {claim_len} bytes; register_bettor_key: {reg_len} bytes");

    // Every revealed winner is paid: sweep leaves the pot empty.
    ctx.send(&[mk::sweep_ix(&m, &ctx.mint, &ctx.treasury)]).expect("sweep (client builder)");
    assert_eq!(ctx.market(&m).phase, 2);
}

#[test]
fn client_builders_drive_both_refunds() {
    let mut ctx = Ctx::new();
    let (close, deadline) = (T0 + 3600, T0 + 7200);
    let m = ctx.create_market(1, close, deadline, 600);
    let sealed = ctx.open(&m, 1);
    let pending = ctx.open(&m, 0);
    ctx.fake_seal(&m, &sealed);
    let amount = ctx.market(&m).ticket_amount;
    // The pending ticket's withdrawal landed in its escrow but never sealed.
    let escrow = mk::escrow_address(&m, &pending.c);
    ctx.mint_to(&escrow, amount);

    // The resolver stays silent past its deadline: the market is void.
    ctx.warp(deadline + 1);
    for b in [&sealed, &pending] {
        ctx.send(&[mk::register_bettor_key_ix(&ctx.payer.pubkey(), &b.vk)]).expect("register");
    }
    let dest = ctx.token_account(&Pubkey::new_unique());
    let other = ctx.token_account(&Pubkey::new_unique());

    let sig = mk::falcon_sign_payout(&sealed.sk, &m, &sealed.c, &dest).unwrap();
    expect_code(ctx.send(&mk::refund_ixs(&m, &ctx.mint, &sealed.c, sealed.side, &sealed.salt, &sealed.kh, &other, &sig)), BAD_SIGNATURE);
    let ixs = mk::refund_ixs(&m, &ctx.mint, &sealed.c, sealed.side, &sealed.salt, &sealed.kh, &dest, &sig);
    assert!(ctx.wire_len(&ixs) <= 1232);
    ctx.send(&ixs).expect("refund (client builder)");
    assert_eq!(ctx.balance(&dest), amount);
    assert_eq!(ctx.ticket(&m, &sealed.c).state, 4);

    let sig = mk::falcon_sign_payout(&pending.sk, &m, &pending.c, &dest).unwrap();
    let ixs = mk::refund_unsealed_ixs(&ctx.payer.pubkey(), &m, &ctx.mint, &pending.c, pending.side, &pending.salt, &pending.kh, &dest, &sig);
    assert!(ctx.wire_len(&ixs) <= 1232);
    ctx.send(&ixs).expect("refund_unsealed (client builder)");
    assert_eq!(ctx.balance(&dest), 2 * amount);
    assert_eq!(ctx.ticket(&m, &pending.c).state, 4);
    assert!(ctx.svm.get_account(&escrow).is_none_or(|a| a.lamports == 0), "escrow closed");
}
