# Sealed: site design (07/12)

Brief (Manuel): Apple design, extraordinary UX, the reference system for sealed
prediction markets on Solana. Judges: could people actually use it, end to end.

Subject: hourly prediction markets on Solana where nobody sees who bets or which
side until the hour ends; the bettor and the oracle sign with Falcon (FN-DSA-512).
Audience: Solana Foundation, Phantom, Solflare, Phoenix, World judges, on a laptop
or a phone. Primary job: place a sealed bet in under a minute, then understand,
with measured evidence, why nobody can copy it.

## Tokens

- Canvas `#ffffff`, band `#f5f5f7`, ink `#1d1d1f`, secondary `#6e6e73`,
  hairline `#d2d2d7`, action `#0071e3` (hover `#0077ed`), night `#000000` with
  text `#f5f5f7` for the one dark band.
- Yes and No are never colored before resolution: color would suggest sides are
  visible. Selected = ink fill, white text.
- Type: SF Pro through `-apple-system, BlinkMacSystemFont`, Inter (self-hosted)
  as the fallback. Hero 80/84 semibold, tracking -0.015em (48 on phones);
  section heads 56/60; body 21/1.38 (17 on phones); captions 14 secondary.
  Tabular numerals for money, counts, clocks.
- Layout: one centered column, content width 980, text measure under 70ch,
  full-bleed bands instead of cards. Center-aligned heads, left-aligned detail.
- Motion: one signature moment (the seal: a ring fills one tick per landed
  verification transaction, then closes into a sealed disc). Spring
  `cubic-bezier(0.32,0.72,0,1)`, 250-400 ms. Reduced motion: no ring animation,
  numbers only.

## Page

1. Thin translucent nav: wordmark, Devnet, "How it works".
2. Hero is the live market itself: closes-in clock, the question as the
   headline, Yes / No, one blue "Seal my bet". Under it, three live facts:
   sealed bets, pot, "resolved by a Falcon signature".
3. Bet sheet: key made on this device, then the seal ring with the real count of
   verification transactions; "you can close this page".
4. Night band: what a copy bot sees. Open market vs sealed market, the measured
   live run with transaction links.
5. Post-quantum, end to end: the oracle's signature and the bettor's signature,
   with measured sizes and compute units.
6. Your bets: on this device; won tickets get "Get paid" (Phantom, Solflare or
   any address, signed by the bettor's Falcon key), lost ones stay sealed.
7. Past hours: outcome and the Falcon resolution transaction.
8. Footer: devnet, test dollars, what is new in this hackathon.

## Review against the generic defaults

- Not the SaaS card kit: bands and typography carry structure; the only
  rounded surfaces are the bet sheet and tickets, which are objects people act on.
- No eyebrow labels in caps, no middle-dot meta strings, no arrows on buttons,
  no em dashes, no mono data labels.
- Boldness spent once: the hero question at full size and the seal ring.
  Everything else is quiet.
