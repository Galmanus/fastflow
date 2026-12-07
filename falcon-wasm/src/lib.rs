//! The bettor's post-quantum key, in the browser.
//!
//! The side, the salt and the FN-DSA-512 signing key are made here and stay on
//! the bettor's device. The node that relays the bet only ever sees the
//! commitment; the program only moves a ticket's money on a signature by this
//! key. Byte definitions match programs/vineland-market/src/lib.rs exactly:
//!   C      = sha256("vsm-ticket-v2" ‖ market ‖ side ‖ salt ‖ sha256(vk))
//!   payout = sha256("vsm-payout-v2" ‖ market ‖ C ‖ destination)
//! All byte arguments and results are lowercase hex.

use fn_dsa::{
    sign_key_size, signature_size, vrfy_key_size, KeyPairGenerator, KeyPairGeneratorStandard, SigningKey,
    SigningKeyStandard, VerifyingKey, VerifyingKeyStandard, DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW,
};
use rand_core::OsRng;
use sha2::{Digest, Sha256};
use wasm_bindgen::prelude::*;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Result<Vec<u8>, JsError> {
    if s.len() % 2 != 0 {
        return Err(JsError::new("odd-length hex"));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| JsError::new("not hex")))
        .collect()
}

fn unhex32(s: &str, what: &str) -> Result<[u8; 32], JsError> {
    unhex(s)?.try_into().map_err(|_| JsError::new(&format!("{what} must be 32 bytes")))
}

pub fn key_hash_bytes(vk: &[u8]) -> [u8; 32] {
    Sha256::digest(vk).into()
}

pub fn commitment_bytes(market: &[u8; 32], side: u8, salt: &[u8; 32], key_hash: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vsm-ticket-v2");
    h.update(market);
    h.update([side]);
    h.update(salt);
    h.update(key_hash);
    h.finalize().into()
}

pub fn payout_digest_bytes(market: &[u8; 32], c: &[u8; 32], destination: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vsm-payout-v2");
    h.update(market);
    h.update(c);
    h.update(destination);
    h.finalize().into()
}

/// A fresh FN-DSA-512 key pair: `{"sk","vk","key_hash"}` (hex).
#[wasm_bindgen]
pub fn keygen() -> String {
    let mut kg = KeyPairGeneratorStandard::default();
    let mut sk = vec![0u8; sign_key_size(FN_DSA_LOGN_512)];
    let mut vk = vec![0u8; vrfy_key_size(FN_DSA_LOGN_512)];
    kg.keygen(FN_DSA_LOGN_512, &mut OsRng, &mut sk, &mut vk);
    format!(r#"{{"sk":"{}","vk":"{}","key_hash":"{}"}}"#, hex(&sk), hex(&vk), hex(&key_hash_bytes(&vk)))
}

/// 32 random bytes for the ticket salt (hex).
#[wasm_bindgen]
pub fn random_salt() -> String {
    let mut s = [0u8; 32];
    getrandom::getrandom(&mut s).expect("browser randomness");
    hex(&s)
}

/// The ticket commitment C (hex). `side`: 0 = NO, 1 = YES.
#[wasm_bindgen]
pub fn commitment(market: &str, side: u8, salt: &str, key_hash: &str) -> Result<String, JsError> {
    if side > 1 {
        return Err(JsError::new("side must be 0 (NO) or 1 (YES)"));
    }
    let c = commitment_bytes(&unhex32(market, "market")?, side, &unhex32(salt, "salt")?, &unhex32(key_hash, "key hash")?);
    Ok(hex(&c))
}

/// The bettor's FN-DSA-512 signature releasing ticket `c` to `destination` (hex).
#[wasm_bindgen]
pub fn sign_payout(sk: &str, market: &str, c: &str, destination: &str) -> Result<String, JsError> {
    let mut k = SigningKeyStandard::decode(&unhex(sk)?).ok_or_else(|| JsError::new("not an FN-DSA signing key"))?;
    let digest = payout_digest_bytes(&unhex32(market, "market")?, &unhex32(c, "commitment")?, &unhex32(destination, "destination")?);
    let mut sig = vec![0u8; signature_size(k.get_logn())];
    k.sign(&mut OsRng, &DOMAIN_NONE, &HASH_ID_RAW, &digest, &mut sig);
    Ok(hex(&sig))
}

/// Checks a payout signature the way the program does (for the UI and tests).
#[wasm_bindgen]
pub fn verify_payout(vk: &str, market: &str, c: &str, destination: &str, sig: &str) -> Result<bool, JsError> {
    let Some(k) = VerifyingKeyStandard::decode(&unhex(vk)?) else { return Ok(false) };
    let digest = payout_digest_bytes(&unhex32(market, "market")?, &unhex32(c, "commitment")?, &unhex32(destination, "destination")?);
    Ok(k.verify(&unhex(sig)?, &DOMAIN_NONE, &HASH_ID_RAW, &digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors computed independently with Python hashlib (07/12), the same
    // ones programs/vineland-market/tests/market.rs pins.
    #[test]
    fn vectors_match_program() {
        assert_eq!(hex(&commitment_bytes(&[1; 32], 1, &[2; 32], &[3; 32])), "479c7bc6c5757048d5c88f0445d8ae370d430ca0cc5a96b41cf1fc3597bb3354");
        assert_eq!(hex(&payout_digest_bytes(&[1; 32], &[5; 32], &[4; 32])), "0125fe7dac80c1ebb993b0ab967b38f43e07ccd8caa5bcc6ed3ebf787dcfbbc8");
    }

    #[test]
    fn sign_then_verify_and_destination_binding() {
        let k = keygen();
        let field = |name: &str| k.split(&format!("\"{name}\":\"")).nth(1).unwrap().split('"').next().unwrap().to_string();
        let (sk, vk) = (field("sk"), field("vk"));
        let (m, c, d1, d2) = (hex(&[1; 32]), hex(&[5; 32]), hex(&[4; 32]), hex(&[6; 32]));
        let sig = sign_payout(&sk, &m, &c, &d1).unwrap();
        assert!(verify_payout(&vk, &m, &c, &d1, &sig).unwrap());
        assert!(!verify_payout(&vk, &m, &c, &d2, &sig).unwrap(), "signature must not cover another destination");
    }
}
