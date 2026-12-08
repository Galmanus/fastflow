// Up and Down are always drawn as well as coloured, so they never rely on colour alone.
export const Up = (p) => (
  <svg viewBox="0 0 24 24" aria-hidden="true" {...p}>
    <path d="M12 5.5 19.5 18h-15z" fill="currentColor" stroke="currentColor" strokeWidth="3" strokeLinejoin="round" />
  </svg>
);

export const Down = (p) => (
  <svg viewBox="0 0 24 24" aria-hidden="true" {...p}>
    <path d="M12 18.5 4.5 6h15z" fill="currentColor" stroke="currentColor" strokeWidth="3" strokeLinejoin="round" />
  </svg>
);

export const Arrow = ({ side, ...p }) => (side === "yes" ? <Up {...p} /> : <Down {...p} />);

// The Fast Flow mark: the page's own Up and Down, turned to point forward.
export const Mark = (p) => (
  <svg className="ff" viewBox="0 0 48 48" aria-hidden="true" {...p}>
    <rect x="2" y="6" width="44" height="40" rx="13" fill="#0c061e" />
    <rect x="2" y="2" width="44" height="40" rx="13" fill="#1b1036" />
    <path d="M25 13 38 22 25 31z" fill="#ff4d8d" stroke="#ff4d8d" strokeWidth="5" strokeLinejoin="round" />
    <path d="M11 13 24 22 11 31z" fill="#1b1036" stroke="#1b1036" strokeWidth="10" strokeLinejoin="round" />
    <path d="M11 13 24 22 11 31z" fill="#14f195" stroke="#14f195" strokeWidth="5" strokeLinejoin="round" />
  </svg>
);

// A closed padlock: a position nobody can read yet.
export const Seal = (p) => (
  <svg viewBox="0 0 24 24" aria-hidden="true" {...p}>
    <path d="M8 10.500V8a4 4 0 0 1 8 0v2.500" fill="none" stroke="currentColor" strokeWidth="2.600" strokeLinecap="round" />
    <rect x="5" y="10.500" width="14" height="10" rx="3" fill="currentColor" />
  </svg>
);

export const Sound = ({ on }) => (
  <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
    <path d="M4 9.5v5h3.500l4.500 4v-13l-4.500 4z" fill="currentColor" />
    {on ? <path d="M16 8.500a5 5 0 0 1 0 7M18.800 6a8.500 8.500 0 0 1 0 12" /> : <path d="m16.500 9.500 5 5m0-5-5 5" />}
  </svg>
);
