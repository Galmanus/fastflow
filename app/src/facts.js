// Measured on devnet in the committee-free run (docs/DEVNET_RUN_COMMITTEE_FREE.md, spec
// "Constraints"). These drive estimates only; live counts always come from the node.
export const NOTE_UNITS = 1_000_000; // one Vineland note
export const FEE_BPS = 197; // privacy layer fee, so 980300 reaches the pot per note
export const VERIFY_TX_PER_TICKET = 213; // transactions in one verified withdrawal
export const VERIFY_SECS_PER_TICKET = 618; // seconds that run took on devnet
