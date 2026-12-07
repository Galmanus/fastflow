// What a bet reveals, side by side with a public prediction market.
const ROWS = [
  ["Your side, Yes or No", "Public the moment you bet", "Hidden until the hour ends"],
  ["Your wallet", "Public on every trade", "Not on the bet. It shows only when you collect"],
  ["How much you bet", "Public, so whales stand out", "Every bet is the same size"],
  ["Who can see your side early", "Everyone, bots included", "Nobody, us included. Only your device holds the key"],
  ["What hides it", "Nothing", "A fingerprint only your device can open. No server or special hardware ever sees your side"],
];

export default function Hidden() {
  return (
    <section className="band" id="hidden">
      <div className="wrap">
        <h2 className="head">What a bet gives away.</h2>
        <p className="sub">On a public prediction market every bet is an open book. On Sealed it is a closed one.</p>
        <table className="hidden-table">
          <thead>
            <tr>
              <th scope="col">
                <span className="sr-only">What</span>
              </th>
              <th scope="col">Public markets</th>
              <th scope="col">Sealed</th>
            </tr>
          </thead>
          <tbody>
            {ROWS.map(([what, pub, sealed]) => (
              <tr key={what}>
                <th scope="row">{what}</th>
                <td>{pub}</td>
                <td className="hidden-table__us">{sealed}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="fine">
          What stays visible on Sealed: that a bet was placed and when. Winners open their bet to collect, so after the
          hour a winning side becomes public.
        </p>
      </div>
    </section>
  );
}
