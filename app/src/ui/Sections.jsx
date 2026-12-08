import { copycat, falconFacts, sealRun } from "../run.js";
import { tx } from "../market.js";

const secs = (ms) => (ms / 1000).toFixed(1);

// What a position shows the world, next to an open prediction market.
const ROWS = [
  ["Which side you took", "Public the moment you trade", "Hidden until the round ends"],
  ["How the pool is splitting", "Public, live, for anyone to read", "Hidden until the round ends, from us too"],
  ["Trading at the last second", "Possible, and bots are the fastest", "Not possible. The book locks before the round starts"],
  ["That you took a position", "Public", "Public. Your wallet pays for it"],
  ["A position that lost", "Public", "Never opened"],
];

const NEW = [
  "The market program: sealed positions, results and payouts signed with Falcon and checked on chain",
  "Rounds that lock before they start, so speed is worth nothing",
  "Markets on SOL, BTC and ETH, from 10 seconds to 1 hour, each opened on Solana when someone asks for it",
  "A sealed book and an order ticket that shows the honest payout range instead of a price",
  "Payouts locked in time that arrive on their own, with no claim button",
  "One-tap positions from a wallet made in the browser, with no sign-up",
  "The engine as a service: an open API and a round any site can embed",
  "This page, the copy-bot run and every number on it",
];

export default function Sections({ asset, length }) {
  const o = copycat.open;
  const mins = Math.round(sealRun.secs / 60);
  return (
    <>
      <section className="sheet__part" id="how">
        <h2>How a round works</h2>
        <ol className="steps">
          <li>
            <h3>Take a side before it starts</h3>
            <p>Take Up or Down on the next round. The book locks the moment the round starts, so being fast is worth nothing.</p>
          </li>
          <li>
            <h3>Your position is sealed</h3>
            <p>Solana records that you took a position, not which side. Your side is locked in time until the round ends.</p>
          </li>
          <li>
            <h3>The round runs</h3>
            <p>
              It runs for {length}. Up wins if {asset} finishes above where it started. Level counts as Down.
            </p>
          </li>
          <li>
            <h3>The winners split the pool</h3>
            <p>At the finish the winning positions open and share the pool. Your share lands in your wallet on its own.</p>
          </li>
        </ol>
        <p className="fine">
          A round under five minutes starts and finishes on Binance one-second candles: the price of the second it locks and of the
          second it ends. A longer round uses the first prices CoinGecko publishes after each moment. Nobody knows either in advance. The house
          seeds one position on each side of every round, so there is always a pool to win.
        </p>
      </section>

      <section className="sheet__part" id="bots">
        <h2>Built so a bot has nothing to work with</h2>
        <p className="lede">
          In an open short market a bot can copy a good trader the second they trade, or wait for the last second, read which side
          has more money and jump in. Here there is no last second, and nothing to read.
        </p>
        <div className="versus">
          <div className="versus__col versus__col--open">
            <h3>An open market</h3>
            <p className="versus__big">{secs(o.seenMs + o.copyMs)} s</p>
            <p>
              On {copycat.date} we pointed a copy bot at a large trader on Solana's test network. It read the trader's side from the
              transaction {secs(o.seenMs)} s after it landed and copied it {secs(o.copyMs)} s later.
            </p>
            <p className="links">
              <a href={tx(o.whaleTx)} target="_blank" rel="noreferrer">
                The open trade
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
              The same bot, the same trader, the same day. It found {copycat.sealed.signals} signals of a side and did not trade.
            </p>
            <p className="links">
              <a href={tx(copycat.sealed.openTx)} target="_blank" rel="noreferrer">
                The sealed position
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
        <h2>What your position shows the world</h2>
        <table className="shows">
          <thead>
            <tr>
              <th scope="col">
                <span className="sr-only">What</span>
              </th>
              <th scope="col">An open market</th>
              <th scope="col">Fast Flow</th>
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
          network working together. Once a round ends, the node that pays you can read the side of every position set to be paid on its
          own, the losing ones included. And since only winners open their positions, a position that never opens was most likely a loser.
        </p>
      </section>

      <section className="sheet__part" id="engine">
        <h2>The engine behind it: a market any app can run</h2>
        <p className="lede">
          This page is one screen on top of an open engine. A community site, a wallet or a trading app can run the same rounds for
          its own users, and every position, result and payout still settles on Solana.
        </p>
        <div className="pair pair--cards">
          <div>
            <h3>Embed it</h3>
            <p>One line of HTML puts a live round inside another page. Its visitors trade without leaving it.</p>
          </div>
          <div>
            <h3>Call it</h3>
            <p>The engine answers over HTTP: list the rounds, place a sealed position, read the result. It is sent a seal, never a side.</p>
          </div>
          <div>
            <h3>Check it</h3>
            <p>Nothing rests on our word. Each position, each result and each payout is a Solana transaction anyone can open.</p>
          </div>
        </div>
        <p className="engine__go">
          <a className="go" href="/build.html">
            See a round running inside another page
          </a>
        </p>
      </section>

      <section className="sheet__part" id="hood">
        <h2>What keeps it sealed: Falcon and STARK</h2>
        <div className="pair pair--cards">
          <div>
            <h3>Falcon signs</h3>
            <p>
              A signature built to hold against quantum computers. The oracle signs every result with it, your browser signs where
              your winnings go, and the Solana program checks both itself. Every position uses it.
            </p>
          </div>
          <div>
            <h3>STARK proves</h3>
            <p>
              A proof that a position was paid for, without showing which wallet paid. Solana checks the whole proof itself, across{" "}
              {falconFacts.verifyTxs} transactions. A position sealed this way took {mins} minutes in our run, so it is for markets that
              stay open longer than a short round.
            </p>
          </div>
          <div>
            <h3>A position is one transaction</h3>
            <p>
              One tap sends one transaction, and the relayer pays its fee. You need no SOL, and after the first position there is no wallet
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
          <div>
            <dt>A STARK, checked on chain</dt>
            <dd>{falconFacts.verifyTxs} transactions</dd>
          </div>
        </dl>
        <p className="fine">Falcon here is FN-DSA-512, implemented ahead of the final FIPS 206 standard.</p>
      </section>

      <section className="sheet__part" id="new">
        <h2>Built during this hackathon</h2>
        <ul className="built">
          {NEW.map((x) => (
            <li key={x}>{x}</li>
          ))}
        </ul>
        <p className="fine">
          What it stands on: the Vineland privacy layer, a shielded pool and a STARK verifier on Solana that we had before the
          hackathon. The market program takes positions paid through it.
        </p>
      </section>
    </>
  );
}
