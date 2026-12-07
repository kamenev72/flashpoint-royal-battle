// Piggy bank -> boost (KOP), the comeback rule chosen 2026-12-07 (comeback study round 4,
// research/match_game_2026_11/comeback3 on branch claude/project-thread-zh6sw2: REPORT_R4_RU.md,
// SPEC_KOP_RU.md). MODEL only: the Battle program does not have it yet, so this ledger runs next to
// the program model and never changes a battle result.
//
// Rule: a fixed share `lam` of every ticket goes to the match piggy bank, the rest is the battle
// seat. Every player answers every round, alive or out (an out player's answer only scores here).
// A right answer scores tickets x min(cap, Q / Qa): Q = tickets that answered, Qa = tickets right,
// so a rare right answer scores more; a wrong answer or no answer scores 0; a round nobody got right
// scores nothing. Every survivor at full time is topped up to tickets x R (R = the sum of
// min(cap, Q / Qa) over the scored rounds), so per ticket no survivor ever has fewer points than a
// player who was knocked out. The piggy bank is split by points, at most one ticket price per
// ticket, the excess shared among the others (water filling); with no points, by tickets. The
// share is a boost on the player's next ticket at the same table: it is paid only through a win.

export const KOP_DEFAULTS = Object.freeze({lam: 0.1, cap: 10, stay: 0.9});

/** A non-negative number with `digits` decimals, rounded half up (points and seat sizes, not money). */
export function decimals(x: number, digits: 1 | 2): string {
  const scale = digits === 1 ? 10 : 100;
  const r = Math.round(Math.max(0, x) * scale);
  return `${Math.floor(r / scale)}.${String(r % scale).padStart(digits, '0')}`;
}

export type KopPlayerView = Readonly<{
  tickets: number;
  points: number;
  /** Points of each scored round the player answered right, by round index. */
  roundPoints: ReadonlyMap<number, number>;
  /** Answers given while out of the battle (piggy bank only), by round index. */
  linePicks: ReadonlyMap<number, number>;
}>;

export type KopRoundResult = Readonly<{
  k: number;
  winner: number;
  /** Tickets that answered (alive own picks and out answers). */
  answered: number;
  /** Tickets that answered right. */
  right: number;
  /** Points per right ticket: min(cap, answered / right); 0 when nobody was right or the round is void. */
  rate: number;
}>;

type KPlayer = {tickets: number; points: number; roundPoints: Map<number, number>; linePicks: Map<number, number>};

/** Allocate `total` pro rata to `weight` over `eligible`, each capped at `cap`; capped excess re-split. */
export function waterfill(total: number, weight: readonly number[], cap: readonly number[], eligible: readonly boolean[]): {alloc: number[]; rest: number} {
  const alloc = weight.map(() => 0);
  const free = weight.map((w, i) => eligible[i]! && w > 0);
  let rest = total;
  while (rest > 1e-9 && free.some(Boolean)) {
    const idx = free.flatMap((f, i) => (f ? [i] : []));
    const sum = idx.reduce((s, i) => s + weight[i]!, 0);
    const over = idx.filter(i => (rest * weight[i]!) / sum > cap[i]! - alloc[i]!);
    if (over.length === 0) {
      for (const i of idx) alloc[i] = alloc[i]! + (rest * weight[i]!) / sum;
      rest = 0;
      break;
    }
    for (const i of over) {
      rest -= cap[i]! - alloc[i]!;
      alloc[i] = cap[i]!;
      free[i] = false;
    }
  }
  return {alloc, rest: Math.max(0, rest)};
}

export class KopLedger {
  readonly lam: number;
  readonly cap: number;
  /** Full ticket price in micro USDC (seat + piggy share). */
  readonly ticketMicro: number;
  /** Piggy bank of the match, micro USDC. */
  piggyMicro = 0;
  /** Sum of min(cap, Q / Qa) over the scored rounds: a survivor's points per ticket. */
  rateSum = 0;
  readonly results: KopRoundResult[] = [];
  /** Boosts at full time (micro USDC per player), null before. */
  boosts: ReadonlyMap<string, number> | null = null;
  /** The battle was cancelled: every ticket's piggy-bank share goes back with its seat refund, no boosts. */
  cancelled = false;
  private readonly players = new Map<string, KPlayer>();
  private survivors: ReadonlySet<string> = new Set();

  constructor(ticketMicro: number, options: Readonly<{lam?: number; cap?: number}> = {}) {
    this.lam = options.lam ?? KOP_DEFAULTS.lam;
    this.cap = options.cap ?? KOP_DEFAULTS.cap;
    if (!(this.lam > 0 && this.lam < 1) || !(this.cap >= 1) || !(ticketMicro > 0)) throw new RangeError('KOP parameters out of range');
    this.ticketMicro = ticketMicro;
  }

  /** Piggy-bank share of one ticket, micro USDC. */
  get piggyPerTicket(): number {
    return Math.round(this.ticketMicro * this.lam);
  }

  /** Seat share of one ticket (the battle entry price), micro USDC. */
  get seatPerTicket(): number {
    return this.ticketMicro - this.piggyPerTicket;
  }

