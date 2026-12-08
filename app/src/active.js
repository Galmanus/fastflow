// Is somebody actually here? Rounds are opened on demand, and each one costs the house rent on
// Solana, so the page only asks for them while its tab is visible and was touched recently.
const QUIET = 180_000;
let last = Date.now(); // opening the page counts

const touch = () => {
  last = Date.now();
};
for (const ev of ["pointerdown", "keydown", "touchstart", "wheel"]) addEventListener(ev, touch, { passive: true, capture: true });
document.addEventListener("visibilitychange", () => !document.hidden && touch());

export const isActive = () => !document.hidden && Date.now() - last < QUIET;
