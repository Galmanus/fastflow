import { useEffect, useRef, useState } from "react";
import { Close } from "./icons.jsx";

export function useNow(ms = 1000) {
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => {
    const t = setInterval(() => setNow(Math.floor(Date.now() / 1000)), ms);
    return () => clearInterval(t);
  }, [ms]);
  return now;
}

export function NavBar({ right, title }) {
  return (
    <header className="nav">
      <div className="nav-inner">
        <div className="brand" aria-label="vineland sealed market">
          <span className="brand-mark" aria-hidden="true" />
          <span className="brand-word">vineland</span>
          <span className="brand-sub">Sealed market</span>
        </div>
        {title && <div className="nav-title">{title}</div>}
        <div className="nav-right">
          {right}
          <span className="pill" title="Every transaction in this app runs on Solana devnet">
            Devnet
          </span>
        </div>
      </div>
    </header>
  );
}

export function Section({ header, footer, children, className = "" }) {
  return (
    <section className={`group ${className}`}>
      {header && <h2 className="group-header">{header}</h2>}
      <div className="group-body">{children}</div>
      {footer && <p className="group-footer">{footer}</p>}
    </section>
  );
}

export function Row({ icon, title, subtitle, detail, accessory, tone, onClick, href }) {
  const body = (
    <>
      {icon && <span className={`row-icon ${tone || ""}`}>{icon}</span>}
      <span className="row-text">
        <span className="row-title">{title}</span>
        {subtitle && <span className="row-sub">{subtitle}</span>}
      </span>
      {detail != null && <span className={`row-detail ${tone || ""}`}>{detail}</span>}
      {accessory}
    </>
  );
  if (href)
    return (
      <a className="row row-link" href={href} target="_blank" rel="noreferrer">
        {body}
      </a>
    );
  if (onClick)
    return (
      <button className="row row-link" onClick={onClick}>
        {body}
      </button>
    );
  return <div className="row">{body}</div>;
}

export function Button({ children, kind = "primary", ...rest }) {
  return (
    <button className={`btn btn-${kind}`} {...rest}>
      {children}
    </button>
  );
}

export function Sheet({ open, onClose, title, children, footer }) {
  const [mounted, setMounted] = useState(open);
  // Opened from the first render (deep link `?sheet=1`): show at rest, no entrance.
  const [shown, setShown] = useState(open);
  const panel = useRef(null);

  useEffect(() => {
    if (open) {
      setMounted(true);
      const r = requestAnimationFrame(() => requestAnimationFrame(() => setShown(true)));
      return () => cancelAnimationFrame(r);
    }
    setShown(false);
    const t = setTimeout(() => setMounted(false), 380);
    return () => clearTimeout(t);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    panel.current?.focus();
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!mounted) return null;
  return (
    <div className={`sheet-root ${shown ? "shown" : ""}`}>
      <div className="sheet-scrim" onClick={onClose} />
      <div className="sheet" role="dialog" aria-modal="true" aria-label={title} tabIndex={-1} ref={panel}>
        <div className="sheet-grabber" aria-hidden="true" />
        <div className="sheet-head">
          <h2 className="sheet-title">{title}</h2>
          <button className="icon-btn" onClick={onClose} aria-label="Close">
            <Close size={16} stroke={2.4} />
          </button>
        </div>
        <div className="sheet-body">{children}</div>
        {footer && <div className="sheet-foot">{footer}</div>}
      </div>
    </div>
  );
}
