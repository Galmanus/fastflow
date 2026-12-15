<p align="center">
  <img src="docs/media/mark.svg" width="64" alt="">
</p>

<h1 align="center">fastflow</h1>

<p align="center"><b>The ten-second market.</b></p>

<p align="center">
  Buy or sell where Bitcoin, Ethereum, Solana or the Solana long tail (BONK, WIF, JUP) closes next.<br>
  Every order sealed on Solana until its round settles. Every result and payout signed post-quantum.
</p>

<p align="center">
  <a href="https://vineland-fastflow.vercel.app"><b>Live</b></a>
  &nbsp;&nbsp;&nbsp;
  <a href="https://vineland-fastflow.vercel.app/app">Trade</a>
  &nbsp;&nbsp;&nbsp;
  <a href="https://vineland-fastflow.vercel.app/build">Build on it</a>
  &nbsp;&nbsp;&nbsp;
  <a href="https://explorer.solana.com/address/BDpEgaKtmgnY6DssheM27BRQU2wi6LyoYhhLt8rVk38N?cluster=devnet">Program</a>
  &nbsp;&nbsp;&nbsp;
  <a href="#video">Video</a>
</p>

<p align="center">
  <img src="docs/media/landing.png" alt="The fastflow landing page with the live market in it" width="880">
</p>

<p align="center"><sub>Solana devnet. Test dollars: free, worth nothing outside the site. Built for the Solana Foundation Perps and Prediction Markets hackathon; the long-tail markets for the CoinGecko Long Tail hackathon.</sub></p>

<br>

**What it is.** An instant prediction exchange: buy (long) or sell (short) the next 10 seconds, 1 minute, 5 minutes or 1 hour of
BTC, ETH or SOL, or the next 5 minutes or hour of a long-tail Solana token (BONK, WIF, JUP) that CoinGecko settles. Each round is a sealed parimutuel pool: nobody can read a side until it settles, so nobody can copy an order or
trade against it, and the correct side is paid on its own. Results and payouts are signed with Falcon (FN-DSA-512) and verified
by the Solana program.

**Zero friction.** No sign-up, nothing to install. The first tap makes a wallet in the browser and funds it with test dollars; the
relayer pays every fee, so a trader never holds SOL. Phantom and Solflare connect too.

**What is new.** Everything from commit `d9ce602` (7 Dec 2026) onwards is hackathon work. It stands on the Vineland privacy layer,
built before ([`VINELAND.md`](VINELAND.md)).