  join(address: string, tickets: number): void {
    if (this.players.has(address)) throw new Error(`KOP: ${address} joined twice`);
    this.players.set(address, {tickets, points: 0, roundPoints: new Map(), linePicks: new Map()});
    this.piggyMicro += this.piggyPerTicket * tickets;
  }

  has(address: string): boolean {
    return this.players.has(address);
  }

  /** An out player's answer to round k (piggy bank only). Returns false if one was already given. */
  linePick(address: string, k: number, outcome: number): boolean {
    const p = this.players.get(address);
    if (!p || p.linePicks.has(k) || this.boosts !== null) return false;
    p.linePicks.set(k, outcome);
    return true;
  }

  linePickOf(address: string, k: number): number {
    return this.players.get(address)?.linePicks.get(k) ?? 0;
  }

  /**
   * Score round k with its effective answer `winner` (0 = void). `ownPick(address)` is the player's
   * own battle pick in round k (0 = none: a skipped pick takes the battle majority but scores 0
   * here); a player without one answers through `linePick` if it was out.
   */
  resolve(k: number, winner: number, ownPick: (address: string) => number): KopRoundResult {
    const answers: [KPlayer, number][] = [];
    for (const [address, p] of this.players) {
      const pick = ownPick(address) || p.linePicks.get(k) || 0;
      if (pick > 0) answers.push([p, pick]);
    }
    const answered = answers.reduce((s, [p]) => s + p.tickets, 0);
    const right = winner > 0 ? answers.reduce((s, [p, pick]) => s + (pick === winner ? p.tickets : 0), 0) : 0;
    const rate = right > 0 ? Math.min(this.cap, answered / right) : 0;
    if (rate > 0) {
      for (const [p, pick] of answers) {
        if (pick !== winner) continue;
        p.points += p.tickets * rate;
        p.roundPoints.set(k, p.tickets * rate);
      }
      this.rateSum += rate;
    }
    const result = Object.freeze({k, winner, answered, right, rate});
    this.results.push(result);
    return result;
  }

  /** Points as if the match ended now: alive players (`isAlive`) are topped up to tickets x R. */
  points(address: string, isAlive: (address: string) => boolean): number {
    const p = this.players.get(address);
    if (!p) return 0;
    return isAlive(address) ? Math.max(p.points, p.tickets * this.rateSum) : p.points;
  }

  /** Cancelled battle: the piggy bank is refunded share for share (refundOf), nobody gets a boost. */
  cancel(): void {
    if (this.boosts !== null) return;
    this.cancelled = true;
    this.boosts = new Map([...this.players.keys()].map(a => [a, 0]));
  }

  /** What a cancelled battle gives back from the piggy bank to `address`, micro USDC. */
  refundOf(address: string): number {
    const p = this.players.get(address);
    return this.cancelled && p ? this.piggyPerTicket * p.tickets : 0;
  }

  /** Full time: survivors are topped up, the piggy bank is split into boosts. */
  finish(isSurvivor: (address: string) => boolean): void {
    if (this.boosts !== null) return;
    const addresses = [...this.players.keys()];
    this.survivors = new Set(addresses.filter(isSurvivor));
    for (const a of this.survivors) {
      const p = this.players.get(a)!;
      p.points = Math.max(p.points, p.tickets * this.rateSum);
    }
    this.boosts = this.split(a => this.players.get(a)!.points);
  }

  private split(pointsOf: (address: string) => number): Map<string, number> {
    const addresses = [...this.players.keys()];
    const pts = addresses.map(pointsOf);
    const tickets = addresses.map(a => this.players.get(a)!.tickets);
    const cap = tickets.map(t => t * this.ticketMicro);
    const all = addresses.map(() => true);
    const byPoints = pts.some(x => x > 0);
    let {alloc, rest} = waterfill(this.piggyMicro, byPoints ? pts : tickets, cap, all);
    if (byPoints && rest > 1e-9) {
      const second = waterfill(rest, tickets, cap.map((c, i) => c - alloc[i]!), pts.map(x => x <= 0));
      alloc = alloc.map((x, i) => x + second.alloc[i]!);
    }
    return new Map(addresses.map((a, i) => [a, alloc[i]!]));
  }

  /** Boost of `address` (micro USDC): the full-time split, or the split if the match ended now. */
  boostOf(address: string, isAlive: (address: string) => boolean): number {
    if (!this.players.has(address)) return 0;
    if (this.boosts) return this.boosts.get(address) ?? 0;
    return this.split(a => this.points(a, isAlive)).get(address) ?? 0;
  }

  view(address: string): KopPlayerView | null {
    const p = this.players.get(address);
    if (!p) return null;
    return Object.freeze({tickets: p.tickets, points: p.points, roundPoints: new Map(p.roundPoints), linePicks: new Map(p.linePicks)});
  }

  get finished(): boolean {
    return this.boosts !== null;
  }

  /** Total boost money allocated at full time (equals the piggy bank up to rounding). */
  allocated(): number {
    return this.boosts ? [...this.boosts.values()].reduce((s, x) => s + x, 0) : 0;
  }
}
