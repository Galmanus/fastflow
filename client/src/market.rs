//! The off-chain half of the Vineland sealed forecast market
//! (programs/vineland-market): addresses, instructions, the ticket commitment,
//! the Falcon resolver key, account decoding, and the `status --json` view the
//! app reads.

use fn_dsa::{
    sign_key_size, signature_size, vrfy_key_size, KeyPairGenerator, KeyPairGeneratorStandard, SigningKey,
    SigningKeyStandard, DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW,
};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use solana_sdk::{
    compute_budget::ComputeBudgetInstruction,
    instruction::{AccountMeta, Instruction},
    pubkey,
    pubkey::Pubkey,
    system_program,
};

pub const MARKET_ID: Pubkey = pubkey!("6kwvkZuQFu1sfurAxku5xQhXPitm65PYKe3ZoTF54YGD");
pub const TICKET_DOMAIN: &[u8] = b"vsm-ticket-v1";
pub const RESOLVE_DOMAIN: &[u8] = b"vsm-resolve-v1";
pub const VK_LEN: usize = 897;
pub const RESOLVE_CU: u32 = 1_400_000;

fn disc(name: &str) -> [u8; 8] {
    Sha256::digest(format!("global:{name}").as_bytes())[..8].try_into().unwrap()
}
fn account_disc(name: &str) -> [u8; 8] {
    Sha256::digest(format!("account:{name}").as_bytes())[..8].try_into().unwrap()
}
fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &MARKET_ID).0
}

pub fn market_address(authority: &Pubkey, market_id: u64) -> Pubkey {
    pda(&[b"market", authority.as_ref(), &market_id.to_le_bytes()])
}
pub fn pot_address(market: &Pubkey) -> Pubkey {
    pda(&[b"pot", market.as_ref()])
}
pub fn ticket_address(market: &Pubkey, c: &[u8; 32]) -> Pubkey {
    pda(&[b"ticket", market.as_ref(), c])
}
pub fn escrow_address(market: &Pubkey, c: &[u8; 32]) -> Pubkey {
    pda(&[b"escrow", market.as_ref(), c])
}
pub fn resolver_address(oracle: &Pubkey) -> Pubkey {
    pda(&[b"resolver", oracle.as_ref()])
}

/// C = sha256("vsm-ticket-v1" ‖ market ‖ side ‖ salt ‖ payout)
pub fn commitment(market: &Pubkey, side: u8, salt: &[u8; 32], payout: &Pubkey) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(TICKET_DOMAIN);
    h.update(market.as_ref());
    h.update([side]);
    h.update(salt);
    h.update(payout.as_ref());
    h.finalize().into()
}

/// sha256("vsm-resolve-v1" ‖ market ‖ outcome): what the resolver signs.
pub fn resolve_digest(market: &Pubkey, outcome: u8) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(RESOLVE_DOMAIN);
    h.update(market.as_ref());
    h.update([outcome]);
    h.finalize().into()
}

// ---- Falcon (FN-DSA-512, pre-FIPS 206 implementation, fn-dsa 0.4.0) ---------

/// (signing key, verifying key), FN-DSA-512.
pub fn falcon_keygen() -> (Vec<u8>, Vec<u8>) {
    let mut kg = KeyPairGeneratorStandard::default();
    let mut sk = vec![0u8; sign_key_size(FN_DSA_LOGN_512)];
    let mut vk = vec![0u8; vrfy_key_size(FN_DSA_LOGN_512)];
    kg.keygen(FN_DSA_LOGN_512, &mut OsRng, &mut sk, &mut vk);
    (sk, vk)
}

pub fn falcon_sign_resolution(sk: &[u8], market: &Pubkey, outcome: u8) -> Result<Vec<u8>, String> {
    let mut k = SigningKeyStandard::decode(sk).ok_or("not an FN-DSA signing key")?;
    let mut sig = vec![0u8; signature_size(k.get_logn())];
    k.sign(&mut OsRng, &DOMAIN_NONE, &HASH_ID_RAW, &resolve_digest(market, outcome), &mut sig);
    Ok(sig)
}

// ---- instructions --------------------------------------------------------------

fn ix(data: Vec<u8>, accounts: Vec<AccountMeta>) -> Instruction {
    Instruction { program_id: MARKET_ID, accounts, data }
}

pub fn init_resolver_key_ix(oracle: &Pubkey) -> Instruction {
    ix(
        disc("init_resolver_key").to_vec(),
        vec![
            AccountMeta::new(resolver_address(oracle), false),
            AccountMeta::new(*oracle, true),
            AccountMeta::new_readonly(system_program::ID, false),
        ],
    )
}

/// The key in two chunks: it does not fit in one transaction.
pub fn write_resolver_key_ixs(oracle: &Pubkey, vk: &[u8]) -> Vec<Instruction> {
    [(0usize, &vk[..450]), (450, &vk[450..])]
        .into_iter()
        .map(|(off, chunk)| {
            let mut d = disc("write_resolver_key").to_vec();
            d.extend_from_slice(&(off as u16).to_le_bytes());
            d.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            d.extend_from_slice(chunk);
            ix(d, vec![AccountMeta::new(resolver_address(oracle), false), AccountMeta::new(*oracle, true)])
        })
        .collect()
}

