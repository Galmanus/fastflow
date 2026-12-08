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

// The fastflow mark: the two f's of the name, joined by one bar, on an ink tile.
export const Mark = (p) => (
  <svg className="ff" viewBox="0 0 44 44" aria-hidden="true" {...p}>
    <rect width="44" height="44" rx="11" fill="var(--ink)" />
    <g fill="none" stroke="var(--paper)" strokeWidth="4.2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M15.500 33.500V16.500a5.500 5.500 0 0 1 5.500-5.500h.500" />
      <path d="M26.500 33.500V16.500a5.500 5.500 0 0 1 5.500-5.500h.500" />
      <path d="M10 21h21.500" />
    </g>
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
