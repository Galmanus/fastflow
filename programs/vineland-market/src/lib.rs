//! Vineland sealed forecast market.
//!
//! Nobody, the operator included, can see who bet or which side until the
//! market resolves. Amounts are public. A bet is a Vineland withdrawal whose
//! proof-bound recipient is this market's escrow for the ticket commitment
//! `C = sha256("vsm-ticket-v2" ‖ market ‖ side ‖ salt ‖ sha256(bettor vk))`; the
//! ticket only seals after the market checks the verifier's buffer and the
//! pool's spent-nullifier record.
//!
//! Post-quantum end to end: the outcome is signed with the resolver's FN-DSA-512
//! (Falcon) key, and a ticket's money only moves on a Falcon signature by the
//! bettor's own key over `sha256("vsm-payout-v2" ‖ market ‖ C ‖ destination)`.
//! Winners reveal (side, salt, key hash) and claim to any destination they sign;
//! losers never reveal.

use anchor_lang::prelude::*;
use anchor_spl::token::{self, CloseAccount, Mint, Token, TokenAccount, TransferChecked};
use fn_dsa_vrfy::{VerifyingKey, VerifyingKey512, DOMAIN_NONE, HASH_ID_RAW};

pub mod error;
pub mod state;

use error::MarketError;
use state::*;

// v2. v1 (6kwvkZuQFu1sfurAxku5xQhXPitm65PYKe3ZoTF54YGD, ed25519 payout keys)
// stays deployed untouched so its markets keep settling.
declare_id!("BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N");

/// The Vineland pool program (unchanged, devnet).
pub const POOL_ID: Pubkey = pubkey!("3W1FD5Q1ELFzVAoJUasSj3aZGmgs4zrRdgfZZV1K5VXi");

// Vineland `Pool` account layout (programs/vineland-pool/src/lib.rs:429).
const POOL_MINT: usize = 8 + 32;
const POOL_NOTE: usize = 8 + 32 * 3;
const POOL_FEE_BPS: usize = POOL_NOTE + 8;
/// The market's fee, in basis points of the pot. Winners split the rest; the fee
/// stays in the pot and reaches the treasury on sweep, with the rounding dust.
pub const MARKET_FEE_BPS: u64 = 200;

/// The riverrun M31 verifier program (unchanged, devnet).
pub const VERIFIER_ID: Pubkey = pubkey!("8vPHUTH27WXYNvNoaBTJGWWceNSVrNXHZSTYkaywkcYo");

// Verifier buffer layout, the same constants the pool reads
// (programs/vineland-pool/src/lib.rs:78-91, riverrun-m31-verifier staged.rs at ce5e8c7).
const B_FINALIZED: usize = 40;
const B_NULLIFIER: usize = 73;
const B_RECIPIENT: usize = 153;
const B_VERSION: usize = 185;
const B_KIND: usize = 186;
const B_PROOFS: usize = 2432;
const FINAL_SETTLEABLE: u8 = 1;
const KIND_CROWD_BOUND: u8 = 0x83;

pub const TICKET_DOMAIN: &[u8] = b"vsm-ticket-v2";
pub const PAYOUT_DOMAIN: &[u8] = b"vsm-payout-v2";
pub const RESOLVE_DOMAIN: &[u8] = b"vsm-resolve-v1";
pub const OUTCOME_NO: u8 = 0;
pub const OUTCOME_YES: u8 = 1;

#[program]
pub mod vineland_market {
    use super::*;

    pub fn create_market(
        ctx: Context<CreateMarket>,
        market_id: u64,
        question_hash: [u8; 32],
        close_ts: i64,
        resolve_deadline_ts: i64,
        reveal_window_secs: i64,
    ) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        require!(
            close_ts > now && resolve_deadline_ts > close_ts && reveal_window_secs > 0,
            MarketError::BadConfig
        );
        let (mint, ticket_amount) = read_pool(&ctx.accounts.pool)?;
        require_keys_eq!(mint, ctx.accounts.mint.key(), MarketError::BadConfig);

