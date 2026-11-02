//! SP1 guest for the instant lane's production circuit (SKELETON).
//!
//! This is the circuit whose validity the one on-chain Groth16 proof attests:
//! it runs the SAME native riverrun verification the sovereign lane stages on
//! chain, once, inside the zkVM, and commits the public inputs. SP1 (Plonky3,
//! the substrate riverrun already uses) proves this execution and wraps the
//! proof to Groth16 over BN254; that wrap is what `programs/vineland-groth16`
//! verifies in one transaction.
//!
//! It is a skeleton: it needs the SP1 toolchain to build (see prove.sh), and the
//! exact riverrun entrypoint name must be matched to mirror-pool at ce5e8c7
//! (the crate exposes the crowd binding + membership verifiers that the staged
//! program composes; call the same functions here, non-staged, monolithic). Do
//! not treat a successful build of this file as soundness: an external audit of
//! the circuit and the trusted setup is required before mainnet.

#![no_main]
sp1_zkvm::entrypoint!(main);

use riverrun_m31 as riverrun;

pub fn main() {
    // The two crowd proofs (slot 0 binding, slot 1 membership), exactly the
    // bytes the sovereign lane uploads, plus the public inputs the pool checks.
    let binding: Vec<u8> = sp1_zkvm::io::read_vec();
    let membership: Vec<u8> = sp1_zkvm::io::read_vec();
    let root: [u8; 32] = sp1_zkvm::io::read();
    let nullifier: [u8; 32] = sp1_zkvm::io::read();
    let action: [u8; 32] = sp1_zkvm::io::read();
    let round: [u8; 16] = sp1_zkvm::io::read();
    let recipient: [u8; 32] = sp1_zkvm::io::read();

    // Run the monolithic verifier (the composition the staged program proves in
    // pieces): both crowd proofs verify, recipient-bound, sharing one C, for
    // these public inputs. Match this call to riverrun's actual API at ce5e8c7.
    let ok = riverrun::zk::verify_crowd_bound(
        &binding,
        &membership,
        &root,
        &nullifier,
        &action,
        &round,
        &recipient,
    );
    assert!(ok, "the crowd proofs do not verify for these public inputs");

    // The Solana verifier binds the payout to exactly these fields: the single
    // public input is their keccak, matching programs/vineland-groth16::Finalize.
    let mut h = sp1_zkvm::keccak256(&[&root[..], &nullifier[..], &action[..], &round[..], &recipient[..]].concat());
    // Reduce into the BN254 scalar field happens on the host when forming the
    // public input; commit the 32-byte digest here.
    sp1_zkvm::io::commit_slice(&h);
    core::hint::black_box(&mut h);
}
