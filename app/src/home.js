// The landing page: what Fast Flow is, with the live market in a frame beside it.
import "@fontsource-variable/gabarito";
import "./home.css";

const frame = document.getElementById("frame");
frame.src = `${location.origin}/app?embed=1&m=BTC-10`;

// Rounds open only while a person is here. A visitor reading this page is here, so their
// touches are passed on to the market in the frame (at most once every few seconds).
let told = 0;
const here = () => {
  if (Date.now() - told < 4000) return;
  told = Date.now();
  frame.contentWindow?.postMessage("ff-here", location.origin);
};
for (const ev of ["pointerdown", "pointermove", "keydown", "touchstart", "wheel", "scroll"]) addEventListener(ev, here, { passive: true, capture: true });
frame.addEventListener("load", () => told && ((told = 0), here()));
