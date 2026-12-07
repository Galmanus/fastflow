//! Pins the byte formats the market program (v2) and the client must agree on.
//! The same vectors are asserted by the program's tests
//! (programs/vineland-market/tests/market.rs, `vectors_match_client`) and by
//! falcon-wasm; they were computed independently with Python hashlib (07/12).

use solana_sdk::pubkey::Pubkey;
use vineland_client::market::{commitment, falcon_keygen, falcon_sign_payout, falcon_verify_payout, key_hash, payout_digest, resolve_digest};

const M: [u8; 32] = [1; 32];

#[test]
fn commitment_vector() {
    let c = commitment(&Pubkey::new_from_array(M), 1, &[2; 32], &[3; 32]);
    assert_eq!(hex::encode(c), "479c7bc6c5757048d5c88f0445d8ae370d430ca0cc5a96b41cf1fc3597bb3354");
}

#[test]
fn payout_digest_vector() {
    let d = payout_digest(&Pubkey::new_from_array(M), &[5; 32], &Pubkey::new_from_array([4; 32]));
    assert_eq!(hex::encode(d), "0125fe7dac80c1ebb993b0ab967b38f43e07ccd8caa5bcc6ed3ebf787dcfbbc8");
}

#[test]
fn resolve_digest_vector() {
    let d = resolve_digest(&Pubkey::new_from_array(M), 1);
    assert_eq!(hex::encode(d), "835a4dda2280067cee0273fb13120d5909b1198a3c6707cd960c9af5e3206025");
}

#[test]
fn payout_signature_binds_destination() {
    let (sk, vk) = falcon_keygen();
    let m = Pubkey::new_from_array(M);
    let (d1, d2) = (Pubkey::new_unique(), Pubkey::new_unique());
    let sig = falcon_sign_payout(&sk, &m, &[5; 32], &d1).unwrap();
    assert!(falcon_verify_payout(&vk, &m, &[5; 32], &d1, &sig));
    assert!(!falcon_verify_payout(&vk, &m, &[5; 32], &d2, &sig));
    assert_eq!(key_hash(&vk).len(), 32);
}
