// Inline glyphs drawn on a 24 grid, round caps, to sit next to SF / Inter text.
const S = ({ children, size = 20, stroke = 1.8, ...rest }) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth={stroke}
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
    {...rest}
  >
    {children}
  </svg>
);

export const Lock = (p) => (
  <S {...p}>
    <rect x="5" y="10.5" width="14" height="10" rx="2.6" />
    <path d="M8.2 10.5V7.8a3.8 3.8 0 0 1 7.6 0v2.7" />
  </S>
);

export const LockOpen = (p) => (
  <S {...p}>
    <rect x="5" y="10.5" width="14" height="10" rx="2.6" />
    <path d="M8.2 10.5V7.8a3.8 3.8 0 0 1 7.4-1.2" />
  </S>
);

export const Check = (p) => (
  <S {...p}>
    <path d="M5.5 12.5l4.2 4.2L18.5 7.8" />
  </S>
);

export const Seal = (p) => (
  <S {...p}>
    <path d="M12 2.8l2.2 1.6 2.7-.1.9 2.6 2.2 1.6-.8 2.6.8 2.6-2.2 1.6-.9 2.6-2.7-.1L12 21.2l-2.2-1.6-2.7.1-.9-2.6-2.2-1.6.8-2.6-.8-2.6 2.2-1.6.9-2.6 2.7.1z" />
    <path d="M8.8 12.2l2.2 2.2 4.2-4.4" />
  </S>
);

export const Close = (p) => (
  <S {...p}>
    <path d="M7 7l10 10M17 7L7 17" />
  </S>
);

export const ChevronRight = (p) => (
  <S {...p}>
    <path d="M9.5 6l6 6-6 6" />
  </S>
);

export const ChevronDown = (p) => (
  <S {...p}>
    <path d="M6 9.5l6 6 6-6" />
  </S>
);

export const Plus = (p) => (
  <S {...p}>
    <path d="M12 5.5v13M5.5 12h13" />
  </S>
);

export const Minus = (p) => (
  <S {...p}>
    <path d="M5.5 12h13" />
  </S>
);

export const External = (p) => (
  <S {...p}>
    <path d="M9 6.5H6.8A1.8 1.8 0 0 0 5 8.3v8.9A1.8 1.8 0 0 0 6.8 19h8.9a1.8 1.8 0 0 0 1.8-1.8V15" />
    <path d="M12.5 5h6.5v6.5M19 5l-8 8" />
  </S>
);

export const EyeSlash = (p) => (
  <S {...p}>
    <path d="M3.5 12s3.1-6 8.5-6c1.6 0 3 .5 4.2 1.2M20.5 12s-3.1 6-8.5 6c-1.6 0-3-.5-4.2-1.2" />
    <path d="M9.9 14.1a3 3 0 0 0 4.2-4.2" />
    <path d="M4.5 19.5l15-15" />
  </S>
);

export const Ticket = (p) => (
  <S {...p}>
    <path d="M4 7.5A1.5 1.5 0 0 1 5.5 6h13A1.5 1.5 0 0 1 20 7.5v2a2.5 2.5 0 0 0 0 5v2a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 16.5v-2a2.5 2.5 0 0 0 0-5z" />
    <path d="M14.5 6.5v11" strokeDasharray="1.6 2.2" />
  </S>
);

export const Wallet = (p) => (
  <S {...p}>
    <path d="M18.5 8V6.8A1.8 1.8 0 0 0 16.7 5H6.3A2.3 2.3 0 0 0 4 7.3v9.4A2.3 2.3 0 0 0 6.3 19h12.4a1.8 1.8 0 0 0 1.8-1.8V9.8A1.8 1.8 0 0 0 18.7 8H6.3" />
    <circle cx="16.3" cy="13.5" r=".9" fill="currentColor" stroke="none" />
  </S>
);

export const Device = (p) => (
  <S {...p}>
    <rect x="6.5" y="3" width="11" height="18" rx="2.8" />
    <path d="M10.5 18h3" />
  </S>
);

export const Chain = (p) => (
  <S {...p}>
    <path d="M10 14a3.5 3.5 0 0 0 5 0l3-3a3.5 3.5 0 0 0-5-5l-1 1" />
    <path d="M14 10a3.5 3.5 0 0 0-5 0l-3 3a3.5 3.5 0 0 0 5 5l1-1" />
  </S>
);

export const Clock = (p) => (
  <S {...p}>
    <circle cx="12" cy="12" r="8.5" />
    <path d="M12 7.5V12l3 2" />
  </S>
);

export const Coins = (p) => (
  <S {...p}>
    <ellipse cx="12" cy="7" rx="6.5" ry="2.8" />
    <path d="M5.5 7v5c0 1.5 2.9 2.8 6.5 2.8s6.5-1.3 6.5-2.8V7" />
    <path d="M5.5 12v5c0 1.5 2.9 2.8 6.5 2.8s6.5-1.3 6.5-2.8v-5" />
  </S>
);

export const Shield = (p) => (
  <S {...p}>
    <path d="M12 3l7 2.8v5.4c0 4.3-3 7.9-7 9.8-4-1.9-7-5.5-7-9.8V5.8z" />
  </S>
);
