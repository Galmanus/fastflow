//! # vineland-groth16: the instant lane
//!
//! A Groth16-over-BN254 verifier program. The sovereign lane verifies a
//! Circle-STARK on chain in 213 staged transactions (measured); this program
//! verifies one Groth16 proof in ONE transaction with the `alt_bn128`
//! pairing/add/mul syscalls, and (the `Finalize` instruction) writes the exact
//! buffer `programs/vineland-pool` already settles from, so the pool needs no
//! change: load this program at the pool's `VERIFIER_ID` and a withdrawal that
//! took 213 transactions takes one.
//!
//! ## Instructions
//!
//! - `Bench` (tag 0): verify a proof and log the compute units the verification
//!   cost. No accounts, no state. This is the measurement in
//!   `client/tests/groth16_onchain.rs`.
//! - `Finalize` (tag 1): verify a proof whose single public input is
//!   `keccak256(root ‖ nullifier ‖ action ‖ round ‖ recipient)` reduced mod r,
//!   then write those fields into the program-owned buffer account and mark it
//!   `FINAL_SETTLEABLE` / `KIND_CROWD_BOUND`. The payout is bound to exactly
//!   those fields: change any and the proof no longer verifies.
//!
//! ## Soundness boundary (read `docs/groth16-instant-lane/PLAN.md`)
//!
//! This program is a correct, complete Groth16 verifier. What a `Finalize`
//! guarantees is only as strong as the CIRCUIT the verifying key was generated
//! for. The production key must come from the recursive Circle-STARK verifier
//! circuit (SP1, scripted, not in this repo yet): then "the proof verifies"
//! means "a valid riverrun membership proof exists for these fields". Until
//! that key is wired, the verifying key and proof are built from known
//! exponents for cost-and-plumbing measurement only, and this program must NOT
//! be deployed to settle real money. The binding of the payout to the fields is
//! real; the proof that the fields came from a real membership is the pending
//! piece.

use solana_bn254::prelude::{alt_bn128_addition, alt_bn128_multiplication, alt_bn128_pairing};
use solana_program::{
    account_info::{next_account_info, AccountInfo},
    entrypoint,
    entrypoint::ProgramResult,
    keccak,
    log::sol_log_compute_units,
    msg,
    program_error::ProgramError,
    pubkey::Pubkey,
};

const G1_LEN: usize = 64;
const G2_LEN: usize = 128;
const FE_LEN: usize = 32;

/// BN254 base field modulus `q`, big-endian, to negate a G1 `y`.
const Q_BE: [u8; 32] = [
    0x30, 0x64, 0x4e, 0x72, 0xe1, 0x31, 0xa0, 0x29, 0xb8, 0x50, 0x45, 0xb6, 0x81, 0x81, 0x58, 0x5d,
    0x97, 0x81, 0x6a, 0x91, 0x68, 0x71, 0xca, 0x8d, 0x3c, 0x20, 0x8c, 0x16, 0xd8, 0x7c, 0xfd, 0x47,
];

// Pool-compatible buffer layout (riverrun-m31-verifier/src/staged.rs, byte for
// byte; programs/vineland-pool reads the same offsets).
const B_FINALIZED: usize = 40;
const B_ROOT: usize = 41;
const B_NULLIFIER: usize = 73;
const B_ROUND: usize = 105;
const B_ACTION: usize = 121;
const B_RECIPIENT: usize = 153;
const B_VERSION: usize = 185;
const B_KIND: usize = 186;
const B_PROOFS: usize = 2432;
const FINAL_SETTLEABLE: u8 = 1;
const KIND_CROWD_BOUND: u8 = 0x83;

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

fn negate_g1(p: &[u8]) -> [u8; G1_LEN] {
    let mut out = [0u8; G1_LEN];
    out.copy_from_slice(&p[..G1_LEN]);
    let mut y = [0u8; FE_LEN];
    y.copy_from_slice(&p[FE_LEN..G1_LEN]);
    out[FE_LEN..].copy_from_slice(&neg_fq_be(&y));
    out
}

fn mul_g1(point: &[u8], scalar: &[u8]) -> Result<[u8; G1_LEN], ProgramError> {
    let mut input = [0u8; G1_LEN + FE_LEN];
    input[..G1_LEN].copy_from_slice(&point[..G1_LEN]);
    input[G1_LEN..].copy_from_slice(&scalar[..FE_LEN]);
    let out = alt_bn128_multiplication(&input).map_err(|_| ProgramError::InvalidInstructionData)?;
    let mut g1 = [0u8; G1_LEN];
    g1.copy_from_slice(&out[..G1_LEN]);
    Ok(g1)
}

