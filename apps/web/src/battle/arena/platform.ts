// The platform leaderboard of the MODEL arena (operator 2026-12-09: "the Leaderboard tab is the platform's
// leaderboard, not one game's"). The simulated players get a simulated history of past battles, drawn once from
// their address and the seed: how many battles, the size of each position around their usual one, whether they
// survived and at what multiple. It is a picture of a platform, not a record of games anyone played; the page
// labels it so. The battle on screen adds to it live, from the MODEL source.

const TICKET_MICRO = 10_000_000n;
const DAY_S = 86_400;

/** A player's best single battle: payout ÷ entry, with the entry, the payout and the match. */
export type Best = Readonly<{x100: bigint; stakeMicro: bigint; payoutMicro: bigint; fixture: string}>;
export type Totals = Readonly<{battles: number; survived: number; volumeMicro: bigint; profitMicro: bigint; bestX100: bigint | null; best: Best | null}>;
/** One past battle of a simulated player. */
export type PastBattle = Readonly<{stakeMicro: bigint; payoutMicro: bigint; ageS: number; fixture: string}>;

/** Matches the simulated history is played on (simulated, like the history itself). */
const FIXTURES = Object.freeze([
  'Brazil v France', 'Spain v Germany', 'Italy v Netherlands', 'Portugal v Belgium', 'Croatia v Morocco', 'USA v Mexico',
  'Japan v South Korea', 'Uruguay v Colombia', 'England v Denmark', 'Argentina v Chile', 'Senegal v Nigeria',
  'Sweden v Switzerland', 'Poland v Ukraine', 'Canada v Australia', 'Ecuador v Ghana', 'Serbia v Wales',
]);
export type PlayerHistory = Readonly<{address: string; allTime: Totals; week: Totals}>;
export type Period = 'week' | 'all';

