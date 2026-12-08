// The builders' page: the embed snippet, a live round in a frame, and the API asked live.
import "@fontsource-variable/gabarito";
import "./build.css";

const $ = (id) => document.getElementById(id);
const q = new URLSearchParams(location.search);
// ?practice=1 here shows the frame in practice mode too.
const src = `${location.origin}/app?embed=1${q.get("practice") === "1" ? "&practice=1" : ""}`;

$("frame").src = src;
$("snippet").textContent = `<iframe src="${location.origin}/app?embed=1"\n  width="390" height="720" style="border:0;border-radius:28px"\n  allow="clipboard-write; web-share" title="Fast Flow round"></iframe>`;

$("copy").addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText($("snippet").textContent);
    $("copy").textContent = "Copied";
  } catch {
    $("copy").textContent = "Select and copy";
  }
  setTimeout(() => ($("copy").textContent = "Copy"), 1800);
});

let base = "";
const node = (async () => {
  try {
    const r = await fetch("/node.json", { cache: "no-store" });
    if (r.ok) base = ((await r.json()).url || "").replace(/\/$/, "");
  } catch {}
  $("base").textContent = base || "not published right now";
  return base;
})();

$("try").addEventListener("click", async () => {
  const out = $("out");
  out.hidden = false;
  out.textContent = "Asking…";
  try {
    if (!(await node)) throw new Error("No address is published right now.");
    const t0 = performance.now();
    const res = await fetch(`${base}/api/markets`);
    const ms = Math.round(performance.now() - t0);
    const all = await res.json();
    const rounds = all.filter((m) => Number(m.round_secs) > 0);
    const show = rounds[0] || all[0];
    const head = `GET ${base}/api/markets\n${res.status} in ${ms} ms, ${all.length} markets, ${rounds.length} of them rounds\n\n`;
    out.textContent = head + (show ? JSON.stringify(show, null, 2) : "[]");
  } catch (e) {
    out.textContent = `The API did not answer: ${e.message}`;
  }
});
