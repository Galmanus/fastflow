// Round clocks run on the node's time, not this device's.
import { useEffect, useState } from "react";

let offset = 0;

/** `serverNow` is the node's unix time in seconds; `rttMs` how long the answer took. */
export function syncClock(serverNow, rttMs = 0) {
  if (typeof serverNow === "number" && serverNow > 0) offset = serverNow + rttMs / 2000 - Date.now() / 1000;
}

export const now = () => Date.now() / 1000 + offset;

export function useNow(ms = 250) {
  const [t, setT] = useState(now);
  useEffect(() => {
    const iv = setInterval(() => setT(now()), ms);
    return () => clearInterval(iv);
  }, [ms]);
  return t;
}
