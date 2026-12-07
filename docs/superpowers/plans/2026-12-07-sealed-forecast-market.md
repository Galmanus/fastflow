# Sealed Forecast Market Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A prediction market on Solana devnet where bettor and side stay sealed until a Falcon-signed resolution; bets are paid in through Vineland's STARK-verified withdrawal.

**Architecture:** A new Anchor program `vineland-market` composes with the deployed, unchanged Vineland pool: a bet is a pool withdrawal whose proof-bound recipient is a market escrow derived from the ticket commitment; `seal_ticket` checks the verifier buffer and the pool's nullifier record before moving funds to the pot. Resolution verifies FN-DSA-512 on chain. A Rust CLI drives it; a static page on Vercel shows the market.

**Tech Stack:** Rust, anchor-lang =1.1.2, anchor-spl =1.1.2, fn-dsa-vrfy =0.4.0 (program), fn-dsa =0.4.0 (host), solana-sha256-hasher 3, LiteSVM 0.6 (tests, same as the pool), vineland-client (existing crate), static HTML + vanilla JS for the viewer.

**Spec:** `docs/superpowers/specs/2026-12-07-sealed-forecast-market-design.md`

## Global Constraints

- Deadline: the hackathon page says "Tuesday 8 December, 4:00pm ET". Cut order if late (Manuel, 07/12: "VAMOS INVESTIR PESADAMENTE NA UX, DEVE SER NO PADRÃO DE DESIGN DA APPLE"): (1) program with Falcon + refusal tests, (2) devnet run with tx links, (3) the app UX (Task 7), (4) video + README. The UX track runs in parallel from the start against the `status --json` fixture, so it is never what gets cut.
- Do not modify `programs/vineland-pool` or the verifier; nothing already on devnet is redeployed.
- Work in a new worktree `~/projects/vineland-sealed`, branch `feat/sealed-market` from `feat/committee-free` HEAD `e2c8ea6`. The `vineland-sol-cf` worktree has uncommitted work: never touch it.
- Commits authored `Manuel Guilherme <m.galmanus@gmail.com>`, no Claude co-author line. Nothing is pushed.
- Copy rules: "privacy layer", never "a pool"; hides WHO and WHICH SIDE, not HOW MUCH; never "anonymous", "mixer", "FIPS 206 compliant" (say "FN-DSA-512 (Falcon), pre-FIPS 206 implementation"); devnet stated everywhere; no number in README/video that no run produced.
- FN-DSA-512 only on chain (`VerifyingKey512`); 1024/Standard exceed the 4096 B SBF stack frame (spike).
- Pool facts: pool program `3W1FD5Q1ELFzVAoJUasSj3aZGmgs4zrRdgfZZV1K5VXi`, verifier `8vPHUTH27WXYNvNoaBTJGWWceNSVrNXHZSTYkaywkcYo`; note 1_000_000, fee 197 bps, so ticket amount 980_300; k_min 3.
- Keys never in the repo: market program keypair at `~/.config/solana/vineland/market-keypair.json`; resolver Falcon key at `~/.vineland/devnet/resolver-fndsa512.key`.
- Devnet RPC: HTTP polling only (no websocket); on 429 back off and resend the same signed bytes.

## Review Focus

1. A third party resubmits someone's `reveal` with the same preimage: the ticket still records the original `payout` (it is inside C), so the copier gains nothing. Test in Task 4.
2. `claim` given a token account that is not `payout`'s account for the pool mint: refused. Test in Task 4.
3. Pot not divisible by winners: every winner gets the same `share`, dust goes to the treasury, and `share * winners + dust == pot`. Test in Task 4.
4. A ticket opened while `Open` whose payment lands after `resolve`: `seal_ticket` refuses (pot is frozen), and `refund_unsealed` returns the escrow balance to `payout`. Test in Task 4.
5. A market resolved with zero sealed tickets, or zero winners revealed: no division by zero; `sweep` sends the whole pot to the treasury. Test in Task 4.

---

## Shared definitions (used by every task)