        let m = &mut ctx.accounts.market;
        m.authority = ctx.accounts.authority.key();
        m.pool = ctx.accounts.pool.key();
        m.mint = mint;
        m.treasury = ctx.accounts.treasury.key();
        m.resolver = ctx.accounts.resolver.key();
        m.market_id = market_id;
        m.question_hash = question_hash;
        m.close_ts = close_ts;
        m.resolve_deadline_ts = resolve_deadline_ts;
        m.reveal_window_secs = reveal_window_secs;
        m.ticket_amount = ticket_amount;
        m.phase = PHASE_OPEN;
        m.bump = ctx.bumps.market;
        m.pot_bump = ctx.bumps.pot;
        Ok(())
    }

    /// Anyone (the relayer) opens the escrow a Vineland withdrawal will be bound to.
    pub fn open_ticket(ctx: Context<OpenTicket>, commitment: [u8; 32]) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase == PHASE_OPEN && now < m.close_ts, MarketError::AfterClose);
        let t = &mut ctx.accounts.ticket;
        t.market = m.key();
        t.commitment = commitment;
        t.state = TICKET_PENDING;
        t.key_hash = [0u8; 32];
        t.bump = ctx.bumps.ticket;
        t.escrow_bump = ctx.bumps.escrow;
        Ok(())
    }

    /// Moves a Vineland withdrawal into the pot. The money must have come
    /// through Vineland: the verifier's finalized buffer is bound to this
    /// escrow and to `nullifier`, and the pool has recorded that nullifier as
    /// spent (it only does so in a withdraw or exit that consumed a note).
    /// Tokens sent to the escrow any other way can never seal a ticket.
    pub fn seal_ticket(ctx: Context<SealTicket>, nullifier: [u8; 32]) -> Result<()> {
        require!(ctx.accounts.market.phase == PHASE_OPEN, MarketError::AlreadyResolved);
        require!(ctx.accounts.ticket.state == TICKET_PENDING, MarketError::TicketNotPending);
        {
            let buf = ctx.accounts.proof.try_borrow_data()?;
            require!(
                buf.len() >= B_PROOFS
                    && buf[B_VERSION] == 1
                    && buf[B_FINALIZED] == FINAL_SETTLEABLE
                    && buf[B_KIND] == KIND_CROWD_BOUND,
                MarketError::ProofNotVerified
            );
            require!(buf[B_RECIPIENT..B_RECIPIENT + 32] == ctx.accounts.escrow.key().to_bytes(), MarketError::ProofMismatch);
            require!(buf[B_NULLIFIER..B_NULLIFIER + 32] == nullifier, MarketError::ProofMismatch);
        }
        {
            let record = &ctx.accounts.nullifier_record;
            let (expected, _) =
                Pubkey::find_program_address(&[b"nullifier", ctx.accounts.market.pool.as_ref(), &nullifier], &POOL_ID);
            let disc = solana_sha256_hasher::hash(b"account:NullifierRecord");
            let d = record.try_borrow_data()?;
            require!(
                record.key() == expected && *record.owner == POOL_ID && d.len() >= 9 && d[..8] == disc.to_bytes()[..8],
                MarketError::NoNullifierRecord
            );
        }

        let amount = ctx.accounts.market.ticket_amount;
        let held = ctx.accounts.escrow.amount;
        require!(held >= amount, MarketError::Underfunded);

        let m = &ctx.accounts.market;
        let id = m.market_id.to_le_bytes();
        let seeds: &[&[u8]] = &[b"market", m.authority.as_ref(), &id, &[m.bump]];
        let a = &ctx.accounts;
        move_tokens(&a.token_program, &a.escrow, &a.mint, &a.pot.to_account_info(), &a.market, seeds, amount)?;
        if held > amount {
            move_tokens(&a.token_program, &a.escrow, &a.mint, &a.treasury.to_account_info(), &a.market, seeds, held - amount)?;
        }
        token::close_account(CpiContext::new_with_signer(
            a.token_program.key(),
            CloseAccount {
                account: a.escrow.to_account_info(),
                destination: a.payer.to_account_info(),
                authority: a.market.to_account_info(),
            },
            &[seeds],
        ))?;

        let m = &mut ctx.accounts.market;
        m.pot = m.pot.checked_add(amount).ok_or(MarketError::BadConfig)?;
        m.sealed_count = m.sealed_count.checked_add(1).ok_or(MarketError::BadConfig)?;
        ctx.accounts.ticket.state = TICKET_SEALED;
        Ok(())
    }

    /// The fast path: a sealed bet in one transaction. The ticket carries only
    /// the commitment, so the side stays hidden until a winner reveals it, and
    /// its money only moves on the bettor's FN-DSA-512 signature (claim,
    /// refund). Unlike `open_ticket` + `seal_ticket`, the funding wallet is
    /// visible: bettors who also want that hidden go through Vineland.
    pub fn bet_direct(ctx: Context<BetDirect>, commitment: [u8; 32]) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase == PHASE_OPEN && now < m.close_ts, MarketError::AfterClose);
        let amount = m.ticket_amount;
        let a = &ctx.accounts;
        token::transfer_checked(
            CpiContext::new(
                a.token_program.key(),
                TransferChecked {
                    from: a.funding.to_account_info(),
                    mint: a.mint.to_account_info(),
                    to: a.pot.to_account_info(),
                    authority: a.funder.to_account_info(),
                },
            ),
            amount,
            a.mint.decimals,
        )?;
        let key = ctx.accounts.market.key();
        let t = &mut ctx.accounts.ticket;
        t.market = key;
        t.commitment = commitment;
        t.state = TICKET_SEALED;
        t.key_hash = [0u8; 32];
        t.bump = ctx.bumps.ticket;
        t.escrow_bump = 0;
        let m = &mut ctx.accounts.market;
        m.pot = m.pot.checked_add(amount).ok_or(MarketError::BadConfig)?;
        m.sealed_count = m.sealed_count.checked_add(1).ok_or(MarketError::BadConfig)?;
        Ok(())
    }

    /// A winner opens its ticket. Anyone may submit it: the key hash is inside
    /// the commitment, and only that key can sign the claim, so a copied reveal
    /// gains the copier nothing.
    pub fn reveal(ctx: Context<Reveal>, side: u8, salt: [u8; 32], key_hash: [u8; 32]) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase != PHASE_OPEN, MarketError::NotResolved);
        require!(now < reveal_end(m), MarketError::RevealWindowClosed);
        let t = &ctx.accounts.ticket;
        require!(t.state == TICKET_SEALED, MarketError::TicketNotSealed);
        require!(commitment_of(&m.key(), side, &salt, &key_hash) == t.commitment, MarketError::CommitmentMismatch);
        require!(side == m.outcome, MarketError::LosingSide);

        let t = &mut ctx.accounts.ticket;
        t.state = TICKET_REVEALED;
        t.key_hash = key_hash;
        let m = &mut ctx.accounts.market;
        m.winners = m.winners.checked_add(1).ok_or(MarketError::BadConfig)?;
        Ok(())
    }

    /// After the reveal window, pays one revealed winner its share, to the
    /// destination its Falcon key signed. The share is fixed on the first claim,
    /// so earlier claims never shrink later ones.
    pub fn claim(ctx: Context<Claim>, sig: Vec<u8>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase == PHASE_RESOLVED, MarketError::NotResolved);
        require!(now >= reveal_end(m), MarketError::RevealWindowOpen);
        require!(ctx.accounts.ticket.state == TICKET_REVEALED, MarketError::NotRevealed);
        let a = &ctx.accounts;
        verify_payout(&a.bettor_key, &m.key(), &a.ticket.commitment, &a.destination.key(), &sig)?;

        let share = if m.share == 0 {
            let net = (m.pot as u128 * (10_000 - MARKET_FEE_BPS) as u128 / 10_000) as u64;
            net / m.winners as u64
        } else {
            m.share
        };
        let id = m.market_id.to_le_bytes();
        let seeds: &[&[u8]] = &[b"market", m.authority.as_ref(), &id, &[m.bump]];
        move_tokens(&a.token_program, &a.pot, &a.mint, &a.destination.to_account_info(), &a.market, seeds, share)?;

        ctx.accounts.ticket.state = TICKET_CLAIMED;
        let m = &mut ctx.accounts.market;
        m.share = share;
        m.claimed = m.claimed.checked_add(1).ok_or(MarketError::BadConfig)?;
        Ok(())
    }

    /// After the reveal window, once every revealed winner is paid: whatever is
    /// left (the market fee and rounding dust, or the whole pot when nobody won)
    /// goes to the treasury.
    pub fn sweep(ctx: Context<Sweep>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase == PHASE_RESOLVED, MarketError::NotResolved);
        require!(now >= reveal_end(m), MarketError::RevealWindowOpen);
        require!(m.claimed == m.winners, MarketError::UnclaimedWinners);

        let rest = ctx.accounts.pot.amount;
        if rest > 0 {
            let id = m.market_id.to_le_bytes();
            let seeds: &[&[u8]] = &[b"market", m.authority.as_ref(), &id, &[m.bump]];
            let a = &ctx.accounts;
            move_tokens(&a.token_program, &a.pot, &a.mint, &a.treasury.to_account_info(), &a.market, seeds, rest)?;
        }
        ctx.accounts.market.phase = PHASE_SWEPT;
        Ok(())
    }

    /// The resolver stayed silent past its deadline: the market is void and each
    /// sealed ticket gets its ticket amount back, to the destination its key signs.
    pub fn refund(ctx: Context<Refund>, side: u8, salt: [u8; 32], key_hash: [u8; 32], sig: Vec<u8>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase == PHASE_OPEN, MarketError::AlreadyResolved);
        require!(now > m.resolve_deadline_ts, MarketError::DeadlineNotPassed);
        require!(ctx.accounts.ticket.state == TICKET_SEALED, MarketError::TicketNotSealed);
        let a = &ctx.accounts;
        require!(commitment_of(&m.key(), side, &salt, &key_hash) == a.ticket.commitment, MarketError::CommitmentMismatch);
        verify_payout(&a.bettor_key, &m.key(), &a.ticket.commitment, &a.destination.key(), &sig)?;

        let amount = m.ticket_amount;
        let id = m.market_id.to_le_bytes();
        let seeds: &[&[u8]] = &[b"market", m.authority.as_ref(), &id, &[m.bump]];
        move_tokens(&a.token_program, &a.pot, &a.mint, &a.destination.to_account_info(), &a.market, seeds, amount)?;

        let t = &mut ctx.accounts.ticket;
        t.state = TICKET_REFUNDED;
        t.key_hash = key_hash;
        let m = &mut ctx.accounts.market;
        m.pot = m.pot.checked_sub(amount).ok_or(MarketError::BadConfig)?;
        Ok(())
    }

    /// A ticket whose payment landed but never sealed (it arrived after the
    /// resolution, or the market went void): the escrow goes to the destination
    /// the bettor's key signs.
    pub fn refund_unsealed(ctx: Context<RefundUnsealed>, side: u8, salt: [u8; 32], key_hash: [u8; 32], sig: Vec<u8>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase != PHASE_OPEN || now > m.resolve_deadline_ts, MarketError::DeadlineNotPassed);
        require!(ctx.accounts.ticket.state == TICKET_PENDING, MarketError::TicketNotPending);
        let a = &ctx.accounts;
        require!(commitment_of(&m.key(), side, &salt, &key_hash) == a.ticket.commitment, MarketError::CommitmentMismatch);
        verify_payout(&a.bettor_key, &m.key(), &a.ticket.commitment, &a.destination.key(), &sig)?;

        let id = m.market_id.to_le_bytes();
        let seeds: &[&[u8]] = &[b"market", m.authority.as_ref(), &id, &[m.bump]];
        let held = a.escrow.amount;
        if held > 0 {
            move_tokens(&a.token_program, &a.escrow, &a.mint, &a.destination.to_account_info(), &a.market, seeds, held)?;
        }
        token::close_account(CpiContext::new_with_signer(
            a.token_program.key(),
            CloseAccount {
                account: a.escrow.to_account_info(),
                destination: a.payer.to_account_info(),
                authority: a.market.to_account_info(),
            },
            &[seeds],
        ))?;
        let t = &mut ctx.accounts.ticket;
        t.state = TICKET_REFUNDED;
        t.key_hash = key_hash;
        Ok(())
    }

    /// The oracle creates its key account; the key is written next, then locked.
    pub fn init_resolver_key(ctx: Context<InitResolverKey>) -> Result<()> {
        let r = &mut ctx.accounts.resolver;
        r.authority = ctx.accounts.authority.key();
        r.len = 0;
        r.locked = false;
        r.vk = [0u8; VK_LEN];
        r.bump = ctx.bumps.resolver;
        Ok(())
    }

    /// The 897-byte key does not fit in one transaction with anything else.
    pub fn write_resolver_key(ctx: Context<EditResolverKey>, offset: u16, chunk: Vec<u8>) -> Result<()> {
        let r = &mut ctx.accounts.resolver;
        require!(!r.locked, MarketError::KeyLocked);
        let start = offset as usize;
        let end = start.checked_add(chunk.len()).ok_or(MarketError::BadConfig)?;
        require!(end <= VK_LEN, MarketError::BadConfig);
        r.vk[start..end].copy_from_slice(&chunk);
        r.len = r.len.max(end as u16);
        Ok(())
    }

    /// Freezes the key. Refuses a key that does not decode as FN-DSA-512, so a
    /// market can never be bound to a resolver that could not sign.
    pub fn lock_resolver_key(ctx: Context<EditResolverKey>) -> Result<()> {
        let r = &mut ctx.accounts.resolver;
        require!(!r.locked, MarketError::KeyLocked);
        require!(
            r.len as usize == VK_LEN && VerifyingKey512::decode(&r.vk).is_some(),
            MarketError::BadSignature
        );
        r.locked = true;
        Ok(())
    }

    /// Anyone submits; the FN-DSA-512 signature over
    /// sha256("vsm-resolve-v1" ‖ market ‖ outcome) is the authorization.
    pub fn resolve(ctx: Context<Resolve>, outcome: u8, sig: Vec<u8>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let m = &ctx.accounts.market;
        require!(m.phase == PHASE_OPEN, MarketError::AlreadyResolved);
        require!(now >= m.close_ts, MarketError::BeforeClose);
        require!(now <= m.resolve_deadline_ts, MarketError::PastDeadline);
        require!(outcome == OUTCOME_NO || outcome == OUTCOME_YES, MarketError::BadOutcome);

        let digest = solana_sha256_hasher::hashv(&[RESOLVE_DOMAIN, m.key().as_ref(), &[outcome]]).to_bytes();
        let vk = VerifyingKey512::decode(&ctx.accounts.resolver.vk).ok_or(MarketError::BadSignature)?;
        require!(vk.verify(&sig, &DOMAIN_NONE, &HASH_ID_RAW, &digest), MarketError::BadSignature);

        let m = &mut ctx.accounts.market;
        m.phase = PHASE_RESOLVED;
        m.outcome = outcome;
        m.resolved_ts = now;
        Ok(())
    }

    /// Puts a bettor's FN-DSA-512 key on chain at `[b"bettor", sha256(vk)]`, in
    /// one transaction. Anyone may pay for it: the address is the key's hash, so
    /// the content cannot be swapped, and a key that does not decode is refused.
    pub fn register_bettor_key(ctx: Context<RegisterBettorKey>, key_hash: [u8; 32], vk: Vec<u8>) -> Result<()> {
        require!(vk.len() == VK_LEN, MarketError::BadBettorKey);
        require!(solana_sha256_hasher::hash(&vk).to_bytes() == key_hash, MarketError::BadBettorKey);
        require!(VerifyingKey512::decode(&vk).is_some(), MarketError::BadBettorKey);
        let k = &mut ctx.accounts.bettor_key;
        k.key_hash = key_hash;
        k.vk.copy_from_slice(&vk);
        k.bump = ctx.bumps.bettor_key;
        Ok(())
    }
}

