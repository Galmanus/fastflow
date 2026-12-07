use anchor_lang::prelude::*;

/// FN-DSA-512 verifying key length (fn-dsa 0.4.0, measured in the spike).
pub const VK_LEN: usize = 897;

pub const PHASE_OPEN: u8 = 0;
pub const PHASE_RESOLVED: u8 = 1;
pub const PHASE_SWEPT: u8 = 2;

pub const TICKET_PENDING: u8 = 0;
pub const TICKET_SEALED: u8 = 1;
pub const TICKET_REVEALED: u8 = 2;
pub const TICKET_CLAIMED: u8 = 3;
pub const TICKET_REFUNDED: u8 = 4;

/// One market. "Closed" is not stored: it is `phase == PHASE_OPEN && now >= close_ts`.
#[account]
#[derive(InitSpace)]
pub struct Market {
    pub authority: Pubkey,
    /// The Vineland pool whose withdrawals fund tickets.
    pub pool: Pubkey,
    pub mint: Pubkey,
    /// Token account (of `mint`) that receives dust and unclaimed pots.
    pub treasury: Pubkey,
    /// The `ResolverKey` account whose FN-DSA-512 key signs the outcome.
    pub resolver: Pubkey,
    pub market_id: u64,
    /// sha256 of the question text; the text itself lives off chain.
    pub question_hash: [u8; 32],
    pub close_ts: i64,
    pub resolve_deadline_ts: i64,
    pub reveal_window_secs: i64,
    /// One pool note net of the pool fee: what a Vineland withdrawal pays out.
    pub ticket_amount: u64,
    pub phase: u8,
    pub outcome: u8,
    pub sealed_count: u32,
    pub winners: u32,
    /// Tokens in the pot account that belong to sealed tickets.
    pub pot: u64,
    /// Per-winner payout, fixed on the first claim.
    pub share: u64,
    pub resolved_ts: i64,
    pub bump: u8,
    pub pot_bump: u8,
    /// Revealed winners already paid; `sweep` waits until it equals `winners`.
    pub claimed: u32,
}

#[account]
#[derive(InitSpace)]
pub struct Ticket {
    pub market: Pubkey,
    /// sha256("vsm-ticket-v1" ‖ market ‖ side ‖ salt ‖ payout)
    pub commitment: [u8; 32],
    pub state: u8,
    /// Zero until a reveal or refund opens the commitment.
    pub payout: Pubkey,
    pub bump: u8,
    pub escrow_bump: u8,
}

/// An FN-DSA-512 verifying key, written in chunks (it does not fit in one
/// transaction next to anything else) and locked before any market uses it.
#[account]
#[derive(InitSpace)]
pub struct ResolverKey {
    pub authority: Pubkey,
    pub len: u16,
    pub locked: bool,
    pub vk: [u8; VK_LEN],
    pub bump: u8,
}
