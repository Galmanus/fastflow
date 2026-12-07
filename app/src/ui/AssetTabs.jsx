import { useEffect, useState } from "react";
import { node } from "../node.js";
import { ASSETS, usd } from "../market.js";

// One hourly market per asset; each tab carries its live price.
export default function AssetTabs({ assets, value, onChange }) {
  const [prices, setPrices] = useState({});
  useEffect(() => {
    let alive = true;
    const tick = () =>
      assets.forEach((a) =>
        node
          .price(a)
          .then((p) => alive && setPrices((x) => ({ ...x, [a]: p.usd })))
          .catch(() => {}),
      );
    tick();
    const iv = setInterval(tick, 15000);
    return () => {
      alive = false;
      clearInterval(iv);
    };
  }, [assets.join()]);

  if (assets.length < 2) return null;
  return (
    <div className="assets" role="tablist" aria-label="Market">
      {assets.map((a) => (
        <button key={a} role="tab" aria-selected={value === a} className={`asset${value === a ? " is-on" : ""}`} onClick={() => onChange(a)}>
          <span className="asset__sym">{a}</span>
          <span className="asset__px num">{prices[a] != null ? `$${usd(prices[a])}` : ASSETS[a] || ""}</span>
        </button>
      ))}
    </div>
  );
}