<a id="video"></a>**Video.** [The long-tail demo, refereed by CoinGecko](https://youtu.be/dSHsC5V_fAQ), [the 60-second pitch](https://youtu.be/Ufks2E7GqbM) and [the technical walk-through](https://youtu.be/v6p4KU7ANxk).

## The problem, measured

In a short market on a public chain every trade is a signal the moment it lands. A copy bot mirrors a good trader seconds later, and
whoever trades last reads the pool first.

We measured it. On devnet, 7 Dec 2026, we pointed a copy bot at a large trader in an open market. It read the trader's side from the
transaction 3.9 s after it landed and copied it 3.1 s later
([the trade](https://explorer.solana.com/tx/4UGPefE41oqQvbHtRpdoYv5wf2REent2CZsaEo9Gc1xPTXcdp3on9oHczUFUYyvHjmKjjpzzjKrz8RZjko2zkkEf?cluster=devnet),
[the copy](https://explorer.solana.com/tx/F6raa2UFpK757qGZW7n41PfJdPwex1iH8JbuspxBkEKQRRUTnnWpnM658jmPBu7hAqMDZdR7W9BiAWVFsJmWo1i?cluster=devnet)).
Pointed at a sealed market, the same bot found 0 signals of a side and did not trade. One run, not a statistic: the record is in
[`docs/copycat-live-2026-12-07.json`](docs/copycat-live-2026-12-07.json) and the bot is `bot/copycat.mjs`.

Who it is for: people who trade short markets and are tired of being the signal, and the communities, wallets and trading apps that
want to offer a pool their own users can trust.

## What it does

1. **The book locks before the round starts.** There is no last second, so speed is worth nothing.
2. **Every position is sealed.** Solana records a 32-byte commitment and the payment, never the side. The side is locked in time
   with the drand network until the round ends. The operator cannot read it early either.
3. **The pool settles to the correct side, paid on its own.** The trader leaves a time-locked note. After the round a collector opens it,
   reveals the paid position and claims straight to the trader's wallet. There is no claim button, and an expired position is never
   opened.

What a trader sees:

- **A market selector**: SOL, BTC or ETH, by 10 s, 1 min, 5 min or 1 h. A market is opened on Solana when someone asks for it and
  stops being opened when nobody is watching.
- **An order ticket**: type an amount, tap Buy or Sell, and the ticket says what the correct side gets back as the book stands. A
  position is $100 and one order takes up to ten, so an order is $100 to $1,000. The pool is split evenly between the positions on
  the correct side and nobody can count them in advance, so the ticket shows the honest range, not a price.
- **A sealed book**: every position of the next round as Solana holds it, a seal and what it cost, each one a link to its
  transaction. A side shows only on your own lines, read from your own device.
- **Money on screen the whole way**: while a round runs, a tag on the price says what your positions are worth, net, if it closed
  now. The result says the net amount and how many of the other positions you beat, and the settled strip carries your P&L.
- **A drawn guide**: how a market works in four pictures, and what the correct side is paid in three worked cases (4 positions and
  2 correct pay 2.00x; 10 and 2 pay 5.00x; 10 and 8 pay 1.25x), computed from the position's cost.
- **An invite that goes anywhere**: a QR code, WhatsApp, Telegram, X, email, SMS, the phone's own share sheet or the plain link. The
  link names its market (`/app?m=BTC-10`) and opens it on any phone, with no wallet and no sign-up.
- **One tap to start**: the page makes a wallet in the browser at the first tap and the relayer pays the fees, so a newcomer needs
  no SOL, no extension and no sign-up.

![The market: a live BTC round, the order ticket and the sealed book](docs/media/market.png)

## One real round, on chain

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

This round ran on the first pool, whose position was $0.98, which is why 2.00x the position is $1.96. Markets opened since
8 Dec 2026 use a $100 position (see the limits below).

## How a round works

A position reaches Solana as a commitment:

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

The life of one order:

```mermaid
sequenceDiagram
    participant B as Browser
    participant N as Relayer node
    participant P as Solana program
    participant D as drand
    participant O as Oracle
    participant C as Collector

    B->>N: Shows a market, an asset and a round length
    O->>P: Create the round with its times L and E
    O->>P: Seed one sealed position on each side
    Note over B: Draw a salt and compute C
    B->>N: C and the paying wallet
    N->>P: One transaction, stake escrowed under C
    B->>N: Payout note, time-locked to the drand round at E
    Note over P: At L the round stops taking positions
    Note over O: Read the start price at L and the finish price at E
    O->>P: Outcome signed with Falcon
    P->>P: Verify the oracle signature
    D->>C: The round at E is out, notes can be opened
    N->>C: Notes left by traders
    C->>P: Reveal the positions on the correct side
    C->>P: Claim each share for its owner
    P->>P: Verify the trader Falcon signature over the destination
    P->>B: Share paid to the trader wallet
    Note over P: After the reveal window the leftovers are swept
```

## How Coingecko API is used

CoinGecko is the referee: it decides who is paid in every round of five minutes or longer, and it is the only price source of the
long-tail markets. All calls are server side, in the oracle (`client/src/bin/vsm.rs`), with the Pro key sent as a header.

| Endpoint | What it does in fastflow | Code |
|---|---|---|
| `/simple/price?ids=…&precision=full&include_last_updated_at=true` | Settles a round: the start is the first price CoinGecko publishes at or after the lock `L`, the finish the first at or after the end `E`, each dated by `last_updated_at` within 90 s of its moment. Polled every tick for all six assets in one call. | `spot()`, `usd_observations()` |
| `/simple/price?ids=…&precision=2` | The live price on the market page and `vsm price`. | `usd_prices()` |
| `/coins/{id}/market_chart/range` | Price history: dates a missed lock from the five-minute history grid, and fills the chart. | `history_points()` |

**The long tail, and why it needs CoinGecko.** BONK, WIF and JUP are Solana tokens with active markets but prices too small or too
thin for exchange candles. On 15 Dec 2026 Binance's one-second BONKUSDT candle read `0.00000180`, eight decimals and the same in
every candle, while CoinGecko gave `1.7988561342407282e-06` with the time it last updated it. A round on BONK settled on candles
would tie almost every time. So long-tail tokens run only the rounds CoinGecko settles (5 minutes and 1 hour), the oracle never
reads candles for them, and if CoinGecko has no price for a moment nothing stands in: the round is called off and refunded.

**Attribution.** Every market page names the source of the round on screen, "Price data by CoinGecko" linked to the CoinGecko API.

![The first BONK round, 15 Dec 2026: started at $0.0000017990 and closed lower, both prices from CoinGecko](docs/media/bonk-closed.jpg)

The first long-tail round settled on devnet on 15 Dec 2026: BONK/USD from 16:55:05 to 17:00:05 UTC, start
`1.7989520611013557e-6` and finish `1.7857964134549976e-6` from CoinGecko Pro, closed lower, result signed in transaction
`5kaHvLjVMCBLifaf3p3agVddxih7Dt4dEHMT6edh4ekQfeNrfcJa4rsGr4FxCykcbtMraiKB16ddh2sxH8GpJyeF` (market
`GMWJxE2t1fJFuwPL9nii113T234XV4MS4eNwiQMz7taK`).

## How Solana is used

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

## Built during the hackathon

Everything from commit `d9ce602` (7 Dec 2026) onwards. `git log d9ce602^..HEAD` shows exactly the hackathon work.

| Built during the hackathon | Where |
|---|---|
| The market program: sealed tickets, a sealed position in one transaction, results and payouts signed with Falcon and checked on chain, fixed-share claims, sweep, refunds | `programs/vineland-market` |
| Rounds: an oracle that opens a market when it is asked for, seeds one position of its own per side, reads the start and finish prices and signs the result. Four round lengths on three assets, short rounds settled on one-second candles | `client/src/bin/vsm.rs`, `client/src/market.rs` |
| The engine's HTTP API | `client/src/bin/vsm-node.rs` |
| The collector that pays the correct side from time-locked notes | `bot/autocollect.mjs` |
| The trader's Falcon key in the browser | `falcon-wasm` |
| The site: market selector, order ticket, sealed book, one-tap positions, practice mode, the embed and the builders' page | `app/` |
| The copy-bot adversary and its recorded run | `bot/`, `docs/copycat-live-2026-12-07.json` |
| The long tail (15 Dec, CoinGecko Long Tail hackathon): BONK, WIF and JUP markets settled on CoinGecko only, and the CoinGecko attribution on the market page | `client/src/bin/vsm.rs`, `app/src/market.js` |

What it stands on, built before: the Vineland privacy layer (a shielded pool, a Circle-STARK verifier on Solana and its relayer;
commits of 27 Oct to 2 Nov 2026, described in [`VINELAND.md`](VINELAND.md)). The market program can take a position paid through
it, which hides the wallet as well as the side.

The program source also carries a fee on each pool, 200 basis points (commit `600297d`). It is not switched on in this devnet
deployment.

## What a position reveals

| | An open market | fastflow |
|---|---|---|
| Which side you took | Public the moment you trade | Hidden until the round ends |
| How the pool is splitting | Public, live | Hidden until the round ends, from the operator too |
| Trading at the last second | Possible | Not possible: the book locks before the start |
| That you took a position | Public | Public: your wallet pays for it |
| A position that expired | Public | Never opened |

## Threat model

What fastflow protects, from whom, and where it stops. Written on 8 Dec 2026 from the code and the review below; it is not an audit.

**What is worth protecting**

| Asset | Why it matters |
|---|---|
| The side of an open position | The whole product: a side read before the round ends can be copied or traded against |
| The pool of a round | Every position's stake, held by the program until the correct side is paid |
| The result of a round | Decides who is paid |
| A payout's destination | Where the money goes once the side opens |
| The trader's keys | The browser wallet's key and the Falcon key that signs payouts |

**Who might attack, and what stops them**

| Adversary | Goal | What stops it | Status |
|---|---|---|---|
| Copy bot or front-runner reading the chain | Learn a side and copy or fade it | Solana holds only `C = sha256(... side ... salt ...)`; the salt never leaves the browser before the round ends | Holds |
| The operator, reading its own node | Learn sides before the end | The payout note is time-locked to the drand round at `E`; the node stores ciphertext it cannot open | Holds, if drand is not colluding |
| Last-second trader | Trade once the outcome is visible | The book locks at `L`, before the start price is read; `bet_direct` checks the lock on chain | Holds on the site's path; `seal_ticket` lacks the check (see below) |
| Forged or replayed result | Settle a round the wrong way | The program verifies the oracle's Falcon signature over market and outcome; the market address binds authority and id | Holds, with one oracle key |
| Redirected payout | Claim a winner's share to another account | The program verifies the trader's Falcon signature over market, commitment and destination | Holds |
| Double claim, overdrawn pool | Take more than a share | Claims mark the ticket; shares are bounded by the pot | Holds |
| Caller spending another wallet's test dollars | Open orders paid by someone else | The order route takes the paying wallet by address | **Open**: orders must be signed by the paying wallet before real money |
| Caller replacing a payout note | Make a winner miss the reveal window | Nothing yet: the node accepts a new note for a ticket while it waits | **Open**: needs a per-ticket secret, written once |
| Request flood | Drain the relayer's SOL or delay the oracle | New wallet setups are capped per hour and per client IP | **Partly open**: no cap per route |
| Phishing link naming another node | Make the page sign through a hostile server | The public site ignores a node address in the link | Fixed 8 Dec 2026 |

**Trust it still rests on**

- One oracle key and one price source per round length (Binance one-second candles under five minutes, CoinGecko above).
- The drand network for the time lock.
- One machine running the node, the oracle and the collector.
- After a round ends the collector can read the side of every position that asked to be paid on its own, expired ones included.
- A payout lands in the account that paid for the position, so payouts are not private.

## Security

Two read-only code reviews on 8 Dec 2026, not an audit. They produced two lists.

**Checked and sound**

- In the program (`programs/vineland-market/src/lib.rs`):
  - A payout signature binds the market, the commitment and the destination, so a copied signature cannot redirect a payout.
  - A position cannot be claimed twice or before the result.
  - A result signature binds the market and the outcome, and the market address includes its authority and id, so a result cannot
    be replayed on another market.
  - Shares cannot overdraw the pool.
  - The pool account, ticket, mint and trader key of every instruction are pinned.
- In the node: request fields are validated as base58, hex or integers and passed as arguments (no shell), bodies are capped at
  24 KiB, and it only forwards setup transactions it issued itself.
- In the page: no HTML sinks, the message handler checks its origin, and the public site no longer accepts a node address from a
  link.
- Signed messages: the result and payout messages are domain-separated (different tags and lengths, different keys) and their
  byte layouts match between the client, the browser's Falcon module and the program. Refund, reveal, claim and sweep run in
  disjoint time windows, and a paid ticket cannot be refunded. The browser's keys and salts come from `crypto.getRandomValues`.

**Known and not fixed yet**

This is a devnet relayer holding test dollars. Each item is on the list before real money.

1. The order route identifies the paying wallet by address only, so orders must be signed by that wallet before this holds anything
   of value.
2. The automatic-payout note for a position can be replaced by another caller while it waits.
3. `seal_ticket` in the program does not check the lock time. The path is reachable only by allowlisted pool depositors; the
   one-transaction path used by the site does check it.
4. The relayer's fee spending is rate-limited per wallet setup but not capped per route.
5. Keys of the browser wallet live in the browser's local storage.
6. The oracle does not record the outcome it signed before sending it. If a resolve transaction is slow to land and the price
   moves, the next tick can sign the other outcome, and the first signed transaction stays valid. Rounds settled on one-second
   candles read the same candle every time; the fix is to persist the first decision and only ever resend it.
7. The page signs a payout to the token account the node names for the wallet. It should derive the wallet's associated token
   account itself and refuse any other answer.
8. `sweep` waits until every revealed winner has claimed, with no deadline, so one winner who never claims keeps the leftovers
   locked. It needs a claim grace period.
9. Hourly rounds read a CoinGecko spot price without checking its timestamp. Short rounds use dated one-second candles.
10. Anyone who sees a commitment in flight can open a ticket at its address first, so `bet_direct` fails and the trader retries
    with a new salt. Nothing is lost.
11. One Falcon key per device: reveals write the same key hash on chain, which links that device's wins across markets.

The limits below belong here too: one oracle key, one price source per round length, the node, the oracle and the collector on one
machine, and payouts that are not private.

## Limits, stated plainly

- The time lock rests on the drand network: opening a side early would take most of that network acting together.
- After a round ends, the node that pays the correct side can read the side of every position that asked to be paid on its own, the
  expired ones included.
- Only the correct side opens its positions, so a position that never opens was most likely on the other side.
- Position size is fixed per pool: a market reads it from the Vineland pool it names (the note less the fee). Markets opened
  since 8 Dec 2026 name a pool with a $100 note and no fee
  ([`GZH4yfcg…`](https://explorer.solana.com/address/GZH4yfcgYwMmQq7gj1VSixeDmKV8BAQSzGN1EZLjSVsp?cluster=devnet)), so a position
  is $100 and each one is its own transaction. An order of ten ($1,000) sealed in 15.3 s in a one-minute round; the page fills ten
  at most. Free-form sizes need positions of variable size paid pro rata, which is a program change. Every other measurement in
  this README was taken on the first pool, whose position was $0.98.
- A payout is not private. It lands in the token account that paid for the position
  (`app/src/autocollect.js`, `vsm.rs` `destination`), and the claim names the ticket, so the two are linked on chain even though
  the program would pay any account the trader's Falcon key signs for. Shielding winnings means claiming into the Vineland pool
  and withdrawing from its anonymity set later: whole notes need no program change, and it is not built.
- A position cannot be sold before the round ends. It is a sealed parimutuel pool, not an order book: there is no price to sell at
  until the sides open.
- There is one price source per round length and one oracle key. The node, the oracle and the collector run on one machine today.
- Markets are created one at a time. A market nobody was watching took 34 s to accept its first position in one run and 94 s in
  another, and several ten-second markets watched at once fall behind.
- Wallets: the browser wallet, Phantom, Solflare or any other Wallet Standard wallet. On a phone the page opens itself inside
  the Phantom or Solflare app (each wallet's documented browse link). The own-wallet path (connect, the one approval, a sealed
  position, settlement) was run end to end on the live site with a Wallet Standard wallet driven by a script, not yet with the
  real Phantom or Solflare apps. Solflare's extension was seen on 8 Dec 2026 refusing to sign for this site ("Scam site
  detected") because it had not reviewed the address yet; the page says so when it happens.
- The relayer pays for every position. The node caps new wallets at 60 an hour and 12 per address; nothing caps positions from a
  wallet that is already set up.
- The browser wallet's key lives in the browser's storage. Clearing the browser loses it.
- Rent of ticket and market accounts is not reclaimed yet. No audit. Test network, test dollars.

## Run it

Each block starts from the repository root.

The program and its tests. The tests load the compiled program, so it is built first:

```bash
cd programs/vineland-market && cargo-build-sbf && cargo test
```

The engine: the CLI and oracle (`vsm`), the node (`vsm-node`) and their tests:

```bash
cd client && cargo build --bin vsm --bin vsm-node && cargo test --bin vsm --bin vsm-node
```

The site. `pnpm wasm` compiles the trader's Falcon key for the browser and needs `wasm-pack`; its output is not in the repo, so it
runs before the first `pnpm dev` or `pnpm build`:

```bash
cd app && pnpm install && pnpm wasm
pnpm dev      # add ?practice=1 to the market's address to try it without a node
pnpm build    # vite build: the landing page, the market and the builders' page, into app/dist
```

The JS unit tests:

```bash
node --test app/src/market.test.mjs app/src/landed.test.mjs
```

The whole stack against devnet (the RPC door, the node, the oracle, the collector and a tunnel):

```bash
(cd bot && pnpm install)
scripts/sealed-stack.sh install     # copies the built engine out of the build tree
scripts/sealed-stack.sh start
scripts/sealed-stack.sh status
scripts/sealed-stack.sh stop
```

The engine expects its keys and state under `~/.vineland/devnet/sealed`. None of that is in the repo, so building and testing work
from a fresh clone, and running the stack needs devnet state of your own. `start` also needs `cloudflared` (the script looks in
`~/.vineland/bin/cloudflared`, or takes `CLOUDFLARED=/path/to/cloudflared`), and unless it is run with `REPUBLISH=0` it starts a
watcher that redeploys the site's node address to the Vercel project linked on that machine.

## Repository map

| Path | What it holds |
|---|---|
| `programs/` | `vineland-market`, the market program and its tests. `vineland-pool` and `vineland-groth16` are the pool and a Groth16 verifier of the privacy layer, built before |
| `client/` | The engine, in Rust: `vsm` (the CLI and the rounds oracle), `vsm-node` (the HTTP API and relayer) and `market.rs`, beside the privacy layer's client, relayer and CLI |
| `bot/` | The collector (`autocollect.mjs`), the copy-bot adversary (`copycat.mjs`) and the keep-alive RPC door the stack runs behind (`rpc-proxy.mjs`) |
| `falcon-wasm/` | The trader's Falcon (FN-DSA-512) key for the browser: key generation, the commitment and the payout signature |
| `app/` | The site: the landing page, the market and the builders' page |
| `dashboard/` | The dashboard of the privacy layer, built before |
| `docs/` | The recorded copy-bot run, the design specs and plans of this build, the brand mark, and the privacy layer's run records and deck |
| `scripts/` | `sealed-stack.sh` runs the whole stack on one machine. `local_validator.sh` runs the privacy layer's demo on a local validator |

[`VINELAND.md`](VINELAND.md) describes the privacy layer underneath.

## License

MIT. See [`LICENSE`](LICENSE).
