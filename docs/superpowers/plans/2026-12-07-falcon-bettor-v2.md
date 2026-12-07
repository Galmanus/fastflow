# v2: the bettor is post-quantum (Falcon), and anyone can bet from the browser

Manuel, 07/12 16:54-16:56: "É PRA VC USAR FALCON", "falcon é a criptografia pós quântica na
solana"; chose "Assinatura do bettor" + "Falcon na demo do bot"; demo "Ao vivo + replay";
Apple-grade UX; re-sent the brief: "could this be a real product that people will actually
use? ... a working end-to-end demo".

## Protocol change (new program id; v1 `6kwv...` and its markets stay untouched)

- Commitment: `C = sha256("vsm-ticket-v2" ‖ market ‖ side ‖ salt ‖ sha256(falcon_vk))`.
  The bettor's FN-DSA-512 key replaces the ed25519 payout key. Side, salt and key are
  made in the bettor's browser and never leave it before resolution.
- `BettorKey` PDA `[b"bettor", key_hash]`: the 897-byte vk written in chunks (same mechanics
  as `ResolverKey`), locked only if `sha256(vk) == key_hash` and the key decodes.
- `reveal(side, salt, key_hash)`: opens C, stores `key_hash` on the ticket. No signature:
  knowing the preimage is the authority, and a copied reveal pays nothing (claim is signed).
- `claim(sig)` with a `destination` token account of the pool mint: Falcon signature by the
  ticket's key over `sha256("vsm-claim-v2" ‖ market ‖ C ‖ destination)`. A bot that resubmits
  the signature with its own destination gets `BadSignature`.
- `refund` / `refund_unsealed`: same signed-destination rule.
- Resolution unchanged (FN-DSA-512 resolver key).

Tests first (LiteSVM, `programs/vineland-market/tests/market.rs`): claim with valid Falcon
sig pays destination; same sig with another destination → BadSignature; sig by another key →
BadSignature; claim before key locked → KeyNotLocked; lock with vk whose hash ≠ seed → refused;
refunds signed; every existing v1 test ported to v2 commitments still passes.

## Browser (`falcon-wasm/`, wasm-bindgen over fn-dsa =0.4.0)

`keygen() -> {sk, vk, key_hash}`, `sign_claim(sk, market, c, destination) -> sig`.
Kept in the browser's storage; export/backup shown to the user.

## Node (`vsm-node`, hosted for the demo)

`POST /api/market/:pk/bet {commitment}` → open_ticket(C) + STARK withdrawal of a demo note
bound to escrow(C) + seal. Reveal and claim relay what the browser sends. The node never
learns the side before reveal and cannot redirect a claim. Hosting: Manuel's machine + ngrok
or a VPS (Manuel's call). Offline → the site plays the recorded run.

## Bot demo

Copycat bot: transparent control (copies in seconds) vs sealed (abstains), plus live
Falcon refusals: front-run claim with its own destination → BadSignature; forged resolution →
BadSignature. Every refusal is a real devnet transaction with an explorer link.

## Site (Apple product-page language)

One flow: question → pick a side → "Seal my bet" → sealing (real tx count) → "Only you know"
→ resolved → "Claim with your Falcon key". The copycat story as the dramatic section.
Replay when no node. Loaded with frontend-design; screenshots reviewed at 393 and 1440.

## Cut order if late

(1) program v2 + tests, (2) browser Falcon + node bet/claim end to end on devnet,
(3) site, (4) bot Falcon refusals, (5) README + video script.