/// C = sha256("vsm-ticket-v2" ‖ market ‖ side ‖ salt ‖ key_hash)
pub fn commitment_of(market: &Pubkey, side: u8, salt: &[u8; 32], key_hash: &[u8; 32]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[TICKET_DOMAIN, market.as_ref(), &[side], salt, key_hash]).to_bytes()
}

/// sha256("vsm-payout-v2" ‖ market ‖ C ‖ destination)
pub fn payout_digest(market: &Pubkey, commitment: &[u8; 32], destination: &Pubkey) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[PAYOUT_DOMAIN, market.as_ref(), commitment, destination.as_ref()]).to_bytes()
}

/// The ticket's money moves only to a destination its bettor's Falcon key signed.
/// The key account's address is derived from the ticket's key hash (account
/// constraint), so a signature by any other key fails here.
fn verify_payout(key: &BettorKey, market: &Pubkey, commitment: &[u8; 32], destination: &Pubkey, sig: &[u8]) -> Result<()> {
    let vk = VerifyingKey512::decode(&key.vk).ok_or(MarketError::BadBettorKey)?;
    let digest = payout_digest(market, commitment, destination);
    require!(vk.verify(sig, &DOMAIN_NONE, &HASH_ID_RAW, &digest), MarketError::BadSignature);
    Ok(())
}

