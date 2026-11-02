//! The instant lane, on chain: load `vineland-groth16` into LiteSVM, verify one
//! Groth16 proof in ONE transaction, and print the compute units it cost. This
//! is the measured counterpart to `committee_free.rs`'s "213 transactions, max
//! 1,208,842 CU": there, 213 transactions; here, one.
//!
//! Needs the program artifact (built offline):
//!   cargo build-sbf --offline --manifest-path ../programs/vineland-groth16/Cargo.toml
//!   VINELAND_GROTH16_SO=../programs/vineland-groth16/target/deploy/vineland_groth16.so \
//!     cargo test --release --offline --test groth16_onchain -- --ignored --nocapture
//!
//! The verifying key, proof and public input are built from known exponents
//! (see `groth16.rs` docs): a real BN254 proof-shaped vector that satisfies the
//! Groth16 equation, to measure the verifier. It is NOT a proof of membership;
//! that circuit is the SP1 step under docs/groth16-instant-lane/.

use ark_bn254::{Fr, G1Affine, G2Affine};
use ark_ec::AffineRepr;
use ark_ff::{BigInteger, PrimeField};
use litesvm::LiteSVM;
use solana_sdk::{
    compute_budget::ComputeBudgetInstruction,
    instruction::Instruction,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    transaction::Transaction,
};

const G1_LEN: usize = 64;
const G2_LEN: usize = 128;

fn fq_be(x: &ark_bn254::Fq) -> [u8; 32] {
    let mut out = [0u8; 32];
    let b = x.into_bigint().to_bytes_be();
    out[32 - b.len()..].copy_from_slice(&b);
    out
}
fn fr_be(x: &Fr) -> [u8; 32] {
    let mut out = [0u8; 32];
    let b = x.into_bigint().to_bytes_be();
    out[32 - b.len()..].copy_from_slice(&b);
    out
}
fn g1_eip(p: &G1Affine) -> [u8; G1_LEN] {
    let mut out = [0u8; G1_LEN];
    out[..32].copy_from_slice(&fq_be(&p.x));
    out[32..].copy_from_slice(&fq_be(&p.y));
    out
}
fn g2_eip(p: &G2Affine) -> [u8; G2_LEN] {
    let mut out = [0u8; G2_LEN];
    out[..32].copy_from_slice(&fq_be(&p.x.c1));
    out[32..64].copy_from_slice(&fq_be(&p.x.c0));
    out[64..96].copy_from_slice(&fq_be(&p.y.c1));
    out[96..].copy_from_slice(&fq_be(&p.y.c0));
    out
}
fn g1(s: &Fr) -> G1Affine {
    (G1Affine::generator() * s).into()
}
fn g2(s: &Fr) -> G2Affine {
    (G2Affine::generator() * s).into()
}

/// BENCH instruction data: `0 ‖ L ‖ alpha ‖ beta ‖ gamma ‖ delta ‖ ic ‖ A ‖ B ‖ C ‖ publics`.
fn bench_data(x1: Fr) -> Vec<u8> {
    let (a, b, c, d) = (Fr::from(7u64), Fr::from(11u64), Fr::from(13u64), Fr::from(17u64));
    let (ic0, ic1) = (Fr::from(3u64), Fr::from(5u64));
    let cc = Fr::from(19u64);
    let vx = ic0 + x1 * ic1;
    let a_s = a * b + vx * c + cc * d;

    let mut data = vec![0u8, 1u8]; // tag=0 (bench), L=1
    data.extend_from_slice(&g1_eip(&g1(&a))); // alpha
    data.extend_from_slice(&g2_eip(&g2(&b))); // beta
    data.extend_from_slice(&g2_eip(&g2(&c))); // gamma
    data.extend_from_slice(&g2_eip(&g2(&d))); // delta
    data.extend_from_slice(&g1_eip(&g1(&ic0))); // ic[0]
    data.extend_from_slice(&g1_eip(&g1(&ic1))); // ic[1]
    data.extend_from_slice(&g1_eip(&g1(&a_s))); // A
    data.extend_from_slice(&g2_eip(&G2Affine::generator())); // B = g2
    data.extend_from_slice(&g1_eip(&g1(&cc))); // C
    data.extend_from_slice(&fr_be(&x1)); // public input
    data
}

#[test]
#[ignore = "needs the SBF artifact in VINELAND_GROTH16_SO: run with --release"]
fn one_transaction_verify() {
    let mut svm = LiteSVM::new();
    let groth16_id = Pubkey::new_from_array([0x67; 32]);
    let so = std::env::var("VINELAND_GROTH16_SO")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../programs/vineland-groth16/target/deploy/vineland_groth16.so").into());
    svm.add_program_from_file(groth16_id, &so).expect("load vineland_groth16.so");

    let payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 1_000_000_000).unwrap();

    let data = bench_data(Fr::from(42u64));
    let ix = Instruction { program_id: groth16_id, accounts: vec![], data };
    let tx = Transaction::new_signed_with_payer(
        &[ComputeBudgetInstruction::set_compute_unit_limit(1_400_000), ix],
        Some(&payer.pubkey()),
        &[&payer],
        svm.latest_blockhash(),
    );
    let meta = svm.send_transaction(tx).expect("verify in one transaction");

    // The two sol_log_compute_units probes bracket the verification.
    let remaining: Vec<u64> = meta
        .logs
        .iter()
        .filter_map(|l| l.split("consumption: ").nth(1))
        .filter_map(|r| r.split(' ').next())
        .filter_map(|n| n.parse::<u64>().ok())
        .collect();
    let verify_cu = if remaining.len() >= 2 { remaining[0] - remaining[1] } else { 0 };
    for l in &meta.logs {
        println!("{l}");
    }
    println!("--------------------------------------------------");
    println!("instant lane: ONE transaction, total {} CU, verification {} CU", meta.compute_units_consumed, verify_cu);
    println!("sovereign lane (committee_free): 213 transactions, max 1,208,842 CU per transaction");
    println!("--------------------------------------------------");

    assert!(meta.compute_units_consumed < 1_400_000, "a Groth16 verify fits one transaction's compute cap");
}
