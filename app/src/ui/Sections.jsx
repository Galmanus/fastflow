import { copycat, falconFacts, sealRun } from "../run.js";
import { tx } from "../market.js";

const secs = (ms) => (ms / 1000).toFixed(1);

// What a pick shows the world, next to an open prediction market.
const ROWS = [
  ["Which side you took", "Public the moment you bet", "Hidden until the round ends"],
  ["How the pot is splitting", "Public, live, for anyone to read", "Hidden until the round ends, from us too"],
  ["Betting at the last second", "Possible, and bots are the fastest", "Not possible. Picks close before the round starts"],
  ["That you made a pick", "Public", "Public. Your wallet pays for it"],
  ["A pick that lost", "Public", "Never opened"],
];

export default function Sections({ asset, length }) {
  const o = copycat.open;
  return (
    <>
      <section className="sheet__part" id="how">
        <h2>How a round works</h2>
        <ol className="steps">
          <li>
            <h3>Pick before it starts</h3>
            <p>Pick Up or Down for the next round. Picks close the moment the round starts, so being fast is worth nothing.</p>
          </li>
          <li>
            <h3>Your pick is sealed</h3>
            <p>Solana records that you made a pick, not which side you took. Your side is locked in time until the round ends.</p>
          </li>
          <li>
            <h3>The round plays</h3>
            <p>
              It runs for {length}. Up wins if {asset} finishes above where it started. Level counts as Down.
            </p>
          </li>
          <li>
            <h3>The winners split the pot</h3>
            <p>At the finish the winning picks open and share the pot. Your share lands in your wallet on its own.</p>
          </li>
        </ol>
        <p className="fine">
          The start and the finish are the first prices CoinGecko publishes after each moment, so nobody knows them in advance. The house
          puts one pick on each side of every round, so there is always a prize to win.
        </p>
      </section>

      <section className="sheet__part" id="bots">
        <h2>Built so a bot has nothing to work with</h2>
        <p className="lede">
          In an open five-minute market a bot can copy a good player the second they bet, or wait for the last second, read which side
          has more money and jump in. Here there is no last second, and nothing to read.
        </p>
        <div className="versus">
          <div className="versus__col versus__col--open">
            <h3>An open market</h3>
            <p className="versus__big">{secs(o.seenMs + o.copyMs)} s</p>
            <p>
              On {copycat.date} we pointed a copy bot at a large player on Solana's test network. It read the player's side from the
              transaction {secs(o.seenMs)} s after it landed and copied it {secs(o.copyMs)} s later.
            </p>
            <p className="links">
              <a href={tx(o.whaleTx)} target="_blank" rel="noreferrer">
                The bet
              </a>
              <a href={tx(o.copyTx)} target="_blank" rel="noreferrer">
                The copy
              </a>
            </p>
          </div>
          <div className="versus__col versus__col--sealed">
            <h3>A sealed market</h3>
            <p className="versus__big">Nothing to copy</p>
            <p>
              The same bot, the same player, the same day. It found {copycat.sealed.signals} signals of a side and did not trade.
            </p>
            <p className="links">
              <a href={tx(copycat.sealed.openTx)} target="_blank" rel="noreferrer">
                The sealed pick
              </a>
              <a href={tx(copycat.sealed.sealTx)} target="_blank" rel="noreferrer">
                The seal
              </a>
            </p>
          </div>
        </div>
        <p className="fine">One run, not a statistic.</p>
      </section>

      <section className="sheet__part" id="visible">
        <h2>What your pick shows the world</h2>
        <table className="shows">
          <thead>
            <tr>
              <th scope="col">
                <span className="sr-only">What</span>
              </th>
              <th scope="col">An open market</th>
              <th scope="col">Sealed</th>
            </tr>
          </thead>
          <tbody>
            {ROWS.map(([what, open, sealed]) => (
              <tr key={what}>
                <th scope="row">{what}</th>
                <td>{open}</td>
                <td className="shows__us">{sealed}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="fine">
          The limits, plainly. Your side is locked with the drand network's public clock: opening it early would take most of that
          network working together. Once a round ends, the node that pays you can read the side of every pick set to be paid on its
          own, the losing ones included. And since only winners open their picks, a pick that never opens was most likely a loser.
        </p>
      </section>

      <section className="sheet__part" id="hood">
        <h2>Under the hood</h2>
        <div className="pair">
          <div>
            <h3>The result is signed</h3>
            <p>
              When a round ends the oracle signs Up or Down with its Falcon key, a post-quantum signature the Solana program checks
              itself. A result without that signature is refused.
            </p>
          </div>
          <div>
            <h3>Your payout is yours</h3>
            <p>
              Your browser holds a Falcon key of its own and signs the account your winnings go to. Anyone who copies that signature
              and swaps the account is refused.
            </p>
          </div>
          <div>
            <h3>A pick is one transaction</h3>
            <p>
              One tap sends one transaction, and the relayer pays its fee. You need no SOL, and after the first pick there is no wallet
              window to approve.
            </p>
          </div>
        </div>
        <dl className="specs">
          <div>
            <dt>Falcon signature</dt>
            <dd>{falconFacts.sigBytes} bytes</dd>
          </div>
          <div>
            <dt>Falcon public key</dt>
            <dd>{falconFacts.vkBytes} bytes</dd>
          </div>
          <div>
            <dt>A payout, checked on chain</dt>
            <dd>{falconFacts.claimCu.toLocaleString("en-US")} compute units</dd>
          </div>
        </dl>
        <p className="fine">
          Built during this hackathon: the market program with sealed picks, Falcon-signed results and payouts; rounds that lock before
          they start; payouts that are locked in time and arrive on their own; one-tap play with a wallet made in the browser or with
          Solflare; and this page. The program also takes picks paid through the Vineland privacy layer, which hides the wallet as
          well; checking that proof took {Math.round(sealRun.secs / 60)} minutes in our run, so short rounds do not use it. Falcon here
          is FN-DSA-512, implemented ahead of the final FIPS 206 standard.
        </p>
      </section>
    </>
  );
}