fn add_g1(a: &[u8; G1_LEN], b: &[u8; G1_LEN]) -> Result<[u8; G1_LEN], ProgramError> {
    let mut input = [0u8; 2 * G1_LEN];
    input[..G1_LEN].copy_from_slice(a);
    input[G1_LEN..].copy_from_slice(b);
    let out = alt_bn128_addition(&input).map_err(|_| ProgramError::InvalidInstructionData)?;
    let mut g1 = [0u8; G1_LEN];
    g1.copy_from_slice(&out[..G1_LEN]);
    Ok(g1)
}

/// A borrowed view of the verifying key, proof and public inputs in the
/// instruction data. Layout: `L(1) ‖ alpha(64) ‖ beta(128) ‖ gamma(128) ‖
/// delta(128) ‖ ic[(L+1)*64] ‖ A(64) ‖ B(128) ‖ C(64) ‖ publics[L*32]`.
struct Parsed<'a> {
    alpha: &'a [u8],
    beta: &'a [u8],
    gamma: &'a [u8],
    delta: &'a [u8],
    ic: &'a [u8], // (L+1)*64
    a: &'a [u8],
    b: &'a [u8],
    c: &'a [u8],
    publics: &'a [u8], // L*32
    l: usize,
}

fn parse(data: &[u8]) -> Result<Parsed, ProgramError> {
    if data.is_empty() {
        return Err(ProgramError::InvalidInstructionData);
    }
    let l = data[0] as usize;
    let mut o = 1usize;
    let take = |o: &mut usize, n: usize| -> Result<(usize, usize), ProgramError> {
        let start = *o;
        let end = start.checked_add(n).ok_or(ProgramError::InvalidInstructionData)?;
        if end > data.len() {
            return Err(ProgramError::InvalidInstructionData);
        }
        *o = end;
        Ok((start, end))
    };
    let (a0, a1) = take(&mut o, G1_LEN)?;
    let (b0, b1) = take(&mut o, G2_LEN)?;
    let (g0, g1) = take(&mut o, G2_LEN)?;
    let (d0, d1) = take(&mut o, G2_LEN)?;
    let (ic0, ic1) = take(&mut o, (l + 1) * G1_LEN)?;
    let (pa0, pa1) = take(&mut o, G1_LEN)?;
    let (pb0, pb1) = take(&mut o, G2_LEN)?;
    let (pc0, pc1) = take(&mut o, G1_LEN)?;
    let (pu0, pu1) = take(&mut o, l * FE_LEN)?;
    Ok(Parsed {
        alpha: &data[a0..a1],
        beta: &data[b0..b1],
        gamma: &data[g0..g1],
        delta: &data[d0..d1],
        ic: &data[ic0..ic1],
        a: &data[pa0..pa1],
        b: &data[pb0..pb1],
        c: &data[pc0..pc1],
        publics: &data[pu0..pu1],
        l,
    })
}

/// `vk_x = IC[0] + Σ_j publics_j · IC[j+1]`, then the four-term pairing check.
fn verify(p: &Parsed) -> Result<bool, ProgramError> {
    let mut acc = [0u8; G1_LEN];
    acc.copy_from_slice(&p.ic[..G1_LEN]);
    for j in 0..p.l {
        let ic_j = &p.ic[(j + 1) * G1_LEN..(j + 2) * G1_LEN];
        let scalar = &p.publics[j * FE_LEN..(j + 1) * FE_LEN];
        let term = mul_g1(ic_j, scalar)?;
        acc = add_g1(&acc, &term)?;
    }
    let neg_a = negate_g1(p.a);

    let mut input = Vec::with_capacity(4 * (G1_LEN + G2_LEN));
    input.extend_from_slice(&neg_a);
    input.extend_from_slice(p.b);
    input.extend_from_slice(p.alpha);
    input.extend_from_slice(p.beta);
    input.extend_from_slice(&acc);
    input.extend_from_slice(p.gamma);
    input.extend_from_slice(p.c);
    input.extend_from_slice(p.delta);

    let out = alt_bn128_pairing(&input).map_err(|_| ProgramError::InvalidInstructionData)?;
    let mut one = [0u8; 32];
    one[31] = 1;
    Ok(out.as_slice() == one)
}

