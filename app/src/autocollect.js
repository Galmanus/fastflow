// Automatic payout: prepared when the call is made, locked until the round ends.
//
// The browser signs the payout to the player's own token account with the call's Falcon
// key, then timelock-encrypts everything the node needs (side, salt, key, signature) to
// the drand quicknet round at the round's finish. Before that round nobody can open it,
// the node included. After it, the node opens winning calls and pays them. The signature
// names the destination, so the node can collect for you but cannot pay anyone else.
import { falcon } from "./falcon.js";
import { node, practice } from "./node.js";
import { pubkeyHex } from "./market.js";
import { upsert } from "./tickets.js";

export async function armAutoCollect(ticket, key, market, owner) {
  const f = await falcon();
  const { token_account: destination } = await node.destination(owner);
  const sig = f.sign_payout(key.sk, pubkeyHex(market.market), ticket.commitment, pubkeyHex(destination));
  if (practice()) {
    await node.autocollect(ticket.commitment, { market: market.market, practice_side: ticket.side });
  } else {
    const { timelockEncrypt, mainnetClient, roundAt, defaultChainInfo, Buffer } = await import("tlock-js");
    const round = roundAt((market.end_ts ?? market.close_ts) * 1000, defaultChainInfo);
    const payload = {
      v: 1,
      commitment: ticket.commitment,
      market: market.market,
      side: ticket.side === "yes" ? 1 : 0,
      salt: ticket.salt,
      key_hash: ticket.key_hash,
      vk: key.vk,
      destination,
      sig,
    };
    const ciphertext = await timelockEncrypt(round, Buffer.from(JSON.stringify(payload)), mainnetClient());
    await node.autocollect(ticket.commitment, { market: market.market, round, ciphertext });
  }
  // Kept here too, so collecting by hand still works if the node never acts.
  upsert({ commitment: ticket.commitment, owner, destination, payout_sig: sig, auto: "waiting" });
  return { destination };
}