fn reveal_end(m: &Market) -> i64 {
    m.resolved_ts.saturating_add(m.reveal_window_secs)
}

/// Transfers `amount` out of a token account whose authority is the market PDA.
fn move_tokens<'info>(
    token_program: &Program<'info, Token>,
    from: &Account<'info, TokenAccount>,
    mint: &Account<'info, Mint>,
    to: &AccountInfo<'info>,
    market: &Account<'info, Market>,
    seeds: &[&[u8]],
    amount: u64,
) -> Result<()> {
    token::transfer_checked(
        CpiContext::new_with_signer(
            token_program.key(),
            TransferChecked {
                from: from.to_account_info(),
                mint: mint.to_account_info(),
                to: to.clone(),
                authority: market.to_account_info(),
            },
            &[seeds],
        ),
        amount,
        mint.decimals,
    )
}

/// Reads (mint, note net of fee) from a Vineland pool account, after checking
/// it is one: owned by the pool program, with the `Pool` discriminator.
fn read_pool(pool: &UncheckedAccount) -> Result<(Pubkey, u64)> {
    let d = pool.try_borrow_data()?;
    let disc = solana_sha256_hasher::hash(b"account:Pool");
    require!(d.len() >= POOL_FEE_BPS + 2 && d[..8] == disc.to_bytes()[..8], MarketError::BadConfig);
    let mint = Pubkey::new_from_array(d[POOL_MINT..POOL_MINT + 32].try_into().unwrap());
    let note = u64::from_le_bytes(d[POOL_NOTE..POOL_NOTE + 8].try_into().unwrap());
    let fee_bps = u16::from_le_bytes(d[POOL_FEE_BPS..POOL_FEE_BPS + 2].try_into().unwrap());
    // the pool's own fee_of (lib.rs:345)
    let fee = ((note as u128 * fee_bps as u128) / 10_000) as u64;
    Ok((mint, note - fee))
}

