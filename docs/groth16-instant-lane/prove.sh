#!/usr/bin/env bash
# Produce the instant lane's PRODUCTION Groth16 artifacts: a verifying key and a
# proof that actually attest the riverrun membership, via SP1 (STARK -> Groth16).
#
# This is the pending 20% of docs/groth16-instant-lane/PLAN.md. It needs the SP1
# toolchain and network, neither available in the build sandbox tonight. Run it
# on a machine with both. It does NOT touch mainnet or any deployed program.
#
# Output (written to ./out):
#   vk.bin      the Groth16 verifying key for the circuit (EIP-197 bytes)
#   proof.bin   a sample proof for one withdrawal's public inputs
#   groth16_vk.json  the key, for wiring into programs/vineland-groth16
set -euo pipefail
cd "$(dirname "$0")"

if ! command -v cargo-prove >/dev/null 2>&1; then
  echo "SP1 not found. Install it, then re-run:"
  echo "  curl -L https://sp1up.succinct.xyz | bash && sp1up"
  exit 1
fi

OUT=./out
mkdir -p "$OUT"

# 1. Build the guest ELF (the circuit = the native verifier, run in the zkVM).
#    sp1-guest.rs is the entrypoint; it depends on riverrun-m31 at ce5e8c7.
echo "[1/3] building the SP1 guest (riverrun verify)..."
( cd sp1-guest && cargo prove build )

# 2. Prove one withdrawal and wrap to Groth16 over BN254.
#    The host feeds real proof bytes + public inputs (export them from a
#    `prove_withdraw_bound` bundle via the vineland CLI), proves the guest, and
#    calls prover.groth16() to get the on-chain-cheap wrap.
echo "[2/3] proving + wrapping to Groth16 (this is the slow step)..."
cargo run --release --manifest-path sp1-host/Cargo.toml -- \
  --bundle "${1:-bundle.json}" --out "$OUT"

# 3. Emit the verifying key in the byte layout programs/vineland-groth16 expects
#    (alpha|beta|gamma|delta|ic...), big-endian EIP-197.
echo "[3/3] exporting the verifying key..."
cargo run --release --manifest-path sp1-host/Cargo.toml -- \
  --export-vk --out "$OUT"

echo "done. wire $OUT/groth16_vk.json into programs/vineland-groth16 and set"
echo "groth16_e2e.rs to load proof.bin: then the test proves a real membership,"
echo "not a constructed tuple. Audit before any mainnet deploy."