```
TICKET_DOMAIN  = b"vsm-ticket-v1"
RESOLVE_DOMAIN = b"vsm-resolve-v1"
commitment C   = sha256(TICKET_DOMAIN ‖ market(32) ‖ side(1: 0=NO,1=YES) ‖ salt(32) ‖ payout(32))
resolve digest = sha256(RESOLVE_DOMAIN ‖ market(32) ‖ outcome(1: 0=NO,1=YES))
PDAs (program = market program):
  market   [b"market", authority, market_id.to_le_bytes() (u64)]
  pot      [b"pot", market]                 token account, authority = market
  ticket   [b"ticket", market, C]           Ticket state
  escrow   [b"escrow", market, C]           token account, authority = market
  resolver [b"resolver", authority]         ResolverKey (897 B FN-DSA-512 vk)
Pool PDA read by seal: nullifier [b"nullifier", pool, nullifier] under the POOL program id.
Phases (u8): 0 Open, 1 Resolved, 2 Swept. "Closed" = Open && now >= close_ts (derived, not stored).
Ticket state (u8): 0 Pending, 1 Sealed, 2 Revealed, 3 Claimed, 4 Refunded.
```

`MarketError` declaration order (Anchor numbers from 6000; tests use these constants):
`AfterClose`(6000), `BeforeClose`, `AlreadyResolved`, `NotResolved`, `BadSignature`, `KeyNotLocked`, `KeyLocked`, `WrongResolver`, `ProofNotVerified`, `ProofMismatch`, `NoNullifierRecord`, `Underfunded`, `TicketNotPending`, `TicketNotSealed`, `CommitmentMismatch`, `LosingSide`, `RevealWindowOpen`, `RevealWindowClosed`, `NotRevealed`, `WrongPayoutAccount`, `DeadlineNotPassed`, `BadOutcome`(6021).

---

### Task 1: Worktree, program skeleton, markets and tickets

**Files:**
- Create: `programs/vineland-market/{Cargo.toml,Xargo.toml?,src/lib.rs,src/state.rs,src/error.rs}`
- Create: `programs/vineland-market/tests/market.rs` (LiteSVM harness + tests)
- Copy in: the spec and this plan (already under `docs/superpowers/`)

**Interfaces:**
- Produces: `create_market(ctx, market_id: u64, question_hash: [u8;32], close_ts: i64, resolve_deadline_ts: i64, reveal_window_secs: i64, ticket_amount: u64)`; `open_ticket(ctx, commitment: [u8;32])`; account structs `Market { authority, pool, mint, treasury, resolver, market_id, question_hash, close_ts, resolve_deadline_ts, reveal_window_secs, ticket_amount, phase, outcome, sealed_count: u32, winners: u32, pot: u64, share: u64, resolved_ts: i64, bump, pot_bump }`, `Ticket { market, commitment, state, payout: Pubkey (zero until reveal/refund), bump, escrow_bump }`. Test helpers in `tests/market.rs`: `fn setup() -> Ctx`, `fn create_market(&mut Ctx, close_in: i64) -> Pubkey`, `fn commitment(market, side, salt, payout) -> [u8;32]`, `fn warp(&mut Ctx, unix_ts: i64)`, `fn expect_err(res, code: u32)`.