#[derive(Accounts)]
#[instruction(market_id: u64)]
pub struct CreateMarket<'info> {
    #[account(
        init,
        payer = authority,
        space = 8 + Market::INIT_SPACE,
        seeds = [b"market", authority.key().as_ref(), &market_id.to_le_bytes()],
        bump
    )]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = authority,
        seeds = [b"pot", market.key().as_ref()],
        bump,
        token::mint = mint,
        token::authority = market,
    )]
    pub pot: Account<'info, TokenAccount>,
    /// CHECK: a Vineland pool account; owner pinned here, layout checked in `read_pool`.
    #[account(owner = POOL_ID @ MarketError::BadConfig)]
    pub pool: UncheckedAccount<'info>,
    pub mint: Account<'info, Mint>,
    #[account(token::mint = mint)]
    pub treasury: Account<'info, TokenAccount>,
    #[account(constraint = resolver.locked @ MarketError::KeyNotLocked)]
    pub resolver: Box<Account<'info, ResolverKey>>,
    #[account(mut)]
    pub authority: Signer<'info>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(commitment: [u8; 32])]
pub struct BetDirect<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = payer,
        space = 8 + Ticket::INIT_SPACE,
        seeds = [b"ticket", market.key().as_ref(), commitment.as_ref()],
        bump
    )]
    pub ticket: Account<'info, Ticket>,
    #[account(mut, seeds = [b"pot", market.key().as_ref()], bump = market.pot_bump)]
    pub pot: Account<'info, TokenAccount>,
    #[account(mut, constraint = funding.mint == market.mint @ MarketError::WrongFundingAccount)]
    pub funding: Account<'info, TokenAccount>,
    #[account(address = market.mint)]
    pub mint: Account<'info, Mint>,
    /// Owner (or delegate) of `funding`; the token program checks it.
    pub funder: Signer<'info>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(commitment: [u8; 32])]
