//! # Groth16 over BN254: the instant lane's on-chain verifier
//!
//! Vineland's sovereign lane verifies a Circle-STARK on chain in 213 staged
//! transactions (`tests/committee_free.rs`, measured: max 1,208,842 CU per tx),
//! because a crowd proof is ~194 KB and verifying it costs tens of millions of
//! CU. This module is the other lane: a single Groth16 proof over BN254,
//! verified in ONE instruction with Solana's `alt_bn128` pairing/add/mul
//! syscalls. A Groth16 proof is three group elements (~256 bytes), and its
//! verification is one multi-pairing plus a public-input multiexp: it fits a
//! transaction with CU to spare (benchmarked in `tests/groth16_onchain.rs`).
//!
//! The same `verify` runs in two places without a recompile: `solana-bn254`
//! dispatches to the real syscall on `target_os = "solana"` and to `ark-bn254`
//! off chain, so this function is both the program's verifier and the host
//! benchmark.
//!
//! ## What this proves, and what it does NOT (read this)
//!
//! `verify` is a correct, complete Groth16 verifier: it accepts a proof iff the
//! Groth16 equation
//!
//! ```text
//!   e(A, B) = e(alpha, beta) · e(vk_x, gamma) · e(C, delta),
//!   vk_x = IC[0] + Σ_j input_j · IC[j+1]
//! ```
//!
//! holds for the given verifying key, proof, and public inputs. That is all it
//! proves: that *some* valid Groth16 proof exists for *these* public inputs
//! under *this* verifying key. Whether the statement behind the verifying key
//! is "the two riverrun crowd proofs verify for (root, nullifier, action,
//! round) bound to recipient" depends entirely on the CIRCUIT the key was
//! generated for. That circuit (the Circle-STARK verifier, proven recursively
//! so its validity collapses into one BN254 proof) is the production step and
//! is NOT in this crate: it needs the SP1 toolchain and is scripted under
//! `docs/groth16-instant-lane/`. The verifying key shipped with a real
//! deployment MUST come from that circuit's trusted setup; until then this lane
//! is sound only as a cost-and-plumbing measurement, and the tests build the
//! key/proof vectors from known exponents (no circuit, no soundness) solely to
//! exercise `verify`.

use solana_bn254::prelude::{alt_bn128_addition, alt_bn128_multiplication, alt_bn128_pairing, AltBn128Error};

/// A G1 point in EIP-197 big-endian encoding: `be(x) ‖ be(y)`.
pub const G1_LEN: usize = 64;
/// A G2 point in EIP-197 big-endian encoding: `be(x.c1) ‖ be(x.c0) ‖ be(y.c1) ‖ be(y.c0)`.
pub const G2_LEN: usize = 128;
/// One pairing term is a (G1, G2) pair.
const PAIR_LEN: usize = G1_LEN + G2_LEN;
/// A field element (a scalar, or one coordinate), big-endian.
pub const FE_LEN: usize = 32;

/// The BN254 base field modulus `q`, big-endian, for negating a G1 point's `y`.
/// `0x30644e72e131a029b85045b68181585d97816a916871ca8d3c208c16d87cfd47`.
const Q_BE: [u8; 32] = [
    0x30, 0x64, 0x4e, 0x72, 0xe1, 0x31, 0xa0, 0x29, 0xb8, 0x50, 0x45, 0xb6, 0x81, 0x81, 0x58, 0x5d,
    0x97, 0x81, 0x6a, 0x91, 0x68, 0x71, 0xca, 0x8d, 0x3c, 0x20, 0x8c, 0x16, 0xd8, 0x7c, 0xfd, 0x47,
];

/// A Groth16 verifying key, every point in EIP-197 big-endian bytes. `ic` has
/// exactly `public_inputs.len() + 1` entries (the constant term `IC[0]` first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyingKey {
    pub alpha_g1: [u8; G1_LEN],
    pub beta_g2: [u8; G2_LEN],
    pub gamma_g2: [u8; G2_LEN],
    pub delta_g2: [u8; G2_LEN],
    pub ic: Vec<[u8; G1_LEN]>,
}

/// A Groth16 proof: `A, C` in G1 and `B` in G2, EIP-197 big-endian bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub a: [u8; G1_LEN],
    pub b: [u8; G2_LEN],
    pub c: [u8; G1_LEN],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Groth16Error {
    /// `ic.len()` is not `public_inputs.len() + 1`.
    MalformedVerifyingKey,
    /// A public input is not a canonical scalar, or a point is off curve: the
    /// syscall rejected the bytes.
    Syscall,
}

impl From<AltBn128Error> for Groth16Error {
    fn from(_: AltBn128Error) -> Self {
        Groth16Error::Syscall
    }
}

