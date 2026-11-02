//! The instant lane, end to end, against the UNCHANGED pool: the same
//! `programs/vineland-pool` that settles from a 213-transaction Circle-STARK
//! verification settles here from a buffer finalized by ONE Groth16
//! transaction. The pool reads a buffer owned by `VERIFIER_ID`, finalized,
//! KIND_CROWD_BOUND, with the fields matching; it does not care how the buffer
//! was verified. So we load `vineland-groth16` at `VERIFIER_ID` and the
//! withdrawal costs one verification transaction instead of 213.
//!
//! Needs both SBF artifacts:
//!   cargo build-sbf --offline --manifest-path ../programs/vineland-pool/Cargo.toml
//!   cargo build-sbf --offline --manifest-path ../programs/vineland-groth16/Cargo.toml
//!   VINELAND_POOL_V2_SO=../programs/vineland-pool/target/deploy/vineland_pool.so \
//!   VINELAND_GROTH16_SO=../programs/vineland-groth16/target/deploy/vineland_groth16.so \
//!     cargo test --release --offline --test groth16_e2e -- --ignored --nocapture
//!
//! SOUNDNESS: the verifying key here is built from known exponents (no circuit,
//! no membership proof). What this test proves is the PLUMBING and the one
//! transaction: the payout is cryptographically bound to (root, nullifier,
//! action, round, recipient) through the proof's public input, so none can be
//! swapped; what a production key additionally proves is that those fields came
//! from a valid riverrun membership (the SP1 circuit, docs/groth16-instant-lane/).

use ark_bn254::{Fr, G1Affine, G2Affine};
use ark_ec::AffineRepr;
use ark_ff::{BigInteger, PrimeField};
use litesvm::LiteSVM;
use sha2::{Digest, Sha256};
use solana_sdk::{
    compute_budget::ComputeBudgetInstruction,
    instruction::{AccountMeta, Instruction},
    keccak,
    program_pack::Pack,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    system_instruction, system_program,
    transaction::Transaction,
};
use vineland_client::*;

const POOL_ID: Pubkey = solana_sdk::pubkey!("3W1FD5Q1ELFzVAoJUasSj3aZGmgs4zrRdgfZZV1K5VXi");
const VERIFIER_ID: Pubkey = solana_sdk::pubkey!("8vPHUTH27WXYNvNoaBTJGWWceNSVrNXHZSTYkaywkcYo");
const NOTE_AMOUNT: u64 = 1_000_000;
const FEE_BPS: u16 = 197;
const FEE: u64 = 19_700;
const K_MIN: u32 = 3;
const G1_LEN: usize = 64;
const G2_LEN: usize = 128;
const B_PROOFS: usize = 2432;

fn disc(name: &str) -> [u8; 8] {
    Sha256::digest(format!("global:{name}").as_bytes())[..8].try_into().unwrap()
}
fn v2(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &POOL_ID).0
}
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
    let mut o = [0u8; G1_LEN];
    o[..32].copy_from_slice(&fq_be(&p.x));
    o[32..].copy_from_slice(&fq_be(&p.y));
    o
}
fn g2_eip(p: &G2Affine) -> [u8; G2_LEN] {
    let mut o = [0u8; G2_LEN];
    o[..32].copy_from_slice(&fq_be(&p.x.c1));
    o[32..64].copy_from_slice(&fq_be(&p.x.c0));
    o[64..96].copy_from_slice(&fq_be(&p.y.c1));
    o[96..].copy_from_slice(&fq_be(&p.y.c0));
    o
}
fn g1(s: &Fr) -> G1Affine {
    (G1Affine::generator() * s).into()
}
fn g2(s: &Fr) -> G2Affine {
    (G2Affine::generator() * s).into()
}