pub struct OpenTicket<'info> {
    pub market: Account<'info, Market>,
    #[account(
        init,
        payer = payer,
        space = 8 + Ticket::INIT_SPACE,
        seeds = [b"ticket", market.key().as_ref(), commitment.as_ref()],
        bump
    )]
    pub ticket: Account<'info, Ticket>,
    #[account(
        init,
        payer = payer,
        seeds = [b"escrow", market.key().as_ref(), commitment.as_ref()],
        bump,
        token::mint = mint,
        token::authority = market,
    )]
    pub escrow: Account<'info, TokenAccount>,
    #[account(address = market.mint)]
    pub mint: Account<'info, Mint>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct InitResolverKey<'info> {
    #[account(
        init,
        payer = authority,
        space = 8 + ResolverKey::INIT_SPACE,
        seeds = [b"resolver", authority.key().as_ref()],
        bump
    )]
    pub resolver: Box<Account<'info, ResolverKey>>,
    #[account(mut)]
    pub authority: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct EditResolverKey<'info> {
    #[account(mut, seeds = [b"resolver", authority.key().as_ref()], bump = resolver.bump, has_one = authority)]
    pub resolver: Box<Account<'info, ResolverKey>>,
    #[account(mut)]
    pub authority: Signer<'info>,
}

