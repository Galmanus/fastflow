import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { tierName } from "../market.js";
import { share } from "../share.js";

/** The link that opens this market on any device: the asset and the round length ride in it. */
export function inviteUrl(asset, secs) {
  // Inside another site's page, the link goes to that page.
  if (document.documentElement.classList.contains("embed") && document.referrer) return document.referrer;
  return `${location.origin}/app${asset && secs ? `?m=${asset}-${secs}` : ""}`;
}

// A QR code as one SVG path: dark modules on white, with the quiet zone the standard asks for.
function Qr({ text }) {
  const [d, setD] = useState(null);
  useEffect(() => {
    let alive = true;
    // Loaded when somebody opens the invite, not with the page.
    import("qrcode-generator").then(({ default: qrcode }) => {
      const q = qrcode(0, "M");
      q.addData(text);
      q.make();
      const n = q.getModuleCount();
      let path = "";
      for (let r = 0; r < n; r++) for (let c = 0; c < n; c++) if (q.isDark(r, c)) path += `M${c + 4} ${r + 4}h1v1h-1z`;
      if (alive) setD({ path, size: n + 8 });
    });
    return () => {
      alive = false;
    };
  }, [text]);
  if (!d) return <div className="invite__qr" aria-hidden="true" />;
  return (
    <svg className="invite__qr" viewBox={`0 0 ${d.size} ${d.size}`} role="img" aria-label="QR code of the link to this market" shapeRendering="crispEdges">
      <rect width={d.size} height={d.size} fill="#fbf8f1" />
      <path d={d.path} fill="#0b1535" />
    </svg>
  );
}

// One button, every way out: a code to scan, the apps people already talk in, the device's
// own share sheet where it has one, and the plain link for everything else.
export default function Invite({ asset, secs }) {
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const url = inviteUrl(asset, secs);
  const text = `Higher or lower? I am trading the ${asset} ${tierName(secs)} market on fastflow, an instant prediction exchange. Every order stays sealed until the round settles.`;
  const e = encodeURIComponent;
  const ways = [
    ["WhatsApp", `https://wa.me/?text=${e(`${text} ${url}`)}`],
    ["Telegram", `https://t.me/share/url?url=${e(url)}&text=${e(text)}`],
    ["X", `https://twitter.com/intent/tweet?text=${e(text)}&url=${e(url)}`],
    ["Email", `mailto:?subject=${e("Higher or lower? A sealed market on fastflow")}&body=${e(`${text}\n\n${url}`)}`],
    ["SMS", `sms:?&body=${e(`${text} ${url}`)}`],
  ];

  useEffect(() => {
    if (!open) return;
    const esc = (ev) => ev.key === "Escape" && setOpen(false);
    addEventListener("keydown", esc);
    return () => removeEventListener("keydown", esc);
  }, [open]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
      setTimeout(() => setCopied(false), 2200);
    } catch {
      // No clipboard here (a frame that forbids it): the link is on screen to select.
      document.getElementById("invite-link")?.select();
    }
  };

  return (
    <>
      <button className="slip__invite" onClick={() => setOpen(true)}>
        Invite a friend
      </button>
      {open &&
        createPortal(
          <div className="invite" role="dialog" aria-modal="true" aria-label="Invite a friend" onPointerDown={(ev) => ev.target === ev.currentTarget && setOpen(false)}>
            <div className="invite__card">
              <button className="invite__x" aria-label="Close" onClick={() => setOpen(false)}>
                ×
              </button>
              <h2>Bring someone into this market</h2>
              <p className="invite__what">
                {asset}, {tierName(secs)} rounds. The link opens this market on any phone or computer, with no wallet and no sign-up.
              </p>
              <div className="invite__main">
                <Qr text={url} />
                <div className="invite__ways">
                  {ways.map(([name, href]) => (
                    <a key={name} href={href} target="_blank" rel="noreferrer">
                      {name}
                    </a>
                  ))}
                  {navigator.share && <button onClick={() => share(text, url)}>More apps</button>}
                </div>
              </div>
              <div className="invite__link">
                <input id="invite-link" readOnly value={url} onFocus={(ev) => ev.target.select()} aria-label="The link to this market" />
                <button onClick={copy}>{copied ? "Copied" : "Copy link"}</button>
              </div>
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}
