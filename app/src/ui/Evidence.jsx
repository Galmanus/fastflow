import { copycat, falconFacts } from "../run.js";
import { tx } from "../market.js";

const secs = (ms) => (ms / 1000).toFixed(1);

// The measured copy-bot run: the same bot, the same whale, two markets.
export function CopyBot() {
  const o = copycat.open;
  return (
    <section className="band band--night" id="copy-bots">
      <div className="wrap">
        <h2 className="head">A copy bot was watching.</h2>
        <p className="sub">
          On {copycat.date} we pointed a copy bot at a large bettor on Solana devnet and let it trade. Same bot, same
          bettor, two markets.
        </p>
        <div className="versus">
          <div className="versus__col">
            <h3>Open market</h3>
            <p className="big num">{secs(o.seenMs + o.copyMs)} s</p>
            <p>
              The bot read the bettor's side from the transaction {secs(o.seenMs)} s after it landed and copied it{" "}
              {secs(o.copyMs)} s later, on the same side.
            </p>
            <p className="versus__links">
              <a href={tx(o.whaleTx)} target="_blank" rel="noreferrer">The bet</a>
              <a href={tx(o.copyTx)} target="_blank" rel="noreferrer">The copy</a>
            </p>
          </div>
          <div className="versus__col">
            <h3>Sealed market</h3>
            <p className="big num">Nothing to copy</p>
            <p>
              The bot found {copycat.sealed.whaleTxs} transactions from the bettor's wallet and {copycat.sealed.signals}{" "}
              signals of a side. It did not trade.
            </p>
            <p className="versus__links">
              <a href={tx(copycat.sealed.openTx)} target="_blank" rel="noreferrer">The sealed ticket</a>
              <a href={tx(copycat.sealed.sealTx)} target="_blank" rel="noreferrer">The seal</a>
            </p>
          </div>
        </div>
        <p className="fine">
          One run, not a statistic. What stays visible: the ticket amount, and when a ticket is opened, so a bettor who
          bets alone in a quiet hour is easier to guess.
        </p>
      </div>
    </section>
  );
}

export function PostQuantum() {
  return (
    <section className="band" id="post-quantum">
      <div className="wrap">
        <h2 className="head">Signed with Falcon, end to end.</h2>
        <p className="sub">
          Money in a sealed market moves on two signatures, and both are post-quantum: FN-DSA-512 (Falcon), verified
          by the Solana program itself.
        </p>
        <div className="pair">
          <div>
            <h3>The oracle signs the result.</h3>
            <p>
              Every hour the price comes from CoinGecko and the outcome is signed with the oracle's Falcon key. A
              result without that signature is refused on chain.
            </p>
          </div>
          <div>
            <h3>You sign your payout.</h3>
            <p>
              Your browser makes a Falcon key when you bet. To get paid, it signs the address the money goes to. Anyone
              who copies the signature and swaps the address is refused.
            </p>
          </div>
        </div>
        <dl className="specs">
          <div>
            <dt>Signature</dt>
            <dd className="num">{falconFacts.sigBytes} bytes</dd>
          </div>
          <div>
            <dt>Public key</dt>
            <dd className="num">{falconFacts.vkBytes} bytes</dd>
          </div>
          <div>
            <dt>Payout verified on chain in</dt>
            <dd className="num">{falconFacts.claimCu.toLocaleString("en-US")} compute units</dd>
          </div>
        </dl>
        <p className="fine">
          Pre-FIPS 206 implementation. Sizes and compute measured against the compiled program; redirect attempts are
          refused in its test suite.
        </p>
      </div>
    </section>
  );
}