#[derive(Accounts)]
pub struct Resolve<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(address = market.resolver @ MarketError::WrongResolver)]
    pub resolver: Box<Account<'info, ResolverKey>>,
}

#[derive(Accounts)]
pub struct SealTicket<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(mut, seeds = [b"ticket", market.key().as_ref(), ticket.commitment.as_ref()], bump = ticket.bump)]
    pub ticket: Account<'info, Ticket>,
    #[account(mut, seeds = [b"escrow", market.key().as_ref(), ticket.commitment.as_ref()], bump = ticket.escrow_bump)]
    pub escrow: Account<'info, TokenAccount>,
    #[account(mut, seeds = [b"pot", market.key().as_ref()], bump = market.pot_bump)]
    pub pot: Account<'info, TokenAccount>,
    /// CHECK: a riverrun verifier buffer; only that program writes it, every field read is checked in `seal_ticket`.
    #[account(owner = VERIFIER_ID @ MarketError::ProofNotVerified)]
    pub proof: UncheckedAccount<'info>,
    /// CHECK: the pool's spent-nullifier record; address, owner and discriminator checked in `seal_ticket`.
    pub nullifier_record: UncheckedAccount<'info>,
    #[account(address = market.mint)]
    pub mint: Account<'info, Mint>,
    #[account(mut, address = market.treasury)]
    pub treasury: Account<'info, TokenAccount>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct Reveal<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(mut, seeds = [b"ticket", market.key().as_ref(), ticket.commitment.as_ref()], bump = ticket.bump)]
    pub ticket: Account<'info, Ticket>,
}

