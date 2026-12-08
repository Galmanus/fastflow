// The landing page: what fastflow is, with the live market running in it.
import "@fontsource-variable/gabarito";
import "./home.css";
import { flow } from "./flow.js";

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

// The scene behind the words: sealed orders on a floor, turning over at the settle line.
flow(document.getElementById("flow"), document.querySelector(".hero"), document.querySelector(".hero__zero"));

// The market lies back at the top of the page and stands up as it is scrolled into reach.
const lie = () => {
  const top = frame.getBoundingClientRect().top;
  const k = Math.min(1, Math.max(0, (top - innerHeight * 0.16) / (innerHeight * 0.62)));
  frame.style.setProperty("--lie", k.toFixed(3));
};
addEventListener("scroll", lie, { passive: true });
addEventListener("resize", lie);
lie();