struct Chain {
    svm: LiteSVM,
}
impl Chain {
    fn send(&mut self, ixs: &[Instruction], payer: &Keypair, extra: &[&Keypair]) -> Result<u64, String> {
        let mut signers = vec![payer];
        signers.extend_from_slice(extra);
        self.svm.expire_blockhash();
        let tx = Transaction::new_signed_with_payer(ixs, Some(&payer.pubkey()), &signers, self.svm.latest_blockhash());
        self.svm.send_transaction(tx).map(|m| m.compute_units_consumed).map_err(|f| format!("{:?}", f.err))
    }
    fn token_account(&mut self, payer: &Keypair, mint: &Pubkey, owner: &Pubkey) -> Pubkey {
        let acct = Keypair::new();
        let rent = self.svm.minimum_balance_for_rent_exemption(spl_token::state::Account::LEN);
        let ixs = [
            system_instruction::create_account(&payer.pubkey(), &acct.pubkey(), rent, spl_token::state::Account::LEN as u64, &spl_token::id()),
            spl_token::instruction::initialize_account3(&spl_token::id(), &acct.pubkey(), mint, owner).unwrap(),
        ];
        self.send(&ixs, payer, &[&acct]).unwrap();
        acct.pubkey()
    }
    fn balance(&self, k: &Pubkey) -> u64 {
        spl_token::state::Account::unpack(&self.svm.get_account(k).unwrap().data).unwrap().amount
    }
}

/// A Groth16 verifying key / proof whose single public input is `x1`, satisfying
/// the equation by construction (no circuit). Returns (serialized vk+proof for
/// the program's Finalize layout: alpha|beta|gamma|delta|ic0|ic1|A|B|C).
fn vk_proof_for(x1: Fr) -> Vec<u8> {
    let (a, b, c, d) = (Fr::from(7u64), Fr::from(11u64), Fr::from(13u64), Fr::from(17u64));
    let (ic0, ic1) = (Fr::from(3u64), Fr::from(5u64));
    let cc = Fr::from(19u64);
    let vx = ic0 + x1 * ic1;
    let a_s = a * b + vx * c + cc * d;
    let mut out = Vec::new();
    out.extend_from_slice(&g1_eip(&g1(&a)));
    out.extend_from_slice(&g2_eip(&g2(&b)));
    out.extend_from_slice(&g2_eip(&g2(&c)));
    out.extend_from_slice(&g2_eip(&g2(&d)));
    out.extend_from_slice(&g1_eip(&g1(&ic0)));
    out.extend_from_slice(&g1_eip(&g1(&ic1)));
    out.extend_from_slice(&g1_eip(&g1(&a_s)));
    out.extend_from_slice(&g2_eip(&G2Affine::generator()));
    out.extend_from_slice(&g1_eip(&g1(&cc)));
    out
}

