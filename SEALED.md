# Sealed

**Instant up-or-down markets where nobody can read your side before the round ends.**

Built for the Solana Foundation Perps and Prediction Markets hackathon, on top of the Vineland privacy layer.

- Play it: https://vineland-sealed.vercel.app (Solana devnet, play money, no wallet needed)
- Put it in your own page: https://vineland-sealed.vercel.app/build.html
- Program on devnet: [`BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N`](https://explorer.solana.com/address/BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N?cluster=devnet)

## The problem

In a short market on a public chain every bet is a signal the moment it lands. A copy bot mirrors a good player seconds later, and
whoever bets last reads the pool first.

We measured it. On devnet, 7 Dec 2026, we pointed a copy bot at a large player in an open market. It read the player's side from the
transaction 3.9 s after it landed and copied it 3.1 s later
([the bet](https://explorer.solana.com/tx/4UGPefE41oqQvbHtRpdoYv5wf2REent2CZsaEo9Gc1xPTXcdp3on9oHczUFUYyvHjmKjjpzzjKrz8RZjko2zkkEf?cluster=devnet),
[the copy](https://explorer.solana.com/tx/F6raa2UFpK757qGZW7n41PfJdPwex1iH8JbuspxBkEKQRRUTnnWpnM658jmPBu7hAqMDZdR7W9BiAWVFsJmWo1i?cluster=devnet)).
Pointed at a sealed market, the same bot found 0 signals of a side and did not trade. One run, not a statistic: the record is in
`docs/copycat-live-2026-12-07.json`.

Who it is for: people who play short markets and are tired of being the signal, and the communities, wallets and trading apps that
want to offer a pool their own users can trust.

## What Sealed does

1. **Picks close before the round starts.** There is no last second, so speed is worth nothing.
2. **Every pick is sealed.** Solana records a 32-byte commitment and the payment, never the side. The side is locked in time with the
   drand network until the round ends. The operator cannot read it early either.
3. **Winners split the pot and are paid on their own.** The player leaves a time-locked note. After the round a collector opens it,
   reveals the winning pick and claims straight to the player's wallet. There is no claim button, and a losing pick is never opened.

One tap is enough to play: the page makes a wallet in the browser and the relayer pays the fees, so a newcomer needs no SOL, no
extension and no sign-up. Solflare and Phantom work too.

## One real round, played from the public site

Devnet, 8 Dec 2026 (UTC), market [`8h82Zms1…`](https://explorer.solana.com/address/8h82Zms1X1xZefL6C6AVHWr7PTqpPbchYfFsd7GjAgAf?cluster=devnet),
"Will SOL/USD be higher at 02:35 UTC than at 02:30 UTC". Two browsers with fresh play wallets picked opposite sides.

| Step | What happened | Transaction |
|---|---|---|
| House seeds | One pick on each side, sealed | [`671FsNUL…`](https://explorer.solana.com/tx/671FsNULEZZmrfZUNkC4yH9pFhEyo4Pgt9yS3fQtAkmpRS1mPH4vyA3WzwJNwug3tRyC5mDVEVzRypfKTCH1jtss?cluster=devnet) |
| Player picks Up | One transaction, side not on chain | [`4jaczdQ4…`](https://explorer.solana.com/tx/4jaczdQ4Loxa4rEf1LeAJ7pfQLhHFx9wFDxzoxFVH7t3AJPMwcPMW8pECGAQcPCdnbZJKSb83Xo1yJWzZbfTDWhg?cluster=devnet) |
| Player picks Down | One transaction, side not on chain | [`A6r1W7b6…`](https://explorer.solana.com/tx/A6r1W7b64aGjXkcJhTMufFrzta8JbuLQLVPA4U7LmtFR8uzcsiwNMU4eEAfcW88782hNWm3kamXG5YV1metQLGB?cluster=devnet) |
| Start | First price at or after the lock: $59.5114, published 13 s after it | read by the oracle |
| Result | Finish $59.6403, published 18 s after the end. Up, signed with Falcon and checked by the program | [`3R4Jy6Lr…`](https://explorer.solana.com/tx/3R4Jy6LrRtNo2zc7MHkgmKVxUQJ7KMtVeBT752MRSaCTxT6nk2vDsdGNHEF4oQetRRCWNx3JmWRPBrNHEYeg1ToV?cluster=devnet) |
| Reveal | The collector opens the winner's note 5 s after the result | [`78C4cfEw…`](https://explorer.solana.com/tx/78C4cfEw2rD9EF2UEPv7qqYS5fqsuhNJXfs6N9y1UBBzFEcknwuhhhWPXGX4ndAqVMXqKamrxHRiLcUtEcRk2EU?cluster=devnet) |
| Payout | $1.96 to the winner's wallet, 2.00x the pick, with nobody clicking anything | [`3QWh7imk…`](https://explorer.solana.com/tx/3QWh7imk9SJV1rtvEShU5U6BPrQZbLWATPV3iSiysuRDTnj1NXqXJjkf9gqcmmCrXbUa9QKfkuTLVN5zs1UdR2Tf?cluster=devnet) |

The Down pick and the house's Down seed were never opened: on chain they are still two sealed commitments.

## What is new in this hackathon

Everything from commit `d9ce602` (7 Dec 2026) onwards.

| Built during the hackathon | Where |
|---|---|
| The market program: sealed tickets, a sealed pick in one transaction (`bet_direct`), results and payouts signed with Falcon and checked on chain, fixed-share claims, sweep, refunds | `programs/vineland-market` |
| Rounds: an oracle that opens a market, seeds one house pick per side, reads the start and finish prices and signs the result | `client/src/bin/vsm.rs`, `client/src/market.rs` |
| The engine's HTTP API | `client/src/bin/vsm-node.rs` |
| The collector that pays winners from time-locked notes | `bot/autocollect.mjs` |
| The player's Falcon key in the browser | `falcon-wasm` |
| The site: one-tap play, practice mode, the embed and the builders' page | `app/` |
| The copy-bot adversary and its recorded run | `bot/`, `docs/copycat-live-2026-12-07.json` |

What it stands on, built before: the Vineland privacy layer (a shielded pool, a Circle-STARK verifier on Solana and its relayer;
commits of 27 Oct to 2 Nov 2026, described in `README.md`). The market program can take a pick paid through it, which hides the
wallet as well as the side.

## Why Solana

- **A pick is one transaction** and the player holds no SOL. The relayer pays for it: 610,125 lamports, rent and fee together.
  From the public site a pick took 2.6 s from the tap to "sealed" (6.1 s for a first pick, which also sets the wallet up),
  measured with a browser on 8 Dec 2026.
- **The program checks a Falcon signature itself.** A payout authorized with FN-DSA-512 costs 620,005 compute units, inside one
  transaction. The signature is 666 bytes and the public key 897.
- **A market is cheap enough to open every few minutes.** One round costs the house 3,050,325 lamports in rent and fees (operator
  1,810,075, relayer 1,240,250, measured on devnet). Rounds are opened only while someone is on the page.
- **The whole STARK is checked on chain** when a pick is paid through the privacy layer: 213 transactions, 12 minutes in our run.
  That is why short rounds use Falcon alone.

## How a round works

```
C = sha256("vsm-ticket-v2" ‖ market ‖ side ‖ salt ‖ sha256(falcon_public_key))
```

1. While someone is playing, the oracle keeps the next rounds open. Each is a market created with its lock time `L` and its end
   time `E` two minutes later, seeded with one pick on each side. The next round locks a minute after the one before it ends,
   so a player sees a result and still has time to pick again. With nobody on the page, no round is opened.
2. A player's browser draws a salt, computes `C` and sends only `C` and the paying wallet. The program escrows the stake under `C`.
3. The browser encrypts the payout instructions (side, salt, a Falcon signature over the destination) to the drand round at `E` and
   leaves them with the node. Nobody can open them before `E`.
4. At `L` the market stops taking picks. The start price is the first price the source publishes at or after `L`; the finish price is
   the first at or after `E`. Up wins if the finish is above the start; level counts as Down. Each of the two must be dated within
   90 seconds of its moment. If the source gives no such price, nothing stands in for it and the round is called off.
5. The oracle signs the outcome with its Falcon key. The program verifies that signature before it accepts the result.
6. The collector opens the notes that are now readable, reveals the winning picks and claims each share to its owner. The program
   checks the player's Falcon signature over the destination, so a copied signature cannot redirect a payout.
7. After the reveal window the leftovers are swept. A market that is never resolved can be refunded by each player.

## What a pick reveals

| | An open market | Sealed |
|---|---|---|
| Which side you took | Public the moment you bet | Hidden until the round ends |
| How the pot is splitting | Public, live | Hidden until the round ends, from the operator too |
| Betting at the last second | Possible | Not possible: picks close before the start |
| That you made a pick | Public | Public: your wallet pays for it |
| A pick that lost | Public | Never opened |

The limits, plainly:

- The time lock rests on the drand network: opening a side early would take most of that network acting together.
- After a round ends, the node that pays the winners can read the side of every pick that asked to be paid on its own, the losing
  ones included.
- Only winners open their picks, so a pick that never opens was most likely a loser.
- There is one price source (CoinGecko) and one oracle key. The node, the oracle and the collector run on one machine today.
- The relayer pays for every pick. The node caps new wallets at 60 an hour and 5 per address; nothing caps picks from a wallet
  that is already set up.
- The play wallet's key lives in the browser's storage. Clearing the browser loses it.
- Rent of ticket and market accounts is not reclaimed yet. No audit. Test network, play money.

## The engine for other apps

The site is one client of an open HTTP API. `?embed=1` renders the round alone for an iframe, and
[`/build.html`](https://vineland-sealed.vercel.app/build.html) shows it running inside another page with the snippet and the routes.
The API is only ever sent a commitment, never a side.

## Business model

- A fee on each pot: 200 basis points are coded in the program (commit `600297d`). It is not switched on in this devnet deployment.
- The engine for other apps: embeds and API calls, priced by use. Not built yet.

## Run it

```bash
# the program and its tests
cd programs/vineland-market && cargo test

# the client, the node and the oracle
cd client && cargo build --bin vsm --bin vsm-node && cargo test --bin vsm --bin vsm-node

# the stack against devnet (keys and state live in ~/.vineland/devnet/sealed)
./target/debug/vsm-node --bind 127.0.0.1:8799 --setups-per-hour 60 --setups-per-client 5
./target/debug/vsm oracle --round 120 --reveal 40 --assets SOL --seed 1 --on-demand 60 --warmup 60 --gap 60 --tick 8
(cd ../bot && node autocollect.mjs)

# the site
cd app && pnpm install && pnpm dev          # add ?practice=1 to play without a node
```
