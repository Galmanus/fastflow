use anchor_lang::prelude::*;

/// Declaration order is the ABI: Anchor numbers these from 6000 and the tests
/// and clients pin the numbers. Append only.
#[error_code]
pub enum MarketError {
    #[msg("the market is closed to new tickets")]
    AfterClose,
    #[msg("the market has not closed yet")]
    BeforeClose,
    #[msg("the market is already resolved")]
    AlreadyResolved,
    #[msg("the market is not resolved")]
    NotResolved,
    #[msg("the resolution is not signed by the market's FN-DSA-512 resolver key")]
    BadSignature,
    #[msg("the resolver key is not locked")]
    KeyNotLocked,
    #[msg("the resolver key is locked")]
    KeyLocked,
    #[msg("this is not the market's resolver key")]
    WrongResolver,
    #[msg("the proof buffer is not a finalized, recipient-bound crowd verification by the riverrun verifier")]
    ProofNotVerified,
    #[msg("the verified proof is bound to another escrow or nullifier")]
    ProofMismatch,
    #[msg("the Vineland pool has no spent-nullifier record for this payment")]
    NoNullifierRecord,
    #[msg("the escrow holds less than one ticket")]
    Underfunded,
    #[msg("the ticket is not pending")]
    TicketNotPending,
    #[msg("the ticket is not sealed")]
    TicketNotSealed,
    #[msg("the preimage does not open this ticket")]
    CommitmentMismatch,
    #[msg("this ticket is on the losing side")]
    LosingSide,
    #[msg("the reveal window is still open")]
    RevealWindowOpen,
    #[msg("the reveal window is closed")]
    RevealWindowClosed,
    #[msg("the ticket is not revealed")]
    NotRevealed,
    #[msg("the destination is not a token account of the market's mint")]
    WrongPayoutAccount,
    #[msg("the resolve deadline has not passed")]
    DeadlineNotPassed,
    #[msg("the outcome must be 0 (NO) or 1 (YES)")]
    BadOutcome,
    #[msg("bad market configuration: close in the future, resolve deadline after close, reveal window above zero")]
    BadConfig,
    #[msg("the resolve deadline has passed: the market is void and tickets refund")]
    PastDeadline,
    #[msg("revealed winners have not all been paid; claims are permissionless, pay them first")]
    UnclaimedWinners,
    #[msg("the bettor key is not an FN-DSA-512 key whose sha256 is the given key hash")]
    BadBettorKey,
    #[msg("the funding account is not a token account of the market's mint")]
    WrongFundingAccount,
}