/// `q - y` as a 32-byte big-endian value: the `y` of `-P` for a G1 point `P`.
/// The point at infinity (all zeros) negates to itself.
fn neg_fq_be(y: &[u8; FE_LEN]) -> [u8; FE_LEN] {
    if *y == [0u8; FE_LEN] {
        return [0u8; FE_LEN];
    }
    let mut out = [0u8; FE_LEN];
    let mut borrow = 0i16;
    for i in (0..FE_LEN).rev() {
        let diff = Q_BE[i] as i16 - y[i] as i16 - borrow;
        if diff < 0 {
            out[i] = (diff + 256) as u8;
            borrow = 1;
        } else {
            out[i] = diff as u8;
            borrow = 0;
        }
    }
    out
}

/// `-P` for a G1 point in EIP-197 bytes: keep `x`, negate `y`.
fn negate_g1(p: &[u8; G1_LEN]) -> [u8; G1_LEN] {
    let mut out = *p;
    let mut y = [0u8; FE_LEN];
    y.copy_from_slice(&p[FE_LEN..]);
    out[FE_LEN..].copy_from_slice(&neg_fq_be(&y));
    out
}

/// `scalar · point` in G1, via the `alt_bn128` multiplication syscall.
fn mul_g1(point: &[u8; G1_LEN], scalar: &[u8; FE_LEN]) -> Result<[u8; G1_LEN], Groth16Error> {
    let mut input = [0u8; G1_LEN + FE_LEN];
    input[..G1_LEN].copy_from_slice(point);
    input[G1_LEN..].copy_from_slice(scalar);
    let out = alt_bn128_multiplication(&input)?;
    let mut g1 = [0u8; G1_LEN];
    g1.copy_from_slice(&out[..G1_LEN]);
    Ok(g1)
}

/// `a + b` in G1, via the `alt_bn128` addition syscall.
fn add_g1(a: &[u8; G1_LEN], b: &[u8; G1_LEN]) -> Result<[u8; G1_LEN], Groth16Error> {
    let mut input = [0u8; 2 * G1_LEN];
    input[..G1_LEN].copy_from_slice(a);
    input[G1_LEN..].copy_from_slice(b);
    let out = alt_bn128_addition(&input)?;
    let mut g1 = [0u8; G1_LEN];
    g1.copy_from_slice(&out[..G1_LEN]);
    Ok(g1)
}

/// `vk_x = IC[0] + Σ_j input_j · IC[j+1]`, the public-input multiexp.
fn prepared_input(vk: &VerifyingKey, public_inputs: &[[u8; FE_LEN]]) -> Result<[u8; G1_LEN], Groth16Error> {
    if vk.ic.len() != public_inputs.len() + 1 {
        return Err(Groth16Error::MalformedVerifyingKey);
    }
    let mut acc = vk.ic[0];
    for (j, input) in public_inputs.iter().enumerate() {
        let term = mul_g1(&vk.ic[j + 1], input)?;
        acc = add_g1(&acc, &term)?;
    }
    Ok(acc)
}