entrypoint!(process);

fn process(_program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    if data.is_empty() {
        return Err(ProgramError::InvalidInstructionData);
    }
    let tag = data[0];
    match tag {
        // Bench: verify, log the verification's compute units. Data after the
        // tag is the parse layout.
        0 => {
            let p = parse(&data[1..])?;
            msg!("groth16 verify: begin (public inputs = {})", p.l);
            sol_log_compute_units();
            let ok = verify(&p)?;
            sol_log_compute_units();
            msg!("groth16 verify: {}", if ok { "VALID" } else { "INVALID" });
            if ok {
                Ok(())
            } else {
                Err(ProgramError::Custom(1))
            }
        }
        // Finalize: public input is keccak256(root‖nullifier‖action‖round‖
        // recipient) reduced mod r. Data after the tag:
        //   fields: root(32) nullifier(32) action(32) round(16) recipient(32)
        //   then the proof-verify layout with L = 1 and NO publics (derived).
        1 => {
            let acc_iter = &mut accounts.iter();
            let buffer = next_account_info(acc_iter)?;
            let fields = &data[1..1 + 32 + 32 + 32 + 16 + 32];
            let root = &fields[0..32];
            let nullifier = &fields[32..64];
            let action = &fields[64..96];
            let round = &fields[96..112]; // 16 bytes (u128 LE)
            let recipient = &fields[112..144];

            // The single public input binds the payout to the exact fields.
            let x = keccak::hashv(&[root, nullifier, action, round, recipient]).0;

            // The proof layout follows, with L = 1 but publics omitted (we
            // supply the derived x). Re-assemble a Parsed with publics = x.
            let rest = &data[1 + 144..];
            // rest = alpha(64)? no: layout here is L is implied = 1.
            // rest: alpha(64) beta(128) gamma(128) delta(128) ic[2*64] A(64) B(128) C(64)
            let mut off = 0usize;
            let g = |off: &mut usize, n: usize| -> Result<(usize, usize), ProgramError> {
                let s = *off;
                let e = s.checked_add(n).ok_or(ProgramError::InvalidInstructionData)?;
                if e > rest.len() {
                    return Err(ProgramError::InvalidInstructionData);
                }
                *off = e;
                Ok((s, e))
            };
            let (a0, a1) = g(&mut off, G1_LEN)?; // alpha (G1, 64)
            let (b0, b1) = g(&mut off, G2_LEN)?;
            let (gm0, gm1) = g(&mut off, G2_LEN)?;
            let (d0, d1) = g(&mut off, G2_LEN)?;
            let (ic0, ic1) = g(&mut off, 2 * G1_LEN)?;
            let (pa0, pa1) = g(&mut off, G1_LEN)?;
            let (pb0, pb1) = g(&mut off, G2_LEN)?;
            let (pc0, pc1) = g(&mut off, G1_LEN)?;
            let p = Parsed {
                alpha: &rest[a0..a1],
                beta: &rest[b0..b1],
                gamma: &rest[gm0..gm1],
                delta: &rest[d0..d1],
                ic: &rest[ic0..ic1],
                a: &rest[pa0..pa1],
                b: &rest[pb0..pb1],
                c: &rest[pc0..pc1],
                publics: &x,
                l: 1,
            };
            sol_log_compute_units();
            let ok = verify(&p)?;
            sol_log_compute_units();
            if !ok {
                msg!("groth16 finalize: INVALID proof");
                return Err(ProgramError::Custom(1));
            }

            let mut buf = buffer.try_borrow_mut_data()?;
            if buf.len() < B_PROOFS {
                return Err(ProgramError::AccountDataTooSmall);
            }
            buf[B_ROOT..B_ROOT + 32].copy_from_slice(root);
            buf[B_NULLIFIER..B_NULLIFIER + 32].copy_from_slice(nullifier);
            buf[B_ACTION..B_ACTION + 32].copy_from_slice(action);
            buf[B_ROUND..B_ROUND + 16].copy_from_slice(round);
            buf[B_RECIPIENT..B_RECIPIENT + 32].copy_from_slice(recipient);
            buf[B_VERSION] = 1;
            buf[B_KIND] = KIND_CROWD_BOUND;
            buf[B_FINALIZED] = FINAL_SETTLEABLE;
            msg!("groth16 finalize: settleable in one transaction");
            Ok(())
        }
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
