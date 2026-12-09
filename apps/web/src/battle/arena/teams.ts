// Team colours (operator 2026-12-09: "a wider set of colours, the one closest to the team's flag; England red, not
// green"). Each known team has a primary and a secondary flag colour among the DS team tokens (tokens.css
// --ds-team-*); the home team takes its primary, the away team its primary unless the two clash, then its secondary.
// An unknown team falls back to the outcome colours (lime for the home side, cyan for the away side).

/** The DS team tokens (tokens.css --ds-team-*). */
export const TONES = ['red', 'blue', 'sky', 'white', 'yellow', 'green', 'orange'] as const;
type Tone = (typeof TONES)[number];
/** The outcome colour a fallback uses, and the team tone that looks the same: a clash either way. */
const LOOKS_LIKE: Readonly<Record<'a' | 'b', Tone>> = {a: 'green', b: 'sky'};

const FLAGS: Readonly<Record<string, readonly [Tone, Tone]>> = Object.freeze({
  england: ['red', 'white'], argentina: ['sky', 'white'], france: ['blue', 'red'], brazil: ['yellow', 'green'],
  germany: ['white', 'yellow'], spain: ['red', 'yellow'], portugal: ['red', 'green'], italy: ['blue', 'green'],
  netherlands: ['orange', 'blue'], belgium: ['red', 'yellow'], croatia: ['red', 'blue'], usa: ['blue', 'red'],
  'united states': ['blue', 'red'], mexico: ['green', 'red'], uruguay: ['sky', 'white'], japan: ['blue', 'white'],
  morocco: ['red', 'green'], colombia: ['yellow', 'blue'], senegal: ['green', 'yellow'], nigeria: ['green', 'white'],
  scotland: ['blue', 'white'], wales: ['red', 'green'], ireland: ['green', 'orange'], denmark: ['red', 'white'],
  sweden: ['yellow', 'blue'], switzerland: ['red', 'white'], poland: ['red', 'white'], 'south korea': ['red', 'blue'],
  australia: ['yellow', 'green'], canada: ['red', 'white'], ghana: ['yellow', 'green'], cameroon: ['green', 'yellow'],
  chile: ['red', 'blue'], ecuador: ['yellow', 'blue'], serbia: ['red', 'blue'], ukraine: ['yellow', 'blue'],
});

const token = (t: Tone) => `var(--ds-team-${t})`;

/** The CSS colours of the home and away teams, from their flags (unknown teams: the outcome colours). */
export function teamColors(teams: readonly [string, string] | readonly string[]): readonly [string, string] {
  const a = FLAGS[(teams[0] ?? '').trim().toLowerCase()], b = FLAGS[(teams[1] ?? '').trim().toLowerCase()];
  // An unknown home team plays in the outcome lime, which reads as green.
  const home: Tone | null = a ? a[0] : null, homeLooks: Tone = home ?? LOOKS_LIKE.a;
  const away = b ? (b[0] !== homeLooks ? b[0] : b[1] !== homeLooks ? b[1] : null) : null;
  // An unknown away team takes the outcome cyan, or the outcome lime when the home side is sky already.
  const awayFallback = homeLooks === LOOKS_LIKE.b ? 'var(--ds-outcome-a)' : 'var(--ds-outcome-b)';
  return [home ? token(home) : 'var(--ds-outcome-a)', away ? token(away) : awayFallback];
}
