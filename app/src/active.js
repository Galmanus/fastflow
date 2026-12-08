// Is somebody actually here? Rounds are opened on demand, and each one costs the house rent on
// Solana, so the page only asks for them once a person has touched it (a robot that opens the
// page moves no pointer), while its tab is visible and the last touch is recent.
const QUIET = 180_000;
let last = 0; // nobody yet

const touch = () => {
  const first = !last;
  last = Date.now();
  if (first) dispatchEvent(new Event("sealed-here"));
};
for (const ev of ["pointerdown", "pointermove", "keydown", "touchstart", "wheel", "scroll"]) addEventListener(ev, touch, { passive: true, capture: true });
document.addEventListener("visibilitychange", () => !document.hidden && last && touch());
// Inside a frame on our own landing page the person's pointer is mostly outside the frame:
// that page says so. Only a page of this same site is believed.
addEventListener("message", (ev) => ev.origin === location.origin && ev.data === "ff-here" && touch());

export const isActive = () => !document.hidden && last > 0 && Date.now() - last < QUIET;
/** Has a person touched this page at all? The first touch is announced as "sealed-here". */
export const somebody = () => last > 0;
