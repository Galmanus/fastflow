//! Pins the byte formats the market program and the client must agree on.
//! The same vectors are asserted against the program's test helpers
//! (programs/vineland-market/tests/market.rs, `vectors_match_client`).

use solana_sdk::pubkey::Pubkey;
use vineland_client::market::{commitment, resolve_digest};

const M: [u8; 32] = [1; 32];
const SALT: [u8; 32] = [2; 32];
const PAYOUT: [u8; 32] = [3; 32];

#[test]
fn commitment_vector() {
    let c = commitment(&Pubkey::new_from_array(M), 1, &SALT, &Pubkey::new_from_array(PAYOUT));
    assert_eq!(hex::encode(c), "5b77425d652629c8462f9d168a0b3b1e7cf8405a93730c289a709827e145cee3");
}

#[test]
fn resolve_digest_vector() {
    let d = resolve_digest(&Pubkey::new_from_array(M), 1);
    assert_eq!(hex::encode(d), "835a4dda2280067cee0273fb13120d5909b1198a3c6707cd960c9af5e3206025");
}