pub fn lock_resolver_key_ix(oracle: &Pubkey) -> Instruction {
    ix(
        disc("lock_resolver_key").to_vec(),
        vec![AccountMeta::new(resolver_address(oracle), false), AccountMeta::new(*oracle, true)],
    )
}

#[allow(clippy::too_many_arguments)]
pub fn create_market_ix(
    authority: &Pubkey,
    market_id: u64,
    question_hash: [u8; 32],
    close_ts: i64,
    resolve_deadline_ts: i64,
    reveal_window_secs: i64,
    pool: &Pubkey,
    mint: &Pubkey,
    treasury: &Pubkey,
    resolver: &Pubkey,
) -> Instruction {
    let market = market_address(authority, market_id);
    let mut d = disc("create_market").to_vec();
    d.extend_from_slice(&market_id.to_le_bytes());
    d.extend_from_slice(&question_hash);
    d.extend_from_slice(&close_ts.to_le_bytes());
    d.extend_from_slice(&resolve_deadline_ts.to_le_bytes());
    d.extend_from_slice(&reveal_window_secs.to_le_bytes());
    ix(
        d,
        vec![
            AccountMeta::new(market, false),
            AccountMeta::new(pot_address(&market), false),
            AccountMeta::new_readonly(*pool, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(*treasury, false),
            AccountMeta::new_readonly(*resolver, false),
            AccountMeta::new(*authority, true),
            AccountMeta::new_readonly(spl_token::id(), false),
            AccountMeta::new_readonly(system_program::ID, false),
        ],
    )
}

pub fn open_ticket_ix(payer: &Pubkey, market: &Pubkey, mint: &Pubkey, c: &[u8; 32]) -> Instruction {
    let mut d = disc("open_ticket").to_vec();
    d.extend_from_slice(c);
    ix(
        d,
        vec![
            AccountMeta::new_readonly(*market, false),
            AccountMeta::new(ticket_address(market, c), false),
            AccountMeta::new(escrow_address(market, c), false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(spl_token::id(), false),
            AccountMeta::new_readonly(system_program::ID, false),
        ],
    )
}

#[allow(clippy::too_many_arguments)]
pub fn seal_ticket_ix(
    payer: &Pubkey,
    market: &Pubkey,
    pool: &Pubkey,
    mint: &Pubkey,
    treasury: &Pubkey,
    c: &[u8; 32],
    buffer: &Pubkey,
    nullifier: [u8; 32],
) -> Instruction {
    let mut d = disc("seal_ticket").to_vec();
    d.extend_from_slice(&nullifier);
    ix(
        d,
        vec![
            AccountMeta::new(*market, false),
            AccountMeta::new(ticket_address(market, c), false),
            AccountMeta::new(escrow_address(market, c), false),
            AccountMeta::new(pot_address(market), false),
            AccountMeta::new_readonly(*buffer, false),
            AccountMeta::new_readonly(crate::v2::nullifier_address(pool, &nullifier), false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(*treasury, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(spl_token::id(), false),
        ],
    )
}

pub fn resolve_ixs(market: &Pubkey, resolver: &Pubkey, outcome: u8, sig: &[u8]) -> Vec<Instruction> {
    let mut d = disc("resolve").to_vec();
    d.push(outcome);
    d.extend_from_slice(&(sig.len() as u32).to_le_bytes());
    d.extend_from_slice(sig);
    vec![
        ComputeBudgetInstruction::set_compute_unit_limit(RESOLVE_CU),
        ix(d, vec![AccountMeta::new(*market, false), AccountMeta::new_readonly(*resolver, false)]),
    ]
}

fn preimage(name: &str, side: u8, salt: &[u8; 32], payout: &Pubkey) -> Vec<u8> {
    let mut d = disc(name).to_vec();
    d.push(side);
    d.extend_from_slice(salt);
    d.extend_from_slice(payout.as_ref());
    d
}

pub fn reveal_ix(market: &Pubkey, c: &[u8; 32], side: u8, salt: &[u8; 32], payout: &Pubkey) -> Instruction {
    ix(
        preimage("reveal", side, salt, payout),
        vec![AccountMeta::new(*market, false), AccountMeta::new(ticket_address(market, c), false)],
    )
}

pub fn claim_ix(market: &Pubkey, mint: &Pubkey, c: &[u8; 32], payout_token: &Pubkey) -> Instruction {
    ix(
        disc("claim").to_vec(),
        vec![
            AccountMeta::new(*market, false),
            AccountMeta::new(ticket_address(market, c), false),
            AccountMeta::new(pot_address(market), false),
            AccountMeta::new(*payout_token, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(spl_token::id(), false),
        ],
    )
}

pub fn sweep_ix(market: &Pubkey, mint: &Pubkey, treasury: &Pubkey) -> Instruction {
    ix(
        disc("sweep").to_vec(),
        vec![
            AccountMeta::new(*market, false),
            AccountMeta::new(pot_address(market), false),
            AccountMeta::new(*treasury, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(spl_token::id(), false),
        ],
    )
}

#[allow(clippy::too_many_arguments)]
pub fn refund_ix(market: &Pubkey, mint: &Pubkey, c: &[u8; 32], side: u8, salt: &[u8; 32], payout: &Pubkey, payout_token: &Pubkey) -> Instruction {
    ix(
        preimage("refund", side, salt, payout),
        vec![
            AccountMeta::new(*market, false),
            AccountMeta::new(ticket_address(market, c), false),
            AccountMeta::new(pot_address(market), false),
            AccountMeta::new(*payout_token, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(spl_token::id(), false),
        ],
    )
}

// ---- accounts ------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct MarketState {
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
fn le64(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

impl MarketState {
    /// Layout of `Market` in programs/vineland-market/src/state.rs (borsh, after the discriminator).
    pub fn parse(d: &[u8]) -> Option<Self> {
        if d.len() < 280 || d[..8] != account_disc("Market") {
            return None;
        }
        Some(MarketState {
            authority: pk(d, 8),
            pool: pk(d, 40),
            mint: pk(d, 72),
            treasury: pk(d, 104),
            resolver: pk(d, 136),
            market_id: le64(d, 168),
            question_hash: d[176..208].try_into().unwrap(),
            close_ts: le64(d, 208) as i64,
            resolve_deadline_ts: le64(d, 216) as i64,
            reveal_window_secs: le64(d, 224) as i64,
            ticket_amount: le64(d, 232),
            phase: d[240],
            outcome: d[241],
            sealed_count: le32(d, 242),
            winners: le32(d, 246),
            pot: le64(d, 250),
            share: le64(d, 258),
            resolved_ts: le64(d, 266) as i64,
            claimed: le32(d, 276),
        })
    }

    pub fn reveal_end_ts(&self) -> i64 {
        self.resolved_ts.saturating_add(self.reveal_window_secs)
    }
}

#[derive(Clone, Debug)]
pub struct TicketState {
    pub market: Pubkey,
    pub commitment: [u8; 32],
    pub state: u8,
    pub payout: Pubkey,
}

impl TicketState {
    pub fn parse(d: &[u8]) -> Option<Self> {
        if d.len() < 105 || d[..8] != account_disc("Ticket") {
            return None;
        }
        Some(TicketState { market: pk(d, 8), commitment: d[40..72].try_into().unwrap(), state: d[72], payout: pk(d, 73) })
    }
}

pub const TICKET_STATES: [&str; 5] = ["pending", "sealed", "revealed", "claimed", "refunded"];

// ---- what the bettor keeps -------------------------------------------------------

/// Everything that opens a ticket. Lives only on the bettor's machine.
#[derive(Clone, Serialize, Deserialize)]
pub struct TicketSecret {
    pub market: String,
    pub commitment: String,
    pub side: u8,
    #[serde(with = "hex::serde")]
    pub salt: [u8; 32],
    pub payout: String,
    /// The fresh payout wallet's keypair file (it receives the winnings).
    pub payout_keypair: String,
    pub claim_sig: Option<String>,
}

// ---- the app's view (plan Task 7, `status --json`) -----------------------------

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MyTicket {
    pub commitment: String,
    pub side: String,
    pub state: String,
    pub payout: String,
    pub claim_sig: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Status {
    pub market: String,
    pub question: String,
    pub phase: String,
    pub close_ts: i64,
    pub resolve_deadline_ts: i64,
    pub reveal_end_ts: Option<i64>,
    pub ticket_amount: u64,
    pub pot: u64,
    pub sealed_count: u32,
    pub outcome: Option<String>,
    pub resolve_sig: Option<String>,
    pub winners: u32,
    pub share: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub my_tickets: Option<Vec<MyTicket>>,
}

pub fn side_name(side: u8) -> &'static str {
    if side == 1 {
        "yes"
    } else {
        "no"
    }
}

/// The app's view of a market at `now`. `my_tickets` is `None` in public mode.
pub fn status(
    market: &Pubkey,
    m: &MarketState,
    question: &str,
    resolve_sig: Option<String>,
    now: i64,
    my_tickets: Option<Vec<MyTicket>>,
) -> Status {
    let phase = match m.phase {
        0 if now >= m.close_ts => "closed",
        0 => "open",
        1 => "resolved",
        _ => "swept",
    };
    let resolved = m.phase != 0;
    Status {
        market: market.to_string(),
        question: question.to_string(),
        phase: phase.to_string(),
        close_ts: m.close_ts,
        resolve_deadline_ts: m.resolve_deadline_ts,
        reveal_end_ts: resolved.then(|| m.reveal_end_ts()),
        ticket_amount: m.ticket_amount,
        pot: m.pot,
        sealed_count: m.sealed_count,
        outcome: resolved.then(|| side_name(m.outcome).to_string()),
        resolve_sig,
        winners: m.winners,
        share: m.share,
        my_tickets,
    }
}