- [ ] **Step 1:** Create the worktree (outside the sandbox): `git -C ~/projects/vineland-sol-cf worktree add ~/projects/vineland-sealed -b feat/sealed-market e2c8ea6`; copy `docs/superpowers/` from `vineland-sol-cf` into it. Expected: `git -C ~/projects/vineland-sealed status --short` shows only `docs/superpowers/`.
- [ ] **Step 2:** Generate the program keypair at `~/.config/solana/vineland/market-keypair.json` (`solana-keygen new --no-bip39-passphrase -o …`; refuse if the file exists). Put its pubkey in `declare_id!`.
- [ ] **Step 3: Write failing tests:** `create_market_stores_config` (all fields read back; `phase == 0`; pot token account exists with authority = market PDA); `create_market_requires_locked_resolver_key` → `KeyNotLocked` (resolver account created by Task 2 helpers; until Task 2 lands, test against an unlocked fake ResolverKey account written with `set_account`); `open_ticket_while_open` (Ticket `Pending`, escrow token account exists, authority = market PDA, mint = pool mint); `open_ticket_after_close` → `AfterClose`; `open_ticket_twice` → Anchor `AccountAlreadyInUse`-class failure (assert `InstructionError` at the open ix, any code).
- [ ] **Step 4:** Run `cargo-build-sbf && cargo test` in `programs/vineland-market`. Expected: compile errors / FAIL.
- [ ] **Step 5: Implement** the accounts, errors (exact order above), `create_market`, `open_ticket`. `create_market` copies `pool`, `mint`, `treasury` from passed accounts (mint must be the pool's mint: read the pool account's mint field via its Anchor layout or pass and trust the authority; authority's call, document it). Clock via `Clock::get()`.
- [ ] **Step 6:** `cargo-build-sbf && cargo test`. Expected: all Task 1 tests PASS.
- [ ] **Step 7:** Commit `feat(market): program skeleton, markets and sealed ticket escrows`.

### Task 2: Falcon resolver key and resolve

**Files:**
- Modify: `programs/vineland-market/src/lib.rs`, `Cargo.toml` (add `fn-dsa-vrfy = "=0.4.0"`; dev-dep `fn-dsa = "=0.4.0"`)
- Test: `programs/vineland-market/tests/market.rs`
- Reference: `/tmp/claude-1000/-home-galmanus/81e913c4-1caa-4059-968d-d390bfe5bf0c/scratchpad/falcon-spike` (verify call, key decode, compute-budget handling)

**Interfaces:**
- Produces: `init_resolver_key(ctx)` (creates `ResolverKey { authority, len: u16, locked: bool, vk: [u8; 897], bump }`); `write_resolver_key(ctx, offset: u16, chunk: Vec<u8>)` (refused if locked → `KeyLocked`); `lock_resolver_key(ctx)` (decodes the vk with `VerifyingKey512`; refuses a malformed key with `BadSignature`); `resolve(ctx, outcome: u8, sig: Vec<u8>)`. Test helper `fn falcon_keypair() -> (sk_bytes, vk_bytes)` and `fn sign_resolve(sk, market, outcome) -> Vec<u8>`.

- [ ] **Step 1: Write failing tests:** `resolve_with_valid_falcon_signature` (phase → 1, outcome stored, `resolved_ts` set; also print CU, expect < 1_400_000); `resolve_bad_signature` (1 bit flipped) → `BadSignature`; `resolve_wrong_outcome_signed` (sig over YES, submit NO) → `BadSignature`; `resolve_before_close` → `BeforeClose`; `resolve_twice` → `AlreadyResolved`; `resolve_outcome_out_of_range` (2) → `BadOutcome`; `resolve_with_other_resolver_account` → `WrongResolver`; `write_after_lock` → `KeyLocked`.
- [ ] **Step 2:** Run; expected FAIL.
- [ ] **Step 3: Implement.** `resolve` requires `SetComputeUnitLimit` in the tx (client side, 1_400_000); digest per Shared definitions; verify the 32-byte digest as the message with the same domain/hash-id choice the spike used. No signer required on `resolve`: the Falcon signature is the authorization.
- [ ] **Step 4:** Run; expected PASS. Record the measured CU in the test output.
- [ ] **Step 5:** Commit `feat(market): FN-DSA-512 resolver key and Falcon-verified resolution`.

### Task 3: seal_ticket gated by the Vineland proof

**Files:**
- Modify: `programs/vineland-market/src/lib.rs`
- Test: `programs/vineland-market/tests/market.rs`

**Interfaces:**
- Consumes: Market, Ticket from Task 1.
- Produces: `seal_ticket(ctx, nullifier: [u8;32])` with accounts `market (mut)`, `ticket (mut)`, `escrow (mut)`, `pot (mut)`, `proof` (unchecked, `owner = VERIFIER_ID`), `nullifier_record` (unchecked, `owner = POOL_ID`, address = pool-program PDA `[b"nullifier", market.pool, nullifier]`), `mint`, `token_program`, `payer (signer, receives escrow rent)`. Constants `POOL_ID`, `VERIFIER_ID`, buffer offsets `B_FINALIZED=40, B_NULLIFIER=73, B_RECIPIENT=153, B_VERSION=185, B_KIND=186, B_PROOFS=2432`, `FINAL_SETTLEABLE=1`, `KIND_CROWD_BOUND=0x83` (copied from `programs/vineland-pool/src/lib.rs:78-91`). Test helpers `fn write_buffer(&mut Ctx, recipient: Pubkey, nullifier: [u8;32], finalized: u8) -> Pubkey` and `fn write_nullifier_record(&mut Ctx, pool, nullifier)` (9 bytes: Anchor discriminator of `NullifierRecord` + bump, owner POOL_ID) and `fn fund(&mut Ctx, token_acct, amount)`.

- [ ] **Step 1: Write failing tests:** `seal_with_proof_and_record` (pot += 980_300, `sealed_count == 1`, ticket `Sealed`, escrow closed); `seal_plain_transfer_no_buffer` (buffer account not owned by verifier) → `ProofNotVerified`; `seal_buffer_not_finalized` → `ProofNotVerified`; `seal_buffer_bound_to_other_escrow` → `ProofMismatch`; `seal_buffer_nullifier_mismatch` → `ProofMismatch`; `seal_without_nullifier_record` → `NoNullifierRecord`; `seal_underfunded` (980_299) → `Underfunded`; `seal_twice` → `TicketNotPending`; `seal_after_close_for_ticket_opened_while_open` → OK; `seal_after_resolve` → `AlreadyResolved`.
- [ ] **Step 2:** Run; expected FAIL.
- [ ] **Step 3: Implement.** Transfer exactly `ticket_amount` to the pot with the market PDA as signer; any excess in the escrow goes to the treasury before closing (keeps `pot` == pot token balance).
- [ ] **Step 4:** Run; expected PASS.
- [ ] **Step 5:** Commit `feat(market): seal tickets only with a verified, recipient-bound Vineland withdrawal`.

### Task 4: reveal, claim, sweep, refunds

**Files:**
- Modify: `programs/vineland-market/src/lib.rs`
- Test: `programs/vineland-market/tests/market.rs`

**Interfaces:**
- Produces: `reveal(ctx, side: u8, salt: [u8;32], payout: Pubkey)` (ticket PDA derived from the recomputed C); `claim(ctx)` (accounts include `payout_token` with constraint `token::mint = market.mint, token::authority = ticket.payout` else `WrongPayoutAccount`); `sweep(ctx)` (after reveal window, if `winners == 0` or after all claims: pot remainder → treasury, phase 2); `refund(ctx, side, salt, payout)` (resolver silent: `now > resolve_deadline_ts && phase == 0`, ticket `Sealed` → pays `ticket_amount` to payout's token account, state `Refunded`); `refund_unsealed(ctx, side, salt, payout)` (ticket `Pending`, market resolved or past deadline → escrow balance to payout's token account, state `Refunded`).

- [ ] **Step 1: Write failing tests:** `reveal_winner` (state `Revealed`, `winners += 1`, payout stored); `reveal_wrong_salt` → `CommitmentMismatch` (no ticket at that PDA: assert failure at the reveal ix with `AccountNotInitialized` 3012, since the PDA is derived from C); `reveal_losing_side` → `LosingSide`; `reveal_unsealed` → `TicketNotSealed`; `reveal_before_resolve` → `NotResolved`; `reveal_after_window` → `RevealWindowClosed`; `reveal_copied_by_third_party_pays_original` (Review Focus 1); `claim_before_window_end` → `RevealWindowOpen`; `claim_pays_share_once` (second claim → `NotRevealed`); `claim_to_wrong_token_account` → `WrongPayoutAccount` (Review Focus 2); `three_winners_uneven_pot` (pot 980_300 × 4 tickets, 3 winners: each gets 1_307_066, dust 2 to treasury; assert `share*3 + dust == pot`) (Review Focus 3); `seal_after_resolve_then_refund_unsealed` (Review Focus 4); `zero_tickets_and_zero_winners_sweep` (Review Focus 5); `refund_before_deadline` → `DeadlineNotPassed`; `refund_after_deadline_pays_ticket_amount`.
- [ ] **Step 2:** Run; expected FAIL.
- [ ] **Step 3: Implement.** `share` computed and stored on the first `claim` (`pot / winners`); dust sent to treasury at `sweep`.
- [ ] **Step 4:** `cargo-build-sbf && cargo test`; expected: every test in the file PASS. Record the count.
- [ ] **Step 5:** Commit `feat(market): reveal, fixed-share claims, sweep and refunds`.

### Task 5: client module and `vsm` CLI

**Files:**
- Create: `client/src/market.rs` (PDAs, ix builders, `commitment()`, `resolve_digest()`, `TicketSecret {market, side, salt, payout, payout_keypair_path}` saved as JSON under `~/.vineland/devnet/tickets/<C hex>.json`)
- Create: `client/src/bin/vsm.rs`
- Modify: `client/src/lib.rs` (`pub mod market;`), `client/Cargo.toml` (`fn-dsa = "=0.4.0"`)
- Test: `client/tests/market_vectors.rs`

**Interfaces:**
- Consumes: Task 1-4 instruction names/accounts; existing `prove_withdraw_bound(note, tree, index, recipient)`, `staged_withdraw_txs(verifier, authority, buffer, b)`, `v2::withdraw_ix(pool, mint, treasury, buffer, recipient, relayer, nullifier)`, `v2::Rpc`, the note store used by `src/bin/devnet_committee_free.rs`.
- Produces: `vsm resolver-keygen | resolver-register | create --question <text> --close-in <mins> | bet --market <pk> --side yes|no | resolve --market <pk> --outcome yes|no | reveal --ticket <C> | claim --ticket <C> | sweep --market <pk> | status --market <pk> [--json]`. `bet` = open_ticket → prove bound to escrow → staged verify → `withdraw_ix` + `seal_ticket` in the same tx when it fits, else consecutive txs → close buffer.

- [ ] **Step 1: Write failing test** `commitment_vector`: a fixed (market, side, salt, payout) gives the same 32 bytes as the program test helper (hard-code the hex produced by Task 1's `commitment` helper into both tests).
- [ ] **Step 2:** Run `cargo test --test market_vectors`; expected FAIL.
- [ ] **Step 3: Implement** `market.rs` and `vsm`. Retry policy per Global Constraints.
- [ ] **Step 4:** Run the vector test; expected PASS. Run `cargo run --bin vsm -- status --help`; expected usage text.
- [ ] **Step 5:** Commit `feat(client): sealed market module and vsm CLI`.

### Task 6: devnet deploy and full run

**Files:**
- Create: `docs/DEVNET_RUN_SEALED.md` (same table format as `docs/DEVNET_RUN_COMMITTEE_FREE.md`)

- [ ] **Step 1:** Deploy `vineland-market` to devnet with the keypair from Task 1 (`solana program deploy --program-id ~/.config/solana/vineland/market-keypair.json target/deploy/vineland_market.so -u devnet --with-compute-unit-price 50000`; on "max retries exceeded" resume from the buffer). Expected: `solana program show <id> -u devnet` prints the program.
- [ ] **Step 2:** Pool: initialize a fresh demo pool (operator = `~/.vineland/devnet/operator.json`) or reuse one; approve and deposit at least 4 notes so k_min 3 holds after spends; fold leaves.
- [ ] **Step 3:** Register resolver key; `vsm create` with Manuel's question and a short close (e.g. 60 min); 3+ `vsm bet` (at least 2 YES, 1 NO); expected: `vsm status` shows `sealed_count` = bets, pot = bets × 980_300, no side visible.
- [ ] **Step 4:** After close: `vsm resolve`; winners `vsm reveal`; after the window `vsm claim`; `vsm sweep`. Also capture the refusals live: claim twice, resolve with a tampered signature, reveal on the losing side.
- [ ] **Step 5:** Write `docs/DEVNET_RUN_SEALED.md` with every signature linked to explorer (`?cluster=devnet`) and the observed balances. Commit `docs: sealed market devnet run`.

### Task 7: the app (Apple-grade UX), parallel track

Manuel's bar: "PRECISA SER O MELHOR PROJETO", Apple design standard. Load `frontend-design:frontend-design` before writing UI.

**Design system (decided here, the implementer does not re-litigate):**
- Apple HIG principles: clarity, deference (content first, chrome recedes), depth (layered translucent materials). Large titles, generous whitespace, one primary action per screen, nothing decorative that carries no meaning.
- Type: `-apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter", system-ui, sans-serif` (renders SF on Apple devices; Inter self-hosted via @fontsource as fallback, no CDN). Tabular numerals for money and counts.
- Color: dark appearance by default, near-black `#050505` base, elevated surfaces with `backdrop-filter: blur(20px) saturate(180%)` over `rgba(28,28,30,0.72)`; text cream `#efe8dd`; one accent, Vineland gold `#f5b83e`, for the primary action and the "sealed" state only. YES/NO never color-coded green/red before resolution (a color would leak the idea of sides being visible).
- Motion: spring easing (`cubic-bezier(0.32, 0.72, 0, 1)`), 200-350 ms, respects `prefers-reduced-motion`. The seal animation (ticket folding into the pot) is the signature moment.
- Mobile-first, 44 px minimum touch targets, safe-area insets; looks native on the Seeker and on an iPhone screen recording.

**Screens:**
1. Market: large-title question, close countdown, sealed pot (big tabular number), sealed tickets count, "What the chain sees" vs "What only you know".
2. Bet sheet (bottom sheet): YES / NO segmented control, ticket count stepper, payout wallet shown as "fresh address, never linked to you", one gold button "Seal my bet".
3. Sealing: the ~10 min STARK verification turned into the hero experience: a progress ring driven by the real count of verification transactions landed (out of the expected total), each landing pulses; copy says "Solana is verifying a post-quantum proof that you are in the crowd. Nobody learns which member you are." Leaving the page does not lose progress (state in the node).
4. Resolved: outcome with "Signed with FN-DSA-512 (Falcon), verified on chain" and the tx link; Reveal button only for winning tickets; losers see "Your ticket stays sealed forever."
5. Claim: payout landing to the fresh address, explorer link.
6. Public read-only mode (no node): screens 1 and 4 only, for the Vercel deployment.

**Files:**
- Create: `app/` (Vite + React, same toolchain as `dashboard/`): `app/src/screens/{Market,BetSheet,Sealing,Resolved,Claim}.jsx`, `app/src/api.js`, `app/src/chain.js` (read-only devnet decode, HTTP polling), `app/src/fixtures/status.json`
- Modify: `client/src/bin/vineland-node.rs` in the NEW worktree: endpoints `GET /api/market/:pk` (= `vsm status --json`), `POST /api/market/:pk/bet {side, tickets}` → job id, `GET /api/jobs/:id` → `{stage: "opening"|"proving"|"verifying"|"sealing"|"done"|"failed", landed: u32, total: u32, error?}`, `POST /api/tickets/:c/reveal`, `POST /api/tickets/:c/claim`.

**Interfaces:**
- `status --json` / `GET /api/market/:pk` shape (fixture and real must match):
  `{market, question, phase: "open"|"closed"|"resolved"|"swept", close_ts, resolve_deadline_ts, reveal_end_ts, ticket_amount, pot, sealed_count, outcome: null|"yes"|"no", resolve_sig: null|string, winners, share, my_tickets: [{commitment, side, state: "pending"|"sealed"|"revealed"|"claimed"|"refunded", payout, claim_sig: null|string}]}` (`my_tickets` only from the local node, never in public mode).

- [ ] **Step 1 (starts immediately, before Task 1 finishes):** build all screens against `fixtures/status.json` with a fake job stream; verify with headless Chrome screenshots at 393x852 (iPhone) and 1440x900, both reviewed by Manuel in his browser.
- [ ] **Step 2 (after Task 5):** node endpoints; job stage/landed counts come from the real staged-verification loop.
- [ ] **Step 3 (after Task 6):** run the full flow in the browser against devnet; numbers on screen equal `vsm status --json`.
- [ ] **Step 4:** deploy public mode as Vercel project `vineland-sealed` (`pnpm dlx vercel@68.7.0 deploy --yes`), curl the alias for 200. Commit `feat(app): sealed market app`.

### Task 8: README, video script, submission

**Files:**
- Create: `programs/vineland-market/README.md` (or top-level `SEALED.md`)

- [ ] **Step 1:** README sections: one-line ("Bet without showing who you are or which side you took, until the market resolves."), the judge sentence, how it works (diagram in text), what is new in this hackathon vs existing Vineland components, trust assumptions (spec), honesty guards, devnet links, measured numbers only (test count, CU of resolve, 213-tx verification), how to run.
- [ ] **Step 2:** 3-minute video script: problem (copycat bots, cited) → sealed bet live → what the chain sees → Falcon resolution → winners paid to fresh addresses, losers never revealed → refusals → Manuel's NASA Space Apps global nominee line in his exact words.
- [ ] **Step 3:** Fresh-eyes review of the whole branch (one reviewer subagent) against spec + this plan; fix findings.
- [ ] **Step 4:** Manuel publishes the repo (his call: public repo or new repo) and submits on hackathons.solana.com.
