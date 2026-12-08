// Did a pick reach the chain? Asked when the request that placed it failed without the
// node saying why: the request may have arrived all the same.

/** What the node answers for a ticket that exists on chain. A ticket that does not is `state: "none"`. */
export const landed = (t) => !!t?.state && t.state !== "none";

/**
 * Asks `ask()` for the ticket up to `tries` times, `gap` ms apart, since a pick that was
 * sent lands within seconds. "yes" as soon as it is there; "no" when the node answered and
 * it never was; "unknown" when the node never answered, which is not a no.
 */
export async function untilLanded(ask, { tries = 6, gap = 2000, sleep = (ms) => new Promise((r) => setTimeout(r, ms)) } = {}) {
  let answered = false;
  for (let i = 0; i < tries; i++) {
    if (i) await sleep(gap);
    try {
      if (landed(await ask())) return "yes";
      answered = true;
    } catch {}
  }
  return answered ? "no" : "unknown";
}