/// Verify a Groth16 proof. Returns `Ok(true)` iff the Groth16 equation holds.
///
/// The check is the single multi-pairing
/// `e(-A, B) · e(alpha, beta) · e(vk_x, gamma) · e(C, delta) == 1`,
/// one `alt_bn128_pairing` syscall over four terms, after the public-input
/// multiexp. See the module docs for what a `true` does and does not attest.
pub fn verify(vk: &VerifyingKey, proof: &Proof, public_inputs: &[[u8; FE_LEN]]) -> Result<bool, Groth16Error> {
    let vk_x = prepared_input(vk, public_inputs)?;
    let neg_a = negate_g1(&proof.a);

    let mut input = Vec::with_capacity(4 * PAIR_LEN);
    let mut push = |g1: &[u8; G1_LEN], g2: &[u8; G2_LEN]| {
        input.extend_from_slice(g1);
        input.extend_from_slice(g2);
    };
    push(&neg_a, &proof.b);
    push(&vk.alpha_g1, &vk.beta_g2);
    push(&vk_x, &vk.gamma_g2);
    push(&proof.c, &vk.delta_g2);

    let out = alt_bn128_pairing(&input)?;
    // EIP-197: a 32-byte big-endian 1 means the pairing product is the identity.
    let mut one = [0u8; 32];
    one[31] = 1;
    Ok(out.as_slice() == one)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ark_bn254::{Fq, Fq2, Fr, G1Affine, G2Affine};
    use ark_ec::AffineRepr;
    use ark_ff::{BigInteger, PrimeField};

    fn fq_be(x: &Fq) -> [u8; 32] {
        let mut out = [0u8; 32];
        let b = x.into_bigint().to_bytes_be(); // <= 32 bytes
        out[32 - b.len()..].copy_from_slice(&b);
        out
    }

    fn fr_be(x: &Fr) -> [u8; 32] {
        let mut out = [0u8; 32];
        let b = x.into_bigint().to_bytes_be();
        out[32 - b.len()..].copy_from_slice(&b);
        out
    }

    /// `P -> be(x) ‖ be(y)`.
    fn g1_eip(p: &G1Affine) -> [u8; G1_LEN] {
        assert!(!p.infinity, "not infinity");
        let mut out = [0u8; G1_LEN];
        out[..32].copy_from_slice(&fq_be(&p.x));
        out[32..].copy_from_slice(&fq_be(&p.y));
        out
    }

    /// `P -> be(x.c1) ‖ be(x.c0) ‖ be(y.c1) ‖ be(y.c0)` (EIP-197 cross order).
    fn g2_eip(p: &G2Affine) -> [u8; G2_LEN] {
        assert!(!p.infinity, "not infinity");
        let (x, y): (Fq2, Fq2) = (p.x, p.y);
        let mut out = [0u8; G2_LEN];
        out[..32].copy_from_slice(&fq_be(&x.c1));
        out[32..64].copy_from_slice(&fq_be(&x.c0));
        out[64..96].copy_from_slice(&fq_be(&y.c1));
        out[96..].copy_from_slice(&fq_be(&y.c0));
        out
    }

    fn g1(s: &Fr) -> G1Affine {
        (G1Affine::generator() * s).into()
    }
    fn g2(s: &Fr) -> G2Affine {
        (G2Affine::generator() * s).into()
    }

    /// Build a verifying key, proof and ONE public input that satisfy the
    /// Groth16 equation BY CONSTRUCTION, from known exponents. This is not a
    /// proof of any circuit (there is no circuit, no trusted setup, no
    /// soundness): it is the minimal real-point vector that makes `verify`
    /// return true, so the test exercises the verifier and the on-chain
    /// benchmark measures a real pairing. See the module docs.
    fn satisfying_tuple(x1: Fr) -> (VerifyingKey, Proof, [[u8; 32]; 1]) {
        let (a, b, c, d) = (Fr::from(7u64), Fr::from(11u64), Fr::from(13u64), Fr::from(17u64));
        let (ic0, ic1) = (Fr::from(3u64), Fr::from(5u64));
        let cc = Fr::from(19u64);

        // vk_x exponent = ic0 + x1·ic1; choose B = g2 (exponent 1), so the
        // left side e(A,B) has exponent A_s, which must equal the right side.
        let vx = ic0 + x1 * ic1;
        let a_s = a * b + vx * c + cc * d;

        let vk = VerifyingKey {
            alpha_g1: g1_eip(&g1(&a)),
            beta_g2: g2_eip(&g2(&b)),
            gamma_g2: g2_eip(&g2(&c)),
            delta_g2: g2_eip(&g2(&d)),
            ic: vec![g1_eip(&g1(&ic0)), g1_eip(&g1(&ic1))],
        };
        let proof = Proof {
            a: g1_eip(&g1(&a_s)),
            b: g2_eip(&G2Affine::generator()),
            c: g1_eip(&g1(&cc)),
        };
        (vk, proof, [fr_be(&x1)])
    }

    #[test]
    fn accepts_a_valid_proof() {
        let (vk, proof, publics) = satisfying_tuple(Fr::from(42u64));
        assert_eq!(verify(&vk, &proof, &publics), Ok(true), "a satisfying tuple must verify");
    }

    #[test]
    fn rejects_a_tampered_public_input() {
        let (vk, proof, _) = satisfying_tuple(Fr::from(42u64));
        // The proof was made for input 42; claim 43 and the equation breaks.
        let wrong = [fr_be(&Fr::from(43u64))];
        assert_eq!(verify(&vk, &proof, &wrong), Ok(false), "a different public input must not verify");
    }

    #[test]
    fn rejects_a_tampered_proof() {
        let (vk, mut proof, publics) = satisfying_tuple(Fr::from(42u64));
        // Flip A to another valid point: still on curve, wrong relation.
        proof.a = g1_eip(&g1(&Fr::from(8u64)));
        assert_eq!(verify(&vk, &proof, &publics), Ok(false), "a wrong A must not verify");
    }

    #[test]
    fn negation_is_consistent() {
        // -P has the same x and q - y; verify via a pairing identity
        // e(P, Q)·e(-P, Q) == 1 for any Q.
        let p = g1_eip(&g1(&Fr::from(123u64)));
        let q = g2_eip(&g2(&Fr::from(456u64)));
        let np = negate_g1(&p);
        let mut input = Vec::new();
        input.extend_from_slice(&p);
        input.extend_from_slice(&q);
        input.extend_from_slice(&np);
        input.extend_from_slice(&q);
        let out = alt_bn128_pairing(&input).unwrap();
        let mut one = [0u8; 32];
        one[31] = 1;
        assert_eq!(out.as_slice(), one, "e(P,Q)·e(-P,Q) must be 1");
    }
}
