// Auto-collect: the payout is prepared at bet time and locked until the hour ends.
//
// The browser signs the payout to the bettor's wallet with the ticket's Falcon key, then
// timelock-encrypts everything the node needs (side, salt, key, signature) to the drand
// quicknet round at the market's close. Before that round nobody can open it, the node
// included. After it, the node reveals and claims for winners. The signature binds the
// destination, so the node can collect for you but cannot pay anyone else.
import { timelockEncrypt, mainnetClient, roundAt, defaultChainInfo, Buffer } from "tlock-js";
import { falcon } from "./falcon.js";
import { node } from "./node.js";
import { pubkeyHex } from "./market.js";
import { upsert } from "./tickets.js";

export async function armAutoCollect(ticket, market, owner) {
  const f = await falcon();
  const { token_account: destination } = await node.destination(owner);
  const sig = f.sign_payout(ticket.sk, pubkeyHex(market.market), ticket.commitment, pubkeyHex(destination));
  const round = roundAt(market.close_ts * 1000, defaultChainInfo);
  const payload = {
    v: 1,
    commitment: ticket.commitment,
    market: market.market,
    side: ticket.side === "yes" ? 1 : 0,
    salt: ticket.salt,
    key_hash: ticket.key_hash,
    vk: ticket.vk,
    destination,
    sig,
  };
  const ciphertext = await timelockEncrypt(round, Buffer.from(JSON.stringify(payload)), mainnetClient());
  await node.autocollect(ticket.commitment, { market: market.market, round, ciphertext });
  // Kept locally too, so the manual Collect still works if the node never acts.
  upsert({ commitment: ticket.commitment, owner, destination, payout_sig: sig, auto: "waiting" });
  return { destination, round };
}
