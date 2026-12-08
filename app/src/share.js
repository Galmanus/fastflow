// Hand a link to the device's share sheet, or copy it. Inside another site's page both can be
// switched off by that page, so each way is tried in turn: "shared", "copied" or "failed".
export async function share(text, url) {
  if (navigator.share) {
    try {
      await navigator.share({ text, url });
      return "shared";
    } catch (e) {
      if (e?.name === "AbortError") return "shared"; // the person closed the sheet
    }
  }
  const line = `${text} ${url}`;
  try {
    await navigator.clipboard.writeText(line);
    return "copied";
  } catch {}
  try {
    const box = document.createElement("textarea");
    box.value = line;
    box.setAttribute("readonly", "");
    box.style.cssText = "position:fixed;top:0;left:0;opacity:0";
    document.body.appendChild(box);
    box.select();
    const ok = document.execCommand("copy");
    box.remove();
    if (ok) return "copied";
  } catch {}
  return "failed";
}