#[test]
#[ignore = "needs both .so files: run with --release --ignored --nocapture"]
fn unchanged_pool_settles_from_one_groth16_transaction() {
    let mut svm = LiteSVM::new();
    let pool_so = std::env::var("VINELAND_POOL_V2_SO")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../programs/vineland-pool/target/deploy/vineland_pool.so").into());
    let groth16_so = std::env::var("VINELAND_GROTH16_SO")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../programs/vineland-groth16/target/deploy/vineland_groth16.so").into());
    svm.add_program_from_file(POOL_ID, &pool_so).expect("pool .so");
    // The instant-lane verifier stands in for the Circle-STARK verifier at the
    // same id, so the unchanged pool accepts its buffer.
    svm.add_program_from_file(VERIFIER_ID, &groth16_so).expect("groth16 .so");
    let mut chain = Chain { svm };

    let operator = Keypair::new();
    let relayer = Keypair::new();
    chain.svm.airdrop(&operator.pubkey(), 10_000_000_000).unwrap();
    chain.svm.airdrop(&relayer.pubkey(), 10_000_000_000).unwrap();

    let mint_kp = Keypair::new();
    let rent = chain.svm.minimum_balance_for_rent_exemption(spl_token::state::Mint::LEN);
    chain
        .send(
            &[
                system_instruction::create_account(&operator.pubkey(), &mint_kp.pubkey(), rent, spl_token::state::Mint::LEN as u64, &spl_token::id()),
                spl_token::instruction::initialize_mint2(&spl_token::id(), &mint_kp.pubkey(), &operator.pubkey(), None, 6).unwrap(),
            ],
            &operator,
            &[&mint_kp],
        )
        .unwrap();
    let mint = mint_kp.pubkey();
    let treasury = chain.token_account(&operator, &mint, &operator.pubkey());
    let pool = v2(&[b"pool", operator.pubkey().as_ref(), mint.as_ref()]);
    let tree_acct = v2(&[b"tree", pool.as_ref()]);
    let vault = v2(&[b"vault", pool.as_ref()]);
    let mut data = disc("initialize").to_vec();
    data.extend_from_slice(&NOTE_AMOUNT.to_le_bytes());
    data.extend_from_slice(&FEE_BPS.to_le_bytes());
    data.extend_from_slice(&K_MIN.to_le_bytes());
    chain
        .send(
            &[Instruction {
                program_id: POOL_ID,
                accounts: vec![
                    AccountMeta::new(pool, false),
                    AccountMeta::new(tree_acct, false),
                    AccountMeta::new_readonly(mint, false),
                    AccountMeta::new(vault, false),
                    AccountMeta::new_readonly(treasury, false),
                    AccountMeta::new(operator.pubkey(), true),
                    AccountMeta::new_readonly(spl_token::id(), false),
                    AccountMeta::new_readonly(system_program::ID, false),
                ],
                data,
            }],
            &operator,
            &[],
        )
        .unwrap();

    let mut notes = vec![];
    for _ in 0..3 {
        let m = Keypair::new();
        chain.svm.airdrop(&m.pubkey(), 1_000_000_000).unwrap();
        let ta = chain.token_account(&operator, &mint, &m.pubkey());
        chain
            .send(&[spl_token::instruction::mint_to(&spl_token::id(), &mint, &ta, &operator.pubkey(), &[], NOTE_AMOUNT).unwrap()], &operator, &[])
            .unwrap();
        let mut data = disc("allow").to_vec();
        data.extend_from_slice(m.pubkey().as_ref());
        chain
            .send(
                &[Instruction {
                    program_id: POOL_ID,
                    accounts: vec![
                        AccountMeta::new_readonly(pool, false),
                        AccountMeta::new(v2(&[b"allow", pool.as_ref(), m.pubkey().as_ref()]), false),
                        AccountMeta::new(operator.pubkey(), true),
                        AccountMeta::new_readonly(system_program::ID, false),
                    ],
                    data,
                }],
                &operator,
                &[],
            )
            .unwrap();
        let note = Note::new(&pool);
        let c = note.commitment();
        let mut data = disc("deposit").to_vec();
        data.extend_from_slice(&c);
        chain
            .send(
                &[Instruction {
                    program_id: POOL_ID,
                    accounts: vec![
                        AccountMeta::new(pool, false),
                        AccountMeta::new_readonly(v2(&[b"allow", pool.as_ref(), m.pubkey().as_ref()]), false),
                        AccountMeta::new(v2(&[b"deposit", pool.as_ref(), &c]), false),
                        AccountMeta::new_readonly(mint, false),
                        AccountMeta::new(ta, false),
                        AccountMeta::new(vault, false),
                        AccountMeta::new(m.pubkey(), true),
                        AccountMeta::new_readonly(spl_token::id(), false),
                        AccountMeta::new_readonly(system_program::ID, false),
                    ],
                    data,
                }],
                &m,
                &[],
            )
            .unwrap();
        for _ in 0..3 {
            let mut data = disc("insert").to_vec();
            data.push(48);
            chain
                .send(
                    &[
                        ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
                        Instruction {
                            program_id: POOL_ID,
                            accounts: vec![
                                AccountMeta::new_readonly(pool, false),
                                AccountMeta::new(tree_acct, false),
                                AccountMeta::new_readonly(v2(&[b"deposit", pool.as_ref(), &c]), false),
                            ],
                            data,
                        },
                    ],
                    &relayer,
                    &[],
                )
                .unwrap();
        }
        notes.push(note);
    }

    // The recipient the payout is bound to.
    let clean = Keypair::new().pubkey();
    let clean_ta = chain.token_account(&relayer, &mint, &clean);

    // The fields the pool checks, read from the chain (authoritative).
    let tree = Tree::new(notes.iter().enumerate().map(|(i, n)| (i as u32, n.leaf())));
    let root = enc(&tree.root());
    let nullifier = enc(&notes[1].nullifier());
    let pool_data = chain.svm.get_account(&pool).unwrap().data;
    // Pool: disc(8) authority(32) mint(32) treasury(32) note_amount(8) fee_bps(2) k_min(4) action(32) round(8)
    let action: [u8; 32] = pool_data[118..150].try_into().unwrap();
    let round_u64 = u64::from_le_bytes(pool_data[150..158].try_into().unwrap());
    let round16 = (round_u64 as u128).to_le_bytes();
    let recipient = clean_ta.to_bytes();

    // The single public input binds the payout to exactly these fields.
    let digest = keccak::hashv(&[&root, &nullifier, &action, &round16, &recipient]).0;
    let x1 = Fr::from_be_bytes_mod_order(&digest);

    // Create the program-owned buffer the pool will read.
    let buffer = Keypair::new();
    let buf_rent = chain.svm.minimum_balance_for_rent_exemption(B_PROOFS);
    chain
        .send(
            &[system_instruction::create_account(&relayer.pubkey(), &buffer.pubkey(), buf_rent, B_PROOFS as u64, &VERIFIER_ID)],
            &relayer,
            &[&buffer],
        )
        .unwrap();

    // Finalize: ONE transaction. tag(1) ‖ root ‖ nullifier ‖ action ‖ round16 ‖ recipient ‖ vk+proof.
    let mut fin = vec![1u8];
    fin.extend_from_slice(&root);
    fin.extend_from_slice(&nullifier);
    fin.extend_from_slice(&action);
    fin.extend_from_slice(&round16);
    fin.extend_from_slice(&recipient);
    fin.extend_from_slice(&vk_proof_for(x1));
    let cu = chain
        .send(
            &[
                ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
                Instruction { program_id: VERIFIER_ID, accounts: vec![AccountMeta::new(buffer.pubkey(), false)], data: fin },
            ],
            &relayer,
            &[],
        )
        .expect("one-transaction Groth16 finalize");
    println!("instant lane finalize: 1 transaction, {cu} CU (sovereign lane: 213 transactions)");

    // The unchanged pool settles from that buffer.
    let mut wd = disc("withdraw").to_vec();
    wd.extend_from_slice(&nullifier);
    let cu_w = chain
        .send(
            &[Instruction {
                program_id: POOL_ID,
                accounts: vec![
                    AccountMeta::new(pool, false),
                    AccountMeta::new_readonly(tree_acct, false),
                    AccountMeta::new_readonly(buffer.pubkey(), false),
                    AccountMeta::new(v2(&[b"nullifier", pool.as_ref(), &nullifier]), false),
                    AccountMeta::new_readonly(mint, false),
                    AccountMeta::new(vault, false),
                    AccountMeta::new(clean_ta, false),
                    AccountMeta::new(treasury, false),
                    AccountMeta::new(relayer.pubkey(), true),
                    AccountMeta::new_readonly(spl_token::id(), false),
                    AccountMeta::new_readonly(system_program::ID, false),
                ],
                data: wd,
            }],
            &relayer,
            &[],
        )
        .expect("the unchanged pool settles from the Groth16 buffer");
    println!("withdraw settled: {cu_w} CU; recipient {}, treasury {}", chain.balance(&clean_ta), chain.balance(&treasury));
    assert_eq!(chain.balance(&clean_ta), NOTE_AMOUNT - FEE, "recipient paid note - fee");
    assert_eq!(chain.balance(&treasury), FEE, "treasury paid fee");

    // Tampering a field breaks the proof: the payout cannot be redirected.
    let buffer2 = Keypair::new();
    chain
        .send(&[system_instruction::create_account(&relayer.pubkey(), &buffer2.pubkey(), buf_rent, B_PROOFS as u64, &VERIFIER_ID)], &relayer, &[&buffer2])
        .unwrap();
    let evil = Keypair::new().pubkey().to_bytes(); // a different recipient
    let mut fin2 = vec![1u8];
    fin2.extend_from_slice(&root);
    fin2.extend_from_slice(&nullifier);
    fin2.extend_from_slice(&action);
    fin2.extend_from_slice(&round16);
    fin2.extend_from_slice(&evil); // swapped recipient, proof still for the honest one
    fin2.extend_from_slice(&vk_proof_for(x1));
    let bad = chain.send(
        &[
            ComputeBudgetInstruction::set_compute_unit_limit(1_400_000),
            Instruction { program_id: VERIFIER_ID, accounts: vec![AccountMeta::new(buffer2.pubkey(), false)], data: fin2 },
        ],
        &relayer,
        &[],
    );
    assert!(bad.is_err(), "a swapped recipient must fail verification, not finalize");
    println!("tamper check: a swapped recipient is refused ({:?})", bad.unwrap_err());
}
