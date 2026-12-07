# Copycat bot demo (Manuel, 07/12 16:25: "copycat bot ao vivo")

**Goal:** prove the product claim against a live adversary, with a measured number.
A copy-trading bot watches a known whale wallet and copies its side. Against a
transparent on-chain market it copies within seconds. Against the sealed market
the whale's wallet makes zero transactions and every ticket looks the same, so
the bot has nothing to copy.

## Pieces

1. `bot/copycat.mjs` (Node 22, zero deps, reuses `app/src/chain.js` decoding).
   - `--whale <wallet>`: polls `getSignaturesForAddress(whale)` every second.
   - Control: `--yes-pot/--no-pot <token accounts>`. A whale transfer into a pot
     reveals its side; the bot copies with `spl-token transfer` from its own
     wallet and logs detect and copy latency.
   - Sealed: `--market <pk>`: also polls the market's transactions and prints
     what the chain shows for each ticket (signer, accounts, amount,
     commitment), checks every side signal it can, and abstains when none is
     found.
   - At exit (SIGINT or `--for <s>`) it writes a JSON summary: control
     `{whale_bets, copied, same_side, detect_ms, copy_ms}` and sealed
     `{whale_txs, tickets_seen, whale_in_accounts, side_signals, decision}`.
2. Control market: two token accounts of the test dollar (`yes_pot`, `no_pot`,
   owner = operator). Labeled in the README as "transparent parimutuel: the
   side is the destination account". It is a stand-in for any market that
   shows positions on chain, not a claim about a specific product.
3. Whale = member1 (`HtdUBRhC...`), the wallet behind the next unspent note,
   so `vsm bet` spends the whale's own deposit. Bot wallet = new keypair
   `copybot.json` in the state dir, funded by the payer, test dollars minted by
   the operator.
4. Market 3: real question, closes 20:30 BRT, resolved honestly from CoinGecko
   at close.

## Run order

1. Start the bot (control + sealed) in the background.
2. Whale bets YES on the control. Expected: the bot copies YES.
3. Whale bets YES on the sealed market (`vsm bet`, member1 note). Expected:
   whale_txs 0, side_signals 0, decision "abstain".
4. Two more sealed bets (member2 NO, member3 YES) for a crowd with both sides.
5. Stop the bot. Its summary JSON goes into `docs/DEVNET_RUN_SEALED.md`.

## Honest limits (README)

- Timing: if a whale deposits and bets seconds later, timing links the two.
  The demo's deposits are hours old. The mitigation is waiting, not crypto.
- Amount is not hidden: every ticket is one note (980,300), by design.
- k is the pool's crowd (the deposits folded before the bet), not the world.
- 3 sealed bets is not a statistical sample of the bot's accuracy. The claim is
  structural (no field differs by side), shown per ticket, not a percentage.
