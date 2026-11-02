# The instant lane: one-transaction private payments

Status: prototype built and measured in LiteSVM (2026-11-02). Not deployed.
Author: Manuel Guilherme.

## The problem, in one number

A private payment today verifies a Circle-STARK on chain in **213 transactions**
(measured, `client/tests/committee_free.rs`), the heaviest at **1,208,842 CU**
(the per-transaction cap is 1,400,000). The cause is proof size: a crowd proof
is ~194 KB (binding ~110 KB + membership ~84 KB), uploaded 1,015 bytes at a
time, which is ~192 of those 213 transactions, then verified across the staged
FRI stages. On a public RPC, with a confirmation per transaction, that is the
~10 minutes the deck admits.

Nobody runs payroll, pays a supplier, or lets an AI agent pay for an API on a
rail where one payment is 213 transactions and ten minutes. The privacy is the
differentiator; the latency is the dealbreaker.

## The feature

Verify the payment in **one transaction**. Keep the post-quantum Circle-STARK as
the proof of computation, but collapse the *on-chain* step into a single
Groth16-over-BN254 proof checked with Solana's `alt_bn128` pairing syscall.

Measured, this session, in LiteSVM:

| | sovereign lane (today) | instant lane (this prototype) |
|---|---|---|
| on-chain transactions to verify | **213** | **1** |
| heaviest verification transaction | 1,208,842 CU | **80,209 CU** (finalize) |
| Groth16 verification alone | — | **79,253 CU** |
| proof uploaded on chain | ~194 KB | ~256 bytes (3 group elements) |
| withdraw settle (unchanged) | 38,134 CU | 38,134 CU |
| post-quantum on-chain verification | yes | no (see tradeoff) |

The Groth16 verification costs 79,253 CU, about 6% of one transaction's budget.
External references agree on the order: `groth16-solana` reports < 200,000 CU,
an SP1 verifier on devnet 104,874 CU; the `alt_bn128` syscalls are live on
mainnet, and the block cap was raised 60M to 100M CU (SIMD-0286, Jul 2026).

## The architecture: two lanes, one pool

`programs/vineland-pool` never verifies a proof itself. Its `withdraw` reads a
buffer account **owned by `VERIFIER_ID`**, checks it is finalized
(`FINAL_SETTLEABLE`), the right kind (`KIND_CROWD_BOUND`), and that its fields
(root, nullifier, action, round, recipient) match the pool and the request. It
does not care *how* the buffer came to be finalized.

So the instant lane is a drop-in verifier at the same `VERIFIER_ID`:

- **sovereign lane** — `riverrun-m31-verifier` (mirror-pool): 213 transactions,
  pure hash-based Circle-STARK, post-quantum, no trusted setup. Kept for anyone
  who wants the full guarantee and will wait.
- **instant lane** — `programs/vineland-groth16` (built this session): one
  transaction. Its `Finalize` verifies a Groth16 proof whose single public input
  is `keccak256(root ‖ nullifier ‖ action ‖ round ‖ recipient)` reduced mod r,
  then writes exactly the buffer the pool already settles from.

`client/tests/groth16_e2e.rs` proves it end to end: the **unchanged** pool
settles a withdrawal from a buffer finalized by one Groth16 transaction
(recipient paid 980,300, treasury 19,700), and a swapped recipient is refused at
verification (`Custom(1)`) — the payout is cryptographically bound to the
fields, so the relayer cannot redirect it.

## The honest tradeoff (do not skip)

Groth16 over BN254 is **not post-quantum**: its security rests on a pairing a
quantum computer breaks, and it needs a per-circuit trusted setup. The sovereign
lane's Circle-STARK is hash-based: post-quantum, no setup. Wrapping the STARK in
a Groth16 for cheap on-chain verification therefore trades the post-quantum
guarantee *at the on-chain verification boundary* for 213x fewer transactions.

This is why it is a lane, not a replacement. The product keeps the sovereign
lane for the post-quantum promise and offers the instant lane where latency is
the binding constraint (agents, payroll at scale). Say both out loud.

## What is real tonight, and what is not

Real and measured:
- A correct, complete Groth16 verifier (`client/src/groth16.rs`): 4/4 unit tests
  (accepts a valid proof, rejects a tampered public input, rejects a tampered
  proof, pairing-negation identity).
