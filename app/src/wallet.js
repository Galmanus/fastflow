// Solflare first, Phantom as the fallback. The wallet is only where winnings
// go: betting needs no wallet, and the bet itself is signed by the Falcon key
// this page makes.
import { useEffect, useState } from "react";

const KEY = "sealed-wallet";

export function provider() {
  if (window.solflare?.isSolflare || window.solflare) return { name: "Solflare", p: window.solflare };
  const ph = window.phantom?.solana || (window.solana?.isPhantom ? window.solana : null);
  if (ph) return { name: "Phantom", p: ph };
  return null;
}

export async function connect() {
  const w = provider();
  if (!w) {
    window.open("https://solflare.com/download", "_blank", "noopener");
    return null;
  }
  const r = await w.p.connect();
  const address = (r?.publicKey || w.p.publicKey)?.toString();
  if (!address) return null;
  const v = { address, name: w.name };
  localStorage.setItem(KEY, JSON.stringify(v));
  dispatchEvent(new Event("sealed-wallet"));
  return v;
}

export function disconnect() {
  localStorage.removeItem(KEY);
  provider()?.p.disconnect?.();
  dispatchEvent(new Event("sealed-wallet"));
}

export function current() {
  try {
    return JSON.parse(localStorage.getItem(KEY));
  } catch {
    return null;
  }
}

export function useWallet() {
  const [w, setW] = useState(current);
  useEffect(() => {
    const on = () => setW(current());
    addEventListener("sealed-wallet", on);
    return () => removeEventListener("sealed-wallet", on);
  }, []);
  return w;
}
