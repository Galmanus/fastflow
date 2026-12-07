# Auto-collect: winnings arrive on their own

Goal: a winner never has to come back. Today Collect needs two visits: reveal before
`reveal_end`, then claim after it (app/src/ui/YourBets.jsx:42-57).

## Mechanism

At bet time, when a wallet is connected, the browser already holds everything a payout needs:
side, salt, key_hash, the Falcon key. It asks the node for the wallet's token account, signs the
payout to it (`sign_payout`, binds market + commitment + destination), and timelock-encrypts the
bundle to the drand quicknet round at the market's `close_ts` (tlock-js 0.9.0). Before that round
nobody can open it, the node included. After it, a collector on the node decrypts, and if the
ticket won, reveals within the window and claims after `reveal_end`.

The node cannot redirect money: the payout signature binds the destination, and the program
checks it. Worst case the collector does nothing and the bettor collects by hand as today (the
secrets stay in the browser).

## Trust, stated on the site

- Before the hour ends: drand's threshold (League of Entropy) would have to collude to open early.
- After the hour ends: the node can read the side of every auto-collect ticket, losers included.
  The collector never writes a decrypted payload to disk.

## Contract

Plaintext (UTF-8 JSON) encrypted with `timelockEncrypt(round, Buffer, quicknetClient)`:

    {"v":1,"commitment":hex64,"market":b58,"side":0|1,"salt":hex,"key_hash":hex,
     "vk":hex,"destination":b58,"sig":hex}

Round: `roundAt(close_ts * 1000, quicknet chain info)`.

Node (client/src/bin/vsm-node.rs):

    POST /api/tickets/:c/autocollect  {market, round, ciphertext} -> {ok:true}
         c = 64 hex, ticket c exists on market, ciphertext <= 16 KiB and armored age,
         round integer. Writes autocollect/<c>.json {market, round, ciphertext, created}.
    GET  /api/tickets/:c/autocollect  -> {state, reveal_tx?, claim_tx?, error?}
         state: none | waiting | revealed | paid | lost | failed  (from <c>.status.json)

Collector (bot/autocollect.mjs, tlock-js 0.9.0 pinned in bot/package.json): every 5 s, for each
waiting entry whose market is resolved: decrypt, check payload.commitment == c and market matches,
compare side to outcome. Winner: POST reveal to the local node before reveal_end, then claim after
reveal_end. Loser: state lost. Writes only <c>.status.json.

## App

- tlock-js 0.9.0 in app/.
- BetSheet: after the bet is sealed, if a wallet is connected: destination, sign, encrypt, POST.
  Ticket gains `auto: "waiting"`.
- Sheet and YourBets say "Winnings arrive on their own" with the time; without a wallet, a
  "Connect Solflare to get paid automatically" prompt; the manual Collect stays.
- Hidden section: one row on what auto-collect lets the node see after the hour.

## Verify

- Unit: encrypt in node, decrypt with the real quicknet after the round (a round ~6 s ahead).
- Node: curl POST/GET on a test port; bad commitment, oversize, wrong market -> 400/404.
- End to end on devnet: a fast bet with auto-collect on the next market that resolves; watch
  reveal_tx and claim_tx land without opening the page.