- The on-chain verifier program and its one-transaction cost (79,253 CU).
- The end-to-end settlement against the unchanged pool, and the field binding.

Not real yet (the pending 20%, and it is the cryptographic core):
- The **circuit**. Tonight's verifying key and proof are built from known
  exponents to measure the verifier; there is no circuit, no trusted setup, no
  soundness. A `true` means "a valid Groth16 proof exists for these public
  inputs", not "a valid riverrun membership exists". The production circuit must
  verify the two Circle-STARK crowd proofs, so that its validity collapses into
  the one BN254 proof. **Do not deploy the instant lane to settle real money
  until that key is wired.**

## The production path (SP1), scripted

The riverrun verifier is already Rust, and SP1 is built on the same Plonky3
substrate riverrun uses. So the circuit is an SP1 guest that runs the existing
native verifier and commits the public inputs; SP1 proves it and wraps the proof
to Groth16 over BN254; the wrap verifies on Solana in one transaction (the
`sp1-solana` verifier, ~104,874 CU, matches this prototype's budget).

Guest (sketch; see `sp1-guest.rs`):

```rust
#![no_main]
sp1_zkvm::entrypoint!(main);
pub fn main() {
    let binding: Vec<u8>    = sp1_zkvm::io::read();   // slot 0 proof bytes
    let membership: Vec<u8> = sp1_zkvm::io::read();   // slot 1 proof bytes
    let root: [u8;32]       = sp1_zkvm::io::read();
    let nullifier: [u8;32]  = sp1_zkvm::io::read();
    let action: [u8;32]     = sp1_zkvm::io::read();
    let round: [u8;16]      = sp1_zkvm::io::read();
    let recipient: [u8;32]  = sp1_zkvm::io::read();
    // The same code the sovereign lane runs on chain, run once in the zkVM:
    assert!(riverrun_m31::verify_crowd_bound(
        &binding, &membership, root, nullifier, action, round, recipient));
    // Public input the Solana verifier will bind the payout to.
    sp1_zkvm::io::commit_slice(&keccak(root, nullifier, action, round, recipient));
}
```

Blocked only by the environment tonight: `cargo-prove`/SP1 is not installed and
crates.io is unreachable (403), so SP1 cannot be fetched or run here. The script
`prove.sh` installs SP1, builds the guest, proves, wraps to Groth16, and writes
the verifying key and a proof fixture for `groth16_e2e.rs` to check against a
real statement. Run it on a machine with network and the SP1 toolchain.

## Bonus, sound and shippable now: the relayer upload

Separate from the lanes, the sovereign lane itself was leaving speed on the
table. The relayer uploaded the ~192 WRITE transactions one at a time, each
confirmed before the next, with a comment fearing a batch on a public RPC. But
`Rpc::land_all_with` (already in the tree, written for exactly this: send all,
poll, re-sign only what did not land, five rounds, skip-preflight) solves that.
`client/src/bin/relayer.rs` now uploads the WRITEs through it. This is
post-quantum-preserving and needs no circuit; it compiles. Measure the
wall-clock win with a real devnet withdrawal before deploying.

## How to reproduce

```sh
# baseline: the 213-transaction sovereign lane
solana program dump -u devnet 8vPHUTH27WXYNvNoaBTJGWWceNSVrNXHZSTYkaywkcYo /tmp/v.so
cd client && RIVERRUN_VERIFIER_SO=/tmp/v.so \
  cargo test --release --offline --test committee_free -- --ignored --nocapture

# the instant-lane verifier: correctness
cargo test --release --offline --lib groth16 -- --nocapture

# build the program and measure one-transaction verification
cargo build-sbf --offline --manifest-path ../programs/vineland-groth16/Cargo.toml
cd client && cargo test --release --offline --test groth16_onchain -- --ignored --nocapture

# end to end: the unchanged pool settles from one Groth16 transaction
VINELAND_POOL_V2_SO=../programs/vineland-pool/target/deploy/vineland_pool.so \
VINELAND_GROTH16_SO=../programs/vineland-groth16/target/deploy/vineland_groth16.so \
  cargo test --release --offline --test groth16_e2e -- --ignored --nocapture
```