#[derive(Accounts)]
pub struct Claim<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(mut, seeds = [b"ticket", market.key().as_ref(), ticket.commitment.as_ref()], bump = ticket.bump)]
    pub ticket: Account<'info, Ticket>,
    #[account(mut, seeds = [b"pot", market.key().as_ref()], bump = market.pot_bump)]
    pub pot: Account<'info, TokenAccount>,
    /// Any token account of the market's mint: the bettor's signature names it.
    #[account(mut, constraint = destination.mint == market.mint @ MarketError::WrongPayoutAccount)]
    pub destination: Account<'info, TokenAccount>,
    #[account(address = market.mint)]
    pub mint: Account<'info, Mint>,
    #[account(seeds = [b"bettor", ticket.key_hash.as_ref()], bump = bettor_key.bump)]
    pub bettor_key: Box<Account<'info, BettorKey>>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct Sweep<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(mut, seeds = [b"pot", market.key().as_ref()], bump = market.pot_bump)]
    pub pot: Account<'info, TokenAccount>,
    #[account(mut, address = market.treasury)]
    pub treasury: Account<'info, TokenAccount>,
    #[account(address = market.mint)]
    pub mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
#[instruction(side: u8, salt: [u8; 32], key_hash: [u8; 32])]
pub struct Refund<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
    #[account(mut, seeds = [b"ticket", market.key().as_ref(), ticket.commitment.as_ref()], bump = ticket.bump)]
    pub ticket: Account<'info, Ticket>,
    #[account(mut, seeds = [b"pot", market.key().as_ref()], bump = market.pot_bump)]
    pub pot: Account<'info, TokenAccount>,
    #[account(mut, constraint = destination.mint == market.mint @ MarketError::WrongPayoutAccount)]
    pub destination: Account<'info, TokenAccount>,
    #[account(address = market.mint)]
    pub mint: Account<'info, Mint>,
    /// `key_hash` is checked against the commitment in the instruction.
    #[account(seeds = [b"bettor", key_hash.as_ref()], bump = bettor_key.bump)]
    pub bettor_key: Box<Account<'info, BettorKey>>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
#[instruction(side: u8, salt: [u8; 32], key_hash: [u8; 32])]
pub struct RefundUnsealed<'info> {
    pub market: Account<'info, Market>,
    #[account(mut, seeds = [b"ticket", market.key().as_ref(), ticket.commitment.as_ref()], bump = ticket.bump)]
    pub ticket: Account<'info, Ticket>,
    #[account(mut, seeds = [b"escrow", market.key().as_ref(), ticket.commitment.as_ref()], bump = ticket.escrow_bump)]
    pub escrow: Account<'info, TokenAccount>,
    #[account(mut, constraint = destination.mint == market.mint @ MarketError::WrongPayoutAccount)]
    pub destination: Account<'info, TokenAccount>,
    #[account(address = market.mint)]
    pub mint: Account<'info, Mint>,
    /// `key_hash` is checked against the commitment in the instruction.
    #[account(seeds = [b"bettor", key_hash.as_ref()], bump = bettor_key.bump)]
    pub bettor_key: Box<Account<'info, BettorKey>>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
#[instruction(key_hash: [u8; 32])]
pub struct RegisterBettorKey<'info> {
    #[account(
        init,
        payer = payer,
        space = 8 + BettorKey::INIT_SPACE,
        seeds = [b"bettor", key_hash.as_ref()],
        bump
    )]
    pub bettor_key: Box<Account<'info, BettorKey>>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub system_program: Program<'info, System>,
}