/** A uniform draw in [0, 1) from a 32-bit state (mulberry32), so a player's history is the same on every load. */
function draws(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function hash(text: string, seed: number): number {
  let h = (2166136261 ^ seed) >>> 0;
  for (const ch of text) h = Math.imul(h ^ ch.charCodeAt(0), 16777619) >>> 0;
  return h;
}

const ZERO: Totals = Object.freeze({battles: 0, survived: 0, volumeMicro: 0n, profitMicro: 0n, bestX100: null, best: null});

function add(t: Totals, stake: bigint, payout: bigint, fixture: string): Totals {
  const x100 = payout > 0n ? (payout * 100n) / stake : null;
  const better = x100 !== null && (t.bestX100 === null || x100 > t.bestX100);
  return {
    battles: t.battles + 1, survived: t.survived + (payout > 0n ? 1 : 0),
    volumeMicro: t.volumeMicro + stake, profitMicro: t.profitMicro + payout - stake,
    bestX100: better ? x100 : t.bestX100, best: better ? {x100: x100!, stakeMicro: stake, payoutMicro: payout, fixture} : t.best,
  };
}

/**
 * Past battles of one simulated player: 2 to 62 battles over 60 days (most play a few), positions around their usual
 * size, survival 2 % to 8 % (a few sharp players), and a survivor's multiple near what a battle of a thousand pays
 * (about ×17 in the middle, spread both ways). Modelled, not derived from a pool: on average a dollar staked returns
 * about 76 cents (survival 3.5 % on average × a mean multiple near ×21.7), a little below what a battle pays out
 * after its boost fund and fees.
 */
export function pastBattles(address: string, tickets: number, seed: number): readonly PastBattle[] {
  const u = draws(hash(address, seed));
  const count = 2 + Math.floor(u() ** 2 * 61);
  const skill = 0.02 + 0.06 * u() ** 3;
  const out: PastBattle[] = [];
  for (let i = 0; i < count; i += 1) {
    // Box-Muller: the position size and the multiple are spread log-normally around their middles.
    const n1 = Math.sqrt(-2 * Math.log(1 - u())) * Math.cos(2 * Math.PI * u());
    const n2 = Math.sqrt(-2 * Math.log(1 - u())) * Math.cos(2 * Math.PI * u());
    const size = Math.max(1, Math.min(1_000_000, Math.round(tickets * Math.exp(0.6 * n1))));
    const stake = TICKET_MICRO * BigInt(size);
    const survived = u() < skill;
    const multiple = Math.max(1.05, 17 * Math.exp(0.7 * n2));
    const payout = survived ? (stake * BigInt(Math.round(multiple * 100))) / 100n : 0n;
    out.push({stakeMicro: stake, payoutMicro: payout, ageS: Math.floor(u() * 60 * DAY_S), fixture: FIXTURES[Math.floor(u() * FIXTURES.length)]!});
  }
  return out;
}

/** All players' histories, all time and the last 7 days. */
export function platformHistory(players: readonly Readonly<{address: string; tickets: number}>[], me: string, seed: number): ReadonlyMap<string, PlayerHistory> {
  const map = new Map<string, PlayerHistory>();
  for (const p of players) {
    let allTime = ZERO, week = ZERO;
    // You have no past battles: the demo wallet is new.
    if (p.address !== me) for (const b of pastBattles(p.address, p.tickets, seed)) {
      allTime = add(allTime, b.stakeMicro, b.payoutMicro, b.fixture);
      if (b.ageS < 7 * DAY_S) week = add(week, b.stakeMicro, b.payoutMicro, b.fixture);
    }
    map.set(p.address, Object.freeze({address: p.address, allTime, week}));
  }
  return map;
}

export type LiveBattle = Readonly<{
  /** What each position cost: $10 a ticket. */
  stakeOf: (p: Readonly<{tickets: number}>) => bigint;
  /** The position's value if the match ended now; null until the first counted answer (nothing shown yet). */
  valueOf: ((p: Readonly<{tickets: number; lives: number}>) => bigint) | null;
  /** Full time: survivors count as survived (with a counted answer, a value to read). */
  ended: boolean;
  /** The match on screen, for a best battle won in it. */
  fixture: string;
}>;

export type PlatformRow = Readonly<{address: string; tickets: number; lives: number; totals: Totals}>;

/**
 * The platform leaderboard for a period: past battles plus the battle on screen, which counts as a battle with its
 * stake from the start and its PnL once the first question is answered. Ranked by profit or by ROI, ties by volume.
 */
export function platformRows(players: readonly Readonly<{address: string; tickets: number; lives: number}>[], history: ReadonlyMap<string, PlayerHistory>,
  period: Period, live: LiveBattle, metric: 'profit' | 'roi'): PlatformRow[] {
  const rows = players.map(p => {
    const h = history.get(p.address);
    const past = h ? (period === 'all' ? h.allTime : h.week) : ZERO;
    const stake = live.stakeOf(p), value = live.valueOf ? live.valueOf(p) : stake;
    // Survived and the best multiple count at full time, and only with a counted answer (a value to read).
    const won = live.ended && live.valueOf !== null && p.lives > 0 && value > 0n;
    const x100 = won ? (value * 100n) / stake : null;
    const better = x100 !== null && (past.bestX100 === null || x100 > past.bestX100);
    const totals: Totals = {
      battles: past.battles + 1, survived: past.survived + (won ? 1 : 0),
      volumeMicro: past.volumeMicro + stake, profitMicro: past.profitMicro + value - stake,
      bestX100: better ? x100 : past.bestX100, best: better ? {x100: x100!, stakeMicro: stake, payoutMicro: value, fixture: live.fixture} : past.best,
    };
    return {address: p.address, tickets: p.tickets, lives: p.lives, totals};
  });
  const roi = (t: Totals) => (t.volumeMicro > 0n ? Number((t.profitMicro * 1_000_000n) / t.volumeMicro) : 0);
  rows.sort((a, b) => {
    const d = metric === 'roi' ? roi(b.totals) - roi(a.totals) : Number(b.totals.profitMicro - a.totals.profitMicro);
    return d !== 0 ? Math.sign(d) : Number(b.totals.volumeMicro - a.totals.volumeMicro);
  });
  return rows;
}

/**
 * ROI as the earlier demo's leaderboard writes it (social/leaderboard-view.tsx modelRoi, operator 2026-10-14): up to
 * +100 % and for every loss a percent ("+96%", "−12%"), above +100 % the multiple of what was staked ("×6.12" below
 * ×10, "×12.5" from ×10). Exact bigint, half-up; "—" without volume.
 */
export function roiText(t: Totals): string {
  const num = t.profitMicro, den = t.volumeMicro;
  if (den <= 0n) return '—';
  const round = (value: bigint, scale: bigint) => {
    const n = value * scale, q = n / den, r = n % den;
    return (r < 0n ? -r : r) * 2n >= den ? q + (n < 0n ? -1n : 1n) : q;
  };
  const dec = (value: bigint, places: number) => {
    const s = (value < 0n ? -value : value).toString().padStart(places + 1, '0');
    return places ? `${s.slice(0, -places)}.${s.slice(-places)}` : s;
  };
  if (num > den) {
    const two = round(num + den, 100n);
    return two < 1000n ? `×${dec(two, 2)}` : `×${dec(round(num + den, 10n), 1)}`;
  }
  const tenths = round(num, 1000n);
  if (tenths === 0n) return '0%';
  return `${tenths < 0n ? '\u2212' : '+'}${dec(tenths, 1).replace(/\.0$/, '')}%`;
}

/** ROI in whole percent, rounded toward zero; null without volume. */
export function roiPercent(t: Totals): number | null {
  return t.volumeMicro > 0n ? Number((t.profitMicro * 100n) / t.volumeMicro) : null;
}
