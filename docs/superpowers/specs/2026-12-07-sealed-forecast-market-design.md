# Sealed forecast market on Vineland: design

Status: draft for Manuel's approval, 2026-12-07.
Target: Solana Foundation "Perps and Prediction Markets" hackathon. The page says submissions close "Tuesday 8 December, 4:00pm ET"; at least one link (GitHub, live demo, or video); work must be built during the hackathon; new features on existing projects are allowed if what is new is stated.

## Intent

A prediction market where nobody, including the operator, can see **who** bet or **which side** they took until the market resolves. Amounts stay public. The crowd is known (Vineland's allowlist), so it reads as a legitimate private market, not an anonymous casino.

Why: positions that are visible get copied, front-run and used to pressure people. Documented in 2026: copycat bots following large military-market bets ("copycat wagers of $200,000 and $100,000", financemagnates, 20 Aug 2026), wallet clusters traced by Bubblemaps (cointelegraph, 19 May 2026). Messari's argument (cointelegraph, 20 Jan 2026) is that the real control is restricting access upfront, which is what the allowlist already does.

Judge sentence: "Your team stakes real money on 'will we ship by March 1', and nobody, not even the admin running it, can see who bet against the team until it resolves."

Why Solana and why us: the bet is authorized by a post-quantum STARK verified on chain by Solana itself, with no trusted setup; the outcome is signed with Falcon (FN-DSA) and verified on chain. The closest competitor in this hackathon (`mdlog/veiled-markets-solana`) hides the wallet only, not the side, and relies on a "one-party trusted-setup ceremony".

## Goals

1. One market goes through its whole life on devnet: create, sealed bets from at least 3 allowlisted members, close, Falcon-signed resolution, winner reveals, payout to fresh addresses, losers never reveal.
2. Every step has a devnet transaction link in the README and the video.
3. A public web page (Vercel) that shows the market live from devnet: phase, sealed pot, number of sealed tickets, nothing else until resolution; after it, reveals and payouts.
4. A 3-minute video that tells the judge sentence and shows the refusals (wrong secret, double claim, unsigned resolution).

## Non-goals

- Live odds or a tradeable order book (sealed sides make this impossible by design; say so).
- Mainnet. Devnet only, stated everywhere.
- Changing the Vineland pool or verifier programs. Nothing already on devnet is redeployed.
- Browser-side proving. Proofs are made by the local Vineland node (native Rust, ~5 s on this machine per the committee-free run).

## Anti-goals (would be a failure even if it works)

- Calling it anonymous, a mixer, or hidden amounts. Guard stays: hides WHO and WHICH SIDE, not HOW MUCH.
- Calling Vineland "a pool". It is the privacy layer; the pool is mechanism.
- Any number in the pitch that no run produced.
- Claiming the Seeker or a wallet "signs post-quantum" (lesson from moonseal: Seed Vault signs ed25519).

## Constraints (observed)

- Pool v2 `3W1FD5Q1…` and verifier `8vPHUTH2…` on devnet; pool `GSZyL74A…`, test dollar mint `AvS7vsgS…` (docs/DEVNET_RUN_COMMITTEE_FREE.md).
- One note = 1,000,000 base units; fee 197 bps; the recipient of the committee-free run received 980300. k_min = 3.
- `withdraw(nullifier)` pays `note - fee` to `recipient`, a token account of the pool mint that is not the vault, and the recipient's address is bound inside the proof (lib.rs:236-292, 683-687).
- One verified withdrawal took 213 transactions in 618 s on devnet. So a sealed bet costs ~10 minutes of chain time. Demo bets must be placed before recording.
- Deposits need operator approval (allowlist). Operator and relayer keys: `~/.vineland/devnet/`.
- Devnet public RPC rate-limits multi-transaction flows (429); retry with backoff and resend the same bytes.

## Approaches considered

- **A. Sealed market (picked by Manuel).** Hide bettor and side until resolution; STARK once per bet; cheap reveal; Falcon-signed resolution.
- B. Private position, public odds. Hide bettor only; side totals public. Rejected: head-on with veiled-markets, edge shrinks to "PQ and no setup".
- C. Falcon only, no privacy. Rejected: weak story, does not use Vineland.

## Design

### Ticket commitment

At bet time the bettor picks: `side` (YES/NO), a random 32-byte `salt`, and a fresh `payout` wallet.

`C = sha256("vsm-ticket-v1" ‖ market ‖ side ‖ salt ‖ payout)`

`payout` is inside C, so a reveal copied by someone else still pays the original bettor: front-running a reveal gains nothing.

### Escrow and the bet

1. `open_ticket(C)`: anyone (the relayer), **only while the market is `Open`**. Creates the escrow token account at PDA `[b"ticket", market, C]`, authority = market PDA, mint = pool mint. Records the ticket as `Pending`.
2. The Vineland node proves a withdrawal whose recipient is that escrow (unchanged pool flow, ~213 tx).
3. `seal_ticket(C, nullifier)`: anyone, before the relayer closes the verifier buffer. **Proves on chain that the money came through Vineland** (review finding 1): the verifier buffer is owned by the verifier program, is `FINAL_SETTLEABLE`, and its recipient field equals this escrow; the pool's nullifier record PDA `[b"nullifier", pool, nullifier]` (owner = pool program) exists; the buffer's nullifier equals `nullifier`; the pool account is the market's configured pool. Then: escrow balance ≥ ticket amount; funds move to the pot; ticket `Sealed`; `sealed_count += 1`; escrow closed. Tokens sent to an escrow any other way can never seal a ticket.

Late landing (review finding 5): sealing is allowed after `close_ts` only for tickets opened while `Open` (the payment was in flight). Nothing new can be opened after close.

What the chain shows: a ticket commitment and a pot that grows. Not who (the STARK hides the depositor among the allowlisted crowd) and not which side (C hides it).

### Phases

`Open` → (`close_ts`) `Closed` → `resolve` → `Resolved{outcome}` → reveal window until `reveal_end_ts` → `Claimable`.

- `resolve(outcome, falcon_sig)`: verifies an FN-DSA-512 signature by the market's registered resolver key over `sha256("vsm-resolve-v1" ‖ market ‖ outcome)`. Unsigned or wrongly signed: refused.
- `reveal(C, side, salt, payout)`: recomputes C; **requires the ticket `Sealed`** (review finding 2) and `side == outcome`; marks it `Revealed`, increments `winners`. Losers have no reason to reveal and never do.
- `claim(C)` after `reveal_end_ts`: the per-winner share is **fixed once** (`share = pot / winners`, stored on first claim) so earlier claims cannot shrink later ones; pays `share` to `payout`'s token account; once per ticket (`Revealed` → `Claimed`). Rounding dust goes to the treasury.
- Zero winners revealed: pot goes to the treasury (stated in the rules).
- Resolver silent (review finding 5): if not resolved by `resolve_deadline_ts`, any `Sealed` ticket can `refund(C, side, salt, payout)` its ticket amount to `payout`. Revealing a side after a void market costs nothing.

Trust assumptions, stated in the README (review findings 4 and 6):
- The resolver key decides the outcome. It is a named oracle, not trustless. Because bettors are anonymous inside the allowlisted crowd, the program cannot stop the resolver's holder from also betting; that is a trust assumption of every single-oracle market and is said plainly.
- "Not even the admin can see" is a property of the protocol: the secret, side and salt are made and kept on the bettor's own device (the local Vineland node). In the demo all bettors run on one machine, and the README says so.

### Falcon (spike done 2026-12-07: fits in one transaction)

Spike (throwaway, `scratchpad/falcon-spike`, LiteSVM 0.18.3, native program with `fn-dsa-vrfy =0.4.0`, cargo-build-sbf 4.3.0), observed:
- valid FN-DSA-512 verification: cu=620539 and cu=608799 (opt-level z); cu=610518 and cu=598850 (opt-level 3). Needs `SetComputeUnitLimit` (above the 200k default).
- tampered signature and wrong message: both `REJECTED err=InstructionError(1, Custom(1))`.
- sig_len=666, vk_len=897; tx with compute budget + verify, 1 signer, key in an account: tx_bytes=941 of 1232.
- .so 42552 B; no heap; `VerifyingKey512` has no stack-frame warning. `VerifyingKey1024`/`Standard` exceed the 4096 B frame: never use them on chain.

So: the resolver's 897 B key lives in a resolver account written once at market creation; `resolve(outcome, sig)` verifies in the same transaction with room left for the market logic.

Supply chain: `fn-dsa-vrfy 0.4.0` → `fn-dsa-comm 0.4.0` → `rand_core 0.6.4` (+ `cpufeatures`/`libc`, x86 only). Author Thomas Pornin, Unlicense. The crate warns it "MAY fail to be interoperable with the final FN-DSA standard": always say "FN-DSA-512 (Falcon), pre-FIPS 206 implementation", never "FIPS 206 compliant".

### Client and UI

- CLI (Rust, extends `client/` patterns): `market create`, `bet` (side, amount in tickets), `resolve` (signs with Falcon locally), `reveal`, `claim`, `status`.
- Web viewer (static, Vercel, reads devnet over HTTP polling, no websocket): market card with phase, sealed pot, sealed ticket count; after resolution, outcome with link to the Falcon-verified tx, reveals and payouts. "What the chain sees" vs "what only you know" side by side.
- Demo market: Manuel's call (e.g. a team-deadline question).

### Proof of claims (tests)

LiteSVM tests for every refusal: reveal with wrong salt, reveal on losing side, reveal of an unsealed ticket, open after close, double claim, claim before reveal window ends, resolve with bad Falcon signature, seal of an escrow funded by a plain transfer (no proof buffer / no nullifier record), seal with a buffer bound to another escrow, refund before the resolve deadline.

### Demo chain budget (review finding 7)

The committee-free run left 3 deposits and 1 exit in its tree: 2 live notes, under k_min = 3 (lib.rs:265), so nothing settles until new deposits land. Each sealed ticket consumes one note. A 3-bettor demo needs at least 3 new approved deposits plus 3 verified withdrawals at ~213 tx each: plan for at least 30 minutes of devnet time per run, run it before recording. Builder's call: reuse that pool or initialize a fresh pool for the demo.

## Left to the builder

Account layouts, exact ticket amount handling for multi-ticket bets, rent payer for tickets, UI styling (Vineland brand: cream on #050505, gold #f5b83e).

## Failure modes named

1. Falcon verification exceeds CU/heap: fallback path above.
2. Devnet 429 during the ~213-tx verification: pre-place bets, retry with backoff.
3. Anonymity set below k_min at withdraw: need at least 3 notes in the tree; deposit enough before the demo.
4. Timing correlation (deposit then bet minutes later) narrows the crowd. Known limit; say it in the README.
5. Judges read sealed sides as "not a market": answer with the staked-forecast framing and the Google/Ford internal-market precedent.
