// A real sequence, so it is numbered.
export default function HowItWorks() {
  return (
    <section className="band band--grey" id="how">
      <div className="wrap">
        <h2 className="head">How it works</h2>
        <ol className="steps">
          <li>
            <span className="steps__n num">1</span>
            <h3>Pick a side.</h3>
            <p>Every hour there is one question: will SOL be above today's price when the hour ends? Yes or No.</p>
          </li>
          <li>
            <span className="steps__n num">2</span>
            <h3>Your bet is sealed.</h3>
            <p>
              On Solana your bet shows up as a sealed ticket. Nothing links it to your wallet, and nobody can tell which
              side it is on. Only this device knows.
            </p>
          </li>
          <li>
            <span className="steps__n num">3</span>
            <h3>Get paid.</h3>
            <p>
              When the hour ends the price is checked and signed. If you won, one tap sends your share of the pool to
              Phantom, Solflare or any Solana address. If you lost, your side is never revealed.
            </p>
          </li>
        </ol>
      </div>
    </section>
  );
}
