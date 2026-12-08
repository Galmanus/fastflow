# fastflow

**An instant prediction exchange: markets that settle in seconds, and every order sealed until they do.** Buy (long) or sell
(short) the next 10 seconds, 1 minute, 5 minutes or 1 hour of SOL, BTC or ETH. Every position is sealed on Solana until its round
settles, so nobody can copy it or trade against it, and the correct side is paid on its own.

Built for the Solana Foundation Perps and Prediction Markets hackathon, on top of the Vineland privacy layer.

- What it is, with the live market in the page: https://vineland-fastflow.vercel.app
- Trade it: https://vineland-fastflow.vercel.app/app (Solana devnet, test dollars, no wallet needed)
- Put it in your own page: https://vineland-fastflow.vercel.app/build
- Program on devnet: [`BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N`](https://explorer.solana.com/address/BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N?cluster=devnet)

## The problem

In a short market on a public chain every trade is a signal the moment it lands. A copy bot mirrors a good trader seconds later, and
whoever trades last reads the pool first.

We measured it. On devnet, 7 Dec 2026, we pointed a copy bot at a large trader in an open market. It read the trader's side from the
transaction 3.9 s after it landed and copied it 3.1 s later
([the trade](https://explorer.solana.com/tx/4UGPefE41oqQvbHtRpdoYv5wf2REent2CZsaEo9Gc1xPTXcdp3on9oHczUFUYyvHjmKjjpzzjKrz8RZjko2zkkEf?cluster=devnet),
[the copy](https://explorer.solana.com/tx/F6raa2UFpK757qGZW7n41PfJdPwex1iH8JbuspxBkEKQRRUTnnWpnM658jmPBu7hAqMDZdR7W9BiAWVFsJmWo1i?cluster=devnet)).
Pointed at a sealed market, the same bot found 0 signals of a side and did not trade. One run, not a statistic: the record is in
`docs/copycat-live-2026-12-07.json`.

Who it is for: people who trade short markets and are tired of being the signal, and the communities, wallets and trading apps that
want to offer a pool their own users can trust.

## What fastflow does

1. **The book locks before the round starts.** There is no last second, so speed is worth nothing.
2. **Every position is sealed.** Solana records a 32-byte commitment and the payment, never the side. The side is locked in time
   with the drand network until the round ends. The operator cannot read it early either.
3. **The pool settles to the correct side, paid on its own.** The trader leaves a time-locked note. After the round a collector opens it,
   reveals the paid position and claims straight to the trader's wallet. There is no claim button, and an expired position is never
   opened.

The page is a small trading screen built around that:

- **A market selector**: SOL, BTC or ETH, by 10 s, 1 min, 5 min or 1 h. A market is opened on Solana when someone asks for it and
  stops being opened when nobody is watching.
- **An order ticket**: type an amount, tap Buy or Sell, and the ticket says what the correct side gets back as the book stands. A position is $100 and one order takes up to ten, so an order is $100 to $1,000. The pool is
  split evenly between the positions on the correct side and nobody can count them in advance, so the ticket shows the honest range, not a price.
- **A sealed book**: every position of the next round as Solana holds it, a seal and what it cost, each one a link to its
  transaction. A side shows only on your own lines, read from your own device.
- **Money on screen the whole way**: while a round runs, a tag on the price says what your positions are worth, net, if it closed now. The result says the net amount and how many of the other positions you beat, and the settled strip carries your P&L.
- **A landing page**: what the exchange is, why orders are sealed and why it runs on Solana, with the live market in a frame
  beside the words. A visitor can trade there, or open the market itself with one button.
- **A drawn guide**: how a market works in four pictures, and what the correct side is paid in three worked cases (4 positions and
  2 correct pay 2.00x; 10 and 2 pay 5.00x; 10 and 8 pay 1.25x), computed from the position's cost.
- **An invite that goes anywhere**: a QR code, WhatsApp, Telegram, X, email, SMS, the phone's own share sheet or the plain link. The
  link names its market (`/app?m=BTC-10`) and opens it on any phone, with no wallet and no sign-up.

One tap is enough to start: the page makes a wallet in the browser and the relayer pays the fees, so a newcomer needs no SOL, no
extension and no sign-up.

## One real round, traded from two browsers

Devnet, 8 Dec 2026, market [`5Y2gzcj7…`](https://explorer.solana.com/address/5Y2gzcj7W7fnnu5ZE5pTf5xpm6gY1KY65xnw8RSP4uCG?cluster=devnet),
"Will BTC/USD be higher at 14:24:10 UTC than at 14:24:00 UTC on Dec 8, 2026?": a 10-second round. Two browsers with fresh wallets
took opposite sides.

| Step | What happened | Transaction |
|---|---|---|
| Maker seeds | One position on each side, sealed | [`5jQsXV8h…`](https://explorer.solana.com/tx/5jQsXV8hHMm4n3M5YmEtE5j7MbqLEVnr6Q1qbpmvvWA8r7qMs4YWoBMdxKQHaAFvehkwqjFCL7yXtHC85ZNwkL69?cluster=devnet) |
| A trader buys (long) | One transaction, side not on chain | [`5VbdgepD…`](https://explorer.solana.com/tx/5VbdgepdB8QU59nf7ixBKcPdqPDT4ufVGR4Hr5xZkfWGC1CsCSATAPuzXiSGJEogUTZ6dP3ZuiaXLiAtx6cK6q4C?cluster=devnet) |
| A trader sells (short) | One transaction, side not on chain | [`NkdfoPS4…`](https://explorer.solana.com/tx/NkdfoPS4gZ2Te5PG1u2DvEy2JAfE3PiR7pFgTK6i3E2Me1UEvNTbiEsvCatgAMb3EuML8vaoU1Y4iBj4GkDVUEC?cluster=devnet) |
| Start | $47,500.01: the close of the one-second candle that opened at the lock second, read 2 s after it | read by the oracle |
| Result | Finish $47,518.53, read 1 s after the end. Closed higher, signed with Falcon and checked by the program | [`4AoQfwSC…`](https://explorer.solana.com/tx/4AoQfwSCPE18fCDRcMAM7kQy3x4Cq3rUnCfF5vVYKkPYXqoE2eYFcLwLPJ7BgSATQSmkLTTiuCrXwQCR3gm8ftvs?cluster=devnet) |
| Reveal | The collector opens the long's note 10 s after the end | [`4PF8rYwY…`](https://explorer.solana.com/tx/4PF8rYwYCwsNDhiK7AXdskPXgi7zKhrquHP3cB3VW5fkUFgEL2tBrGaRKn591Czrhbkm6cdmxrw5V3mfEF4RcPmW?cluster=devnet) |
| Payout | $1.96 to the long's wallet, 2.00x the position, 55 s after the end, with nobody clicking anything | [`3ucYSojt…`](https://explorer.solana.com/tx/3ucYSojtFBd3QoM1J5gAve8jJ4CowS5Ft3AmkvuiDU5EwRW6KasrY39C7Qg5NRtmadBq9NfxjKarpe8DxjgPoyKY?cluster=devnet) |

The short position and the maker's short seed were never opened: on chain they are still two sealed commitments.

## What is new in this hackathon

Everything from commit `d9ce602` (7 Dec 2026) onwards.

| Built during the hackathon | Where |
|---|---|
| The market program: sealed tickets, a sealed position in one transaction (`bet_direct`), results and payouts signed with Falcon and checked on chain, fixed-share claims, sweep, refunds | `programs/vineland-market` |
| Rounds: an oracle that opens a market when it is asked for, seeds one position of its own per side, reads the start and finish prices and signs the result. Four round lengths on three assets, short rounds settled on one-second candles | `client/src/bin/vsm.rs`, `client/src/market.rs` |
| The engine's HTTP API | `client/src/bin/vsm-node.rs` |
| The collector that pays the correct side from time-locked notes | `bot/autocollect.mjs` |
| The trader's Falcon key in the browser | `falcon-wasm` |
| The site: market selector, order ticket, sealed book, one-tap positions, practice mode, the embed and the builders' page | `app/` |
| The copy-bot adversary and its recorded run | `bot/`, `docs/copycat-live-2026-12-07.json` |

What it stands on, built before: the Vineland privacy layer (a shielded pool, a Circle-STARK verifier on Solana and its relayer;
commits of 27 Oct to 2 Nov 2026, described in `VINELAND.md`). The market program can take a position paid through it, which hides the
wallet as well as the side.

## Why Solana

- **A position is one transaction** and the trader holds no SOL. The relayer pays for it: 610,125 lamports, rent and fee together.
  Seven taps measured on 8 Dec 2026 with a browser against the live node took between 2.3 s and 6.1 s from the tap to "sealed".
- **A ten-second market is a real market.** It is created, seeded, locked, settled and paid on chain like any other. That takes
  blocks this fast and fees this small.
- **The program checks a Falcon signature itself.** A payout authorized with FN-DSA-512 costs 620,005 compute units, inside one
  transaction. The signature is 666 bytes and the public key 897.
- **A market is cheap enough to open on demand.** One round costs the exchange 3,050,325 lamports in rent and fees (operator
  1,810,075, relayer 1,240,250, measured on devnet). Markets are opened only while someone is watching them.
- **The whole STARK is checked on chain** when a position is paid through the privacy layer: 213 transactions, 12 minutes in our
  run. That is why short rounds use Falcon alone.

## How a round works

```
C = sha256("vsm-ticket-v2" ‖ market ‖ side ‖ salt ‖ sha256(falcon_public_key))
```

1. A page says which market it is showing (an asset and a round length). While someone is on it, the oracle keeps that market's
   next rounds open: each is created with its lock time `L` and its end time `E`, and seeded with one position on each side. With
   nobody watching, no round is opened.
2. A trader's browser draws a salt, computes `C` and sends only `C` and the paying wallet. The program escrows the stake under `C`.
3. The browser encrypts the payout instructions (side, salt, a Falcon signature over the destination) to the drand round at `E` and
   leaves them with the node. Nobody can open them before `E`.
4. At `L` the market stops taking positions. Longs are paid if the finish is above the start; level settles as lower, and shorts are paid.
   - Rounds under five minutes settle on Binance one-second candles: the start is the close of the candle that opens at second
     `L`, the finish the close of the one that opens at second `E`. A level finish walks forward a second at a time, ten at most.
     A candle counts only if it is read within 30 seconds.
   - Longer rounds settle on CoinGecko: the first price it publishes at or after `L`, and the first at or after `E`, each dated
     within 90 seconds of its moment.
   - If the source gives no such price, nothing stands in for it and the round is called off and refunded.
5. The oracle signs the outcome with its Falcon key. The program verifies that signature before it accepts the result.
6. The collector opens the notes that are now readable, reveals the positions on the correct side and claims each share to its owner. The
   program checks the trader's Falcon signature over the destination, so a copied signature cannot redirect a payout.
7. After the reveal window the leftovers are swept. A market that is never resolved can be refunded by each trader.

## What a position reveals

| | An open market | fastflow |
|---|---|---|
| Which side you took | Public the moment you trade | Hidden until the round ends |
| How the pool is splitting | Public, live | Hidden until the round ends, from the operator too |
| Trading at the last second | Possible | Not possible: the book locks before the start |
| That you took a position | Public | Public: your wallet pays for it |
| A position that expired | Public | Never opened |

The limits, plainly:

- The time lock rests on the drand network: opening a side early would take most of that network acting together.
- After a round ends, the node that pays the correct side can read the side of every position that asked to be paid on its own, the
  expired ones included.
- Only the correct side opens its positions, so a position that never opens was most likely on the other side.
- Position size is fixed per pool: a market reads it from the Vineland pool it names (the note less the fee). Markets opened
  since 8 Dec 2026 name a pool with a $100 note and no fee
  ([`GZH4yfcg…`](https://explorer.solana.com/address/GZH4yfcgYwMmQq7gj1VSixeDmKV8BAQSzGN1EZLjSVsp?cluster=devnet)), so a position
  is $100 and each one is its own transaction. An order of ten ($1,000) sealed in 15.3 s in a one-minute round; the page fills ten
  at most. Free-form sizes need positions of variable size paid pro rata, which is a program change. The measurements further
  down were taken on the first pool, whose position was $0.98.
- A payout is not private. It lands in the token account that paid for the position
  (`app/src/autocollect.js`, `vsm.rs` `destination`), and the claim names the ticket, so the two are linked on chain even though
  the program would pay any account the trader's Falcon key signs for. Shielding winnings means claiming into the Vineland pool
  and withdrawing from its anonymity set later: whole notes need no program change, and it is not built.
- A position cannot be sold before the round ends. It is a sealed parimutuel pool, not an order book: there is no price to sell at
  until the sides open.
- There is one price source per round length and one oracle key. The node, the oracle and the collector run on one machine today.
- Markets are created one at a time. A market nobody was watching took 34 s to accept its first position in one run and 94 s in
  another, and several ten-second markets watched at once fall behind.
- Solflare's extension blocks every transaction from this site ("Scam site detected") and gives no way past it, so the page does
  not offer it. Other Wallet Standard wallets go through the same code path, which we have not run end to end with one. The browser
  wallet is the path we tested.
- The relayer pays for every position. The node caps new wallets at 60 an hour and 12 per address; nothing caps positions from a
  wallet that is already set up.
- The browser wallet's key lives in the browser's storage. Clearing the browser loses it.
- Rent of ticket and market accounts is not reclaimed yet. No audit. Test network, test dollars.

## The engine for other apps

The site is one client of an open HTTP API. `/app?embed=1` renders the round alone for an iframe, and
[`/build`](https://vineland-fastflow.vercel.app/build) shows it running inside another page with the snippet and the routes.
A position reaches the API as a commitment. Its side reaches the API only inside a note that stays locked until the round ends.

Where this goes: any app that wants an instant market for its own users (a wallet, a community, a trading app) asks the engine for
one, and its users' sides stay sealed from each other, from bots and from the app itself.

## Business model

- A fee on each pool: 200 basis points are coded in the program (commit `600297d`). It is not switched on in this devnet deployment.
- The engine for other apps: embeds and API calls, priced by use. Not built yet.

## Run it

```bash
# the program and its tests
cd programs/vineland-market && cargo test

# the client, the node and the oracle
cd client && cargo build --bin vsm --bin vsm-node && cargo test --bin vsm --bin vsm-node

# the stack against devnet (keys and state live in ~/.vineland/devnet/sealed):
# the RPC door, the node, the oracle, the collector and a tunnel
scripts/sealed-stack.sh install     # copies the built engine out of the build tree
scripts/sealed-stack.sh start
scripts/sealed-stack.sh status

# the site
cd app && pnpm install && pnpm dev          # add ?practice=1 to try it without a node
node --test src/market.test.mjs src/landed.test.mjs
```
