// MODEL source: the same BattleSnapshot the chain source reads, built in memory. Not on chain:
// a scripted match (the FP039 journal on the compressed schedule), simulated players with one to
// three tickets drawn from a seeded PRNG (who, like real players, never see the journal answer) and
// a fake signer for the local player (one ticket). The rules are programs/battle/src/logic.rs: the
// same refusals in the same order, the program's histogram application (model/rules.ts applyRound)
// on ticket and wallet histograms, and next to it a direct per-player model of rule s1_h2; every
// applied round must agree between the two, or the engine throws.
import {BATTLE_DISCRIMINATOR, ENTRY_DISCRIMINATOR} from '@flashpoint/client/battle/generated';
import {deriveBirths, parseJournal, schedule, type DriverAction, type TimedBirth} from '@flashpoint/client/battle/journal';
import {KOP_DEFAULTS, KopLedger, type KopRoundResult} from '../model/kop';
import {syncLives} from '../model/lives';
import {CELLS, MAX_LIVES, MAX_OPEN, MAX_OUTCOMES, REASON, START_LIVES, applyRound, bonusEligible, cell, inCanonicalOrder, majority, roundFee, split, type Reason} from '../model/rules';
import {
  BATTLE_STATE,
  CANCEL_REASON,
  FREE_SLOT,
  HALFTIME_STEP,
  MATCH_TIMEOUT_SECS,
  MAX_DELTA_SECS,
  MAX_PLAYERS,
  MAX_ROUNDS,
  MAX_STEPS,
  MAX_WINDOW_SECS,
  MIN_PLAYERS,
  MIN_WINDOW_SECS,
  ROUND_STATUS,
  START_TIMEOUT_SECS,
  type Address,
  type BattleAccount,
  type BattleActions,
  type BattleSnapshot,
  type BattleSource,
  type ChainAddress,
  type EntryAccount,
  type OpResult,
  type OpView,
  type RoundAccount,
  type SourceState,
} from './types';

// ----------------------------------------------------------------------------- program model

/** A program refusal, named as in programs/battle/src/lib.rs `BattleError` (or a client-side check). */
export class ProgramError extends Error {
  constructor(readonly code: string) {
    super(code);
    this.name = 'ProgramError';
  }
}
const refuse = (code: string): never => {
  throw new ProgramError(code);
};
const U32_MAX = 0xffff_ffff;
const U64_MAX = (1n << 64n) - 1n;
const NO_PICKS: readonly number[] = Object.freeze(new Array<number>(MAX_OPEN).fill(0));
/** MODEL labels stand in for Pubkeys in the account fields; they are never sent anywhere. */
const asChainAddress = (label: string) => label as ChainAddress;

/** logic.rs `Params`, times in unix seconds. */
export type ModelParams = Readonly<{
  battleId: bigint;
  matchId: Uint8Array;
  rulesHash: Uint8Array;
  entryAmount: bigint;
  minPlayers: number;
  joinDeadline: number;
  windowSecs: number;
  deltaSecs: number;
}>;

type MRound = {
  openTs: number; windowEnd: number; eventTs: number; fee: bigint; tally: [number, number, number];
  kind: number; team: number; outcomes: number; crossesHalf: number; slot: number; status: number;
  majority: number; winner: number; reason: number; answerHalf: number; causeSeq: number; openHalf: number; bonus: number;
};
/**
 * One player (wallet, one Entry) holding `tickets`. `lives` is the per-player truth of the direct
 * model; `entryLives`/`cursor` are the Entry account, synced lazily as the program does.
 */
type MPlayer = {address: Address; tickets: number; lives: number; entryLives: number; cursor: number; picks: number[]; claimed: boolean; refunded: boolean};

/** logic.rs `Applied`: knock-outs in tickets and in wallets, and whether the round gave its bonus life. */
export type Applied = Readonly<{k: number; reason: Reason; knockedOut: number; knockedOutWallets: number; fee: bigint; majority: number; winner: number; bonus: boolean}>;

const emptyRound = (): MRound => ({
  openTs: 0, windowEnd: 0, eventTs: 0, fee: 0n, tally: [0, 0, 0], kind: 0, team: 0, outcomes: 0, crossesHalf: 0,
  slot: 0, status: 0, majority: 0, winner: 0, reason: 0, answerHalf: 0, causeSeq: 0, openHalf: 0, bonus: 0,
});

/**
 * Battle state transitions mirroring logic.rs: create, join, add_tickets, start, open_round,
 * close_window, submit_pick, resolve_round, halftime, end_match, finalize, claim_prize, cancel,
 * refund. The Battle counters (`tickets`, `alive` in tickets, `aliveWallets`, `hist`,
 * `histWallets`, `claimed` and `refunded` in tickets) move as on chain. Money is bigint micro USDC;
 * `vault` is the token balance the program holds.
 */
export class ModelEngine {
  readonly params: ModelParams;
  state: number = BATTLE_STATE.joining;
  phase = 0;
  pot = 0n;
  feeTotal = 0n;
  prize = 0n;
  dust = 0n;
  startedAt = 0;
  endedAt = 0;
  lastEventTs = 0;
  /** Battle.last_round_plus_one: 1 + the last applied round, 0 before the first. */
  lastRoundPlusOne = 0;
  /** Battle.tickets: tickets bought. */
  tickets = 0;
  /** Battle.alive: alive tickets. */
  alive = 0;
  /** Battle.alive_wallets: alive players. */
  aliveWallets = 0;
  /** Battle.claimed and Battle.refunded: tickets paid a prize, tickets refunded. */
  claimed = 0;
  refunded = 0;
  cancelReason = 0;
  vault = 0n;
  /** Battle.hist (alive tickets) and Battle.hist_wallets (alive players) per cell. */
  readonly hist: number[] = new Array<number>(CELLS).fill(0);
  readonly histWallets: number[] = new Array<number>(CELLS).fill(0);
  readonly rounds: MRound[] = [];
  readonly steps: number[] = [];
  readonly slots: number[] = new Array<number>(MAX_OPEN).fill(FREE_SLOT);
  readonly players: MPlayer[] = [];
  private readonly byAddress = new Map<Address, MPlayer>();

  /**
   * `bonusLife`: rule s1_h2, the second-half bonus life, as the deployed program plays it. The operator removed it
   * from Royal Battle on 2026-12-09: the arena runs without it (one life for the match); the program keeps it until
   * its redeploy after the Perps results, so the full MODEL screen and the devnet checks keep it too.
   */
  constructor(params: ModelParams, now: number, readonly bonusLife = true) {
    if (params.entryAmount <= 0n) refuse('InvalidEntryAmount');
    if (!(params.minPlayers >= MIN_PLAYERS && params.minPlayers <= MAX_PLAYERS)) refuse('InvalidMinPlayers');
    if (params.joinDeadline <= now) refuse('InvalidDeadline');
    if (!(params.windowSecs >= MIN_WINDOW_SECS && params.windowSecs <= MAX_WINDOW_SECS) || !(params.deltaSecs >= 0 && params.deltaSecs <= MAX_DELTA_SECS)) refuse('InvalidWindow');
    if (params.entryAmount > U64_MAX) throw new RangeError('entry_amount is a u64');
    if (params.matchId.length !== 32 || params.rulesHash.length !== 32) throw new RangeError('match_id and rules_hash are 32 bytes');
    this.params = params;
  }

  get openCount(): number {
    return this.slots.filter(s => s !== FREE_SLOT).length;
  }

  player(address: Address): MPlayer | undefined {
    return this.byAddress.get(address);
  }

  private need(address: Address): MPlayer {
    // The Entry PDA does not exist: Anchor's account check fails before the handler runs.
    return this.byAddress.get(address) ?? refuse('NoEntry');
  }

  private openPicks(p: MPlayer): number[] {
    return this.slots.map(k => (k === FREE_SLOT ? 0 : p.picks[k]!));
  }

  /** logic::entry_cell: the Entry's cell by its synced lives and its picks in the open slots. */
  private entryCell(p: MPlayer): number {
    return cell(p.entryLives, this.openPicks(p));
  }

  /** logic::check_joining. */
  private checkJoining(now: number): void {
    if (this.state !== BATTLE_STATE.joining) refuse('NotJoining');
    if (now >= this.params.joinDeadline) refuse('JoinClosed');
  }

  /** logic::buy_tickets: count `tickets` more in the "no picks" cell and return their price. */
  private buyTickets(tickets: number): bigint {
    if (tickets === 0) refuse('InvalidTickets');
    const total = this.tickets + tickets;
    if (total > U32_MAX) refuse('BattleFull');
    if (BigInt(total) * this.params.entryAmount > U64_MAX) refuse('BattleFull');
    this.tickets = total;
    this.alive += tickets;
    this.hist[cell(START_LIVES, NO_PICKS)]! += tickets;
    return BigInt(tickets) * this.params.entryAmount;
  }

  /** logic::join: a new entry with `tickets` tickets and one life; returns the price paid into the vault. */
  join(address: Address, tickets: number, now: number): bigint {
    if (!Number.isInteger(tickets) || tickets < 0 || tickets > U32_MAX) throw new RangeError('tickets is a u32');
    // The Entry PDA already exists: Anchor's init fails before the handler runs.
    if (this.byAddress.has(address)) refuse('AlreadyJoined');
    this.checkJoining(now);
    if (this.players.length >= MAX_PLAYERS) refuse('BattleFull');
    const amount = this.buyTickets(tickets);
    this.aliveWallets += 1;
    this.histWallets[cell(START_LIVES, NO_PICKS)]! += 1;
    const p: MPlayer = {address, tickets, lives: START_LIVES, entryLives: START_LIVES, cursor: 0, picks: new Array<number>(MAX_ROUNDS).fill(0), claimed: false, refunded: false};
    this.players.push(p);
    this.byAddress.set(address, p);
    this.vault += amount;
    return amount;
  }

  /** logic::add_tickets: more tickets for a joined entry until the join deadline; returns the price. */
  addTickets(address: Address, tickets: number, now: number): bigint {
    if (!Number.isInteger(tickets) || tickets < 0 || tickets > U32_MAX) throw new RangeError('tickets is a u32');
    const p = this.need(address);
    this.checkJoining(now);
    if (p.tickets + tickets > U32_MAX) refuse('BattleFull');
    const amount = this.buyTickets(tickets);
    p.tickets += tickets;
    this.vault += amount;
    return amount;
  }

  /** Anyone starts after the deadline; too few players (wallets) cancels instead. Returns whether it started. */
  start(now: number): boolean {
    if (this.state !== BATTLE_STATE.joining) refuse('NotJoining');
    if (now < this.params.joinDeadline) refuse('JoinStillOpen');
    if (this.players.length < this.params.minPlayers) {
      this.state = BATTLE_STATE.cancelled;
      this.cancelReason = CANCEL_REASON.tooFewPlayers;
      return false;
    }
    const pot = BigInt(this.tickets) * this.params.entryAmount;
    if (pot > U64_MAX) refuse('Overflow');
    this.pot = pot;
    this.state = BATTLE_STATE.live;
    this.phase = 1;
    this.startedAt = now;
    return true;
  }

  /** `causeSeq` is the journal seq of the causing event (u16, informational: no rule reads it). */
  openRound(causeSeq: number, kind: number, team: number, outcomes: number, crossesHalf: boolean, now: number): number {
    if (!Number.isInteger(causeSeq) || causeSeq < 0 || causeSeq > 0xffff) throw new RangeError('cause_seq is a u16');
    if (this.state !== BATTLE_STATE.live) refuse('NotLive');
    if (!(outcomes >= 2 && outcomes <= MAX_OUTCOMES)) refuse('InvalidOutcomes');
    const k = this.rounds.length;
    if (k >= MAX_ROUNDS) refuse('TooManyRounds');
    const slot = this.slots.indexOf(FREE_SLOT);
    if (slot < 0) refuse('TooManyOpenRounds');
    this.rounds.push({
      ...emptyRound(), openTs: now, windowEnd: now + this.params.windowSecs, kind, team, outcomes, crossesHalf: crossesHalf ? 1 : 0,
      slot, status: ROUND_STATUS.open, causeSeq, openHalf: this.phase,
    });
    this.slots[slot] = k;
    return k;
  }

  private openRoundMut(k: number): MRound {
    const r = this.rounds[k];
    if (!r || r.status !== ROUND_STATUS.open) return refuse('RoundNotOpen');
    return r;
  }

  closeWindow(k: number, now: number): void {
    if (this.state !== BATTLE_STATE.live) refuse('NotLive');
    const r = this.openRoundMut(k);
    if (now >= r.windowEnd) refuse('WindowClosed');
    r.windowEnd = now;
  }

  /** logic::sync on the player's Entry; the replay must equal the per-player truth. */
  private sync(p: MPlayer): void {
    const synced = syncLives({lives: p.entryLives, cursor: p.cursor, picks: p.picks}, {steps: this.steps, stepsLen: this.steps.length, rounds: this.rounds});
    p.entryLives = synced.lives;
    p.cursor = synced.cursor;
    if (p.entryLives !== p.lives) throw new Error(`model invariant: replayed lives ${p.entryLives} differ from the model's ${p.lives} for ${p.address}`);
  }

  /** logic::submit_pick: the pick is every ticket's, in the tally and the ticket histogram; the entry moves once in the wallet histogram. */
  submitPick(address: Address, k: number, outcome: number, now: number): void {
    const p = this.need(address);
    if (this.state !== BATTLE_STATE.live) refuse('NotLive');
    const r = this.openRoundMut(k);
    if (now >= r.windowEnd) refuse('WindowClosed');
    if (!Number.isInteger(outcome) || outcome < 1 || outcome > r.outcomes) refuse('InvalidOutcome');
    this.sync(p);
    if (p.entryLives === 0) refuse('PlayerOut');
    if (p.picks[k] !== 0) refuse('AlreadyPicked');
    const t = p.tickets;
    const from = this.entryCell(p);
    const picks = this.openPicks(p);
    picks[r.slot] = outcome;
    const to = cell(p.entryLives, picks);
    // checked_sub on chain: a cell short of the entry's tickets is Overflow, and nothing moves.
    if (this.hist[from]! < t || this.histWallets[from]! < 1) refuse('Overflow');
    p.picks[k] = outcome;
    this.hist[from]! -= t;
    this.hist[to]! += t;
    this.histWallets[from]! -= 1;
    this.histWallets[to]! += 1;
    r.tally[outcome - 1]! += t;
  }

  /** The histograms and counters must equal the per-player truth (engine.rs model check, every step). */
  private checkCrowd(): void {
    const tickets = new Array<number>(CELLS).fill(0), wallets = new Array<number>(CELLS).fill(0);
    let alive = 0, aliveWallets = 0;
    for (const p of this.players) {
      if (p.lives === 0) continue;
      const c = cell(p.lives, this.openPicks(p));
      tickets[c]! += p.tickets;
      wallets[c]! += 1;
      alive += p.tickets;
      aliveWallets += 1;
    }
    const same = (a: readonly number[], b: readonly number[]) => a.every((x, i) => x === b[i]);
    if (alive !== this.alive || aliveWallets !== this.aliveWallets || !same(tickets, this.hist) || !same(wallets, this.histWallets)) {
      throw new Error('model invariant: the histograms differ from the per-player model');
    }
  }

  resolveRound(k: number, winner: number, eventTs: number, answerHalf: number, now: number, tieRand: () => bigint): Applied {
    if (this.state !== BATTLE_STATE.live) refuse('NotLive');
    if (answerHalf !== this.phase) refuse('WrongHalf');
    if (eventTs > now) refuse('EventTimeOutOfOrder');
    if (this.steps.length >= MAX_STEPS) refuse('Overflow');
    const r = this.openRoundMut(k);
    if (!inCanonicalOrder(this.lastEventTs, this.lastRoundPlusOne, eventTs, k)) refuse('EventTimeOutOfOrder');
    if (now < r.windowEnd) refuse('WindowOpen');
    if (winner > r.outcomes) refuse('InvalidOutcome');
    const inFirstWindow = eventTs < r.openTs + this.params.windowSecs + this.params.deltaSecs;
    const w = winner !== 0 && !inFirstWindow ? winner : null;
    const tally = [...r.tally];
    const m = majority(tally, r.outcomes, tieRand);
    // Rule s1_h2: only a round whose window opened in the second half can give a life (none without bonusLife).
    const eligible = this.bonusLife && r.openHalf === 2 && w !== null && bonusEligible(tally, w);

    // Direct per-player model, as the rules read: players alive now; a skip follows the majority.
    const alive = this.players.filter(p => p.lives > 0);
    const eff = (p: MPlayer) => p.picks[k] || m || 0;
    const counted = w !== null && m !== null && alive.length > 1 && alive.some(p => eff(p) === w);
    const bonusDirect = this.bonusLife && counted && r.openHalf === 2 && 3 * tally[w! - 1]! < tally.reduce((x, y) => x + y, 0);
    let outTickets = 0, outWallets = 0;
    if (counted) {
      for (const p of alive) {
        if (eff(p) !== w) {
          p.lives -= 1;
          if (p.lives === 0) {
            outTickets += p.tickets;
            outWallets += 1;
          }
        } else if (bonusDirect && p.picks[k] === w) {
          p.lives = MAX_LIVES;
        }
      }
    }

    // The program's histogram application.
    const crowd = {tickets: this.hist, wallets: this.histWallets, alive: this.alive, aliveWallets: this.aliveWallets};
    const out = applyRound(crowd, r.slot, m, w, eligible);
    this.alive = crowd.alive;
    this.aliveWallets = crowd.aliveWallets;
    const bonus = out.reason === REASON.counted && eligible;
    if ((out.reason === REASON.counted) !== counted || bonus !== bonusDirect || out.tickets !== outTickets || out.wallets !== outWallets) {
      throw new Error(`model invariant: round ${k} counted=${counted} bonus=${bonusDirect} out=${outTickets}/${outWallets}, histogram ${out.reason} bonus=${bonus} out=${out.tickets}/${out.wallets}`);
    }
    const fee = counted ? roundFee(this.pot) : 0n;
    this.pot -= fee;
    this.feeTotal += fee;
    Object.assign(r, {status: ROUND_STATUS.applied, eventTs, answerHalf, majority: m ?? 0, winner: w ?? 0, reason: out.reason, fee, bonus: bonus ? 1 : 0});
    this.slots[r.slot] = FREE_SLOT;
    this.steps.push(k);
    this.lastEventTs = eventTs;
    this.lastRoundPlusOne = k + 1;
    this.checkCrowd();
    return Object.freeze({k, reason: out.reason, knockedOut: out.tickets, knockedOutWallets: out.wallets, fee, majority: m ?? 0, winner: w ?? 0, bonus});
  }

  /** logic::halftime: the second half begins; lives do not change (rule s1_h2). */
  halftime(): void {
    if (this.state !== BATTLE_STATE.live) refuse('NotLive');
    if (this.phase !== 1) refuse('WrongHalf');
    if (this.slots.some(k => k !== FREE_SLOT && this.rounds[k]!.crossesHalf === 0)) refuse('FirstHalfRoundOpen');
    if (this.steps.length >= MAX_STEPS) refuse('Overflow');
    this.phase = 2;
    this.steps.push(HALFTIME_STEP);
  }

  endMatch(now: number): void {
    if (this.state !== BATTLE_STATE.live) refuse('NotLive');
    if (this.phase !== 2) refuse('WrongHalf');
    if (this.openCount !== 0) refuse('RoundsStillOpen');
    this.state = BATTLE_STATE.ended;
    this.endedAt = now;
  }

  /** Anyone fixes the prize per surviving ticket after full time: prize * alive tickets + dust + fees must equal the tickets bought. */
  finalize(): Readonly<{prize: bigint; dust: bigint}> {
    if (this.state !== BATTLE_STATE.ended) refuse('NotEnded');
    const s = split(this.pot, this.alive) ?? refuse('NoSurvivors');
    const entries = BigInt(this.tickets) * this.params.entryAmount;
    const paid = s.prize * BigInt(this.alive) + s.dust + this.feeTotal;
    if (entries > U64_MAX || paid > U64_MAX) refuse('Overflow');
    if (paid !== entries) refuse('MoneyNotConserved');
    this.prize = s.prize;
    this.dust = s.dust;
    this.state = BATTLE_STATE.final;
    return s;
  }

  /** logic::claim_prize: prize x the entry's tickets, never more prizes than surviving tickets. */
  claimPrize(address: Address): bigint {
    const p = this.need(address);
    if (this.state !== BATTLE_STATE.final) refuse('NotFinal');
    this.sync(p);
    if (p.entryLives === 0) refuse('PlayerOut');
    if (p.claimed) refuse('AlreadyClaimed');
    const claimed = this.claimed + p.tickets;
    if (claimed > U32_MAX || claimed > this.alive) refuse('MoneyNotConserved');
    const amount = this.prize * BigInt(p.tickets);
    if (amount > U64_MAX) refuse('Overflow');
    p.claimed = true;
    this.claimed = claimed;
    this.vault -= amount;
    return amount;
  }

  /**
   * logic::cancel: the keeper cancels before full time with a match reason; anyone after a timeout.
   * Accrued fees never left the vault, so the pot is the tickets again.
   */
  cancel(byKeeper: boolean, reason: number, now: number): void {
    const timedOut = this.state === BATTLE_STATE.joining ? now >= this.params.joinDeadline + START_TIMEOUT_SECS
      : this.state === BATTLE_STATE.live ? now >= this.startedAt + MATCH_TIMEOUT_SECS
      : refuse('CannotCancel');
    let why: number;
    if (byKeeper) {
      if (reason !== CANCEL_REASON.matchCancelled && reason !== CANCEL_REASON.matchAbandoned) refuse('InvalidCancelReason');
      why = reason;
    } else if (timedOut) {
      why = CANCEL_REASON.timeout;
    } else {
      return refuse('CannotCancel');
    }
    this.pot += this.feeTotal;
    this.feeTotal = 0n;
    this.state = BATTLE_STATE.cancelled;
    this.cancelReason = why;
  }

  /** logic::refund: entry_amount x the entry's tickets, once; never more tickets refunded than bought. */
  refund(address: Address): bigint {
    const p = this.need(address);
    if (this.state !== BATTLE_STATE.cancelled) refuse('NotCancelled');
    if (p.refunded) refuse('AlreadyRefunded');
    const refunded = this.refunded + p.tickets;
    if (refunded > U32_MAX || refunded > this.tickets) refuse('MoneyNotConserved');
    const amount = this.params.entryAmount * BigInt(p.tickets);
    p.refunded = true;
    this.refunded = refunded;
    this.vault -= amount;
    return amount;
  }

  /** The Battle account in the generated layout (getBattleDecoder decodes the same object). */
  battleAccount(mint: Address, vault: Address): BattleAccount {
    const rounds: RoundAccount[] = Array.from({length: MAX_ROUNDS}, (_, k) => {
      const r = this.rounds[k] ?? emptyRound();
      return Object.freeze({
        openTs: BigInt(r.openTs), windowEnd: BigInt(r.windowEnd), eventTs: BigInt(r.eventTs), fee: r.fee, tally: Object.freeze([...r.tally]) as number[],
        kind: r.kind, team: r.team, outcomes: r.outcomes, crossesHalf: r.crossesHalf, slot: r.slot, status: r.status,
        majority: r.majority, winner: r.winner, reason: r.reason, answerHalf: r.answerHalf, pad: new Uint8Array(2),
        causeSeq: r.causeSeq, openHalf: r.openHalf, bonus: r.bonus, reserved: new Uint8Array(4),
      });
    });
    const p = this.params;
    return Object.freeze({
      discriminator: BATTLE_DISCRIMINATOR, battleId: p.battleId, entryAmount: p.entryAmount, pot: this.pot, feeTotal: this.feeTotal, prize: this.prize, dust: this.dust,
      joinDeadline: BigInt(p.joinDeadline), startedAt: BigInt(this.startedAt), endedAt: BigInt(this.endedAt), lastEventTs: BigInt(this.lastEventTs),
      windowSecs: BigInt(p.windowSecs), deltaSecs: BigInt(p.deltaSecs), mint: asChainAddress(mint), vault: asChainAddress(vault),
      matchId: p.matchId.slice(), rulesHash: p.rulesHash.slice(),
      players: this.players.length, alive: this.alive, minPlayers: p.minPlayers, claimed: this.claimed, refunded: this.refunded,
      aliveWallets: this.aliveWallets, tickets: this.tickets, pad32: 0,
      state: this.state, phase: this.phase, roundsLen: this.rounds.length, stepsLen: this.steps.length, openCount: this.openCount,
      bump: 0, vaultBump: 0, feeWithdrawn: 0,
      steps: Uint8Array.from({length: MAX_STEPS}, (_, i) => this.steps[i] ?? 0), slots: Uint8Array.from(this.slots),
      cancelReason: this.cancelReason, lastRoundPlusOne: this.lastRoundPlusOne, pad8: new Uint8Array(2),
      rounds: Object.freeze(rounds) as RoundAccount[], hist: Object.freeze([...this.hist]) as number[], histWallets: Object.freeze([...this.histWallets]) as number[],
    });
  }

  /** The player's Entry account as stored: lives only as of `cursor`. */
  entryAccount(battle: Address, address: Address): EntryAccount | null {
    const p = this.byAddress.get(address);
    if (!p) return null;
    return Object.freeze({
      discriminator: ENTRY_DISCRIMINATOR, battle: asChainAddress(battle), player: asChainAddress(address), lives: p.entryLives, cursor: p.cursor,
      claimed: p.claimed, refunded: p.refunded, bump: 0, picks: Uint8Array.from(p.picks), tickets: p.tickets,
    });
  }
}

// ----------------------------------------------------------------------------- MODEL source

/** Seeded uint32 PRNG (mulberry32): the same seed gives the same match. */
export function prng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return (t ^ (t >>> 14)) >>> 0;
  };
}

export type Timers = Readonly<{set(run: () => void, ms: number): unknown; clear(handle: unknown): void}>;

export type ModelOptions = Readonly<{
  /** Canonical journal bytes (fp-battle-journal-v1) and their sha256, which becomes Battle.match_id. */
  journalText: string;
  journalSha256: string;
  seed?: number;
  /** Simulated players besides the local one. */
  players?: number;
  entryAmount?: bigint;
  minPlayers?: number;
  /** Lobby length: the join deadline (= kickoff) is this many seconds after creation. */
  joinLeadS?: number;
  windowS?: number;
  /** windowS + deltaS is the first-window void threshold; the default keeps the chain default 60 + 10 = 70 s. */
  deltaS?: number;
  /** Simulated "anyone" finalizes this long after full time unless the local player did. */
  autoFinalizeS?: number;
  /** Chance that a simulated player skips a round. */
  skipRate?: number;
  /** Chain seconds per wall second. */
  speed?: number;
  /** Wall ms before the fake signer's operation lands; 0 lands at once. */
  latencyMs?: number;
  now?: () => number;
  /** null: no timers, the caller drives time with advance(). */
  timers?: Timers | null;
  /** Chain unix seconds at creation (default: wall time). */
  startUnix?: number;
  /** The local player's address; null starts as a spectator. */
  player?: Address | null;
  /** Tickets the local player joins with (1 to 1,000,000; default MODEL_PLAYER_TICKETS). */
  playerTickets?: number;
  /** 'whales': the simulated crowd mixes small players, mid-size and whales (crowdTickets); default 1-3 each. */
  crowd?: 'default' | 'whales';
  /** Rule s1_h2, the second-half bonus life (ModelEngine.bonusLife); default true, as the deployed program. */
  bonusLife?: boolean;
  /**
   * Piggy bank -> boost (model/kop.ts, decision 2026-12-07): `entryAmount` is the battle seat and the
   * ticket costs seat / (1 - lam); out players keep answering for points. Off unless set; it never
   * changes a battle result or a draw of the crowd stream (out answers use their own PRNG).
   */
  kop?: boolean;
  /** Share of simulated knocked-out players who keep answering for the piggy bank (ASSUMPTION). */
  kopStay?: number;
}>;

export const MODEL_DEFAULTS = Object.freeze({
  seed: 39, players: 23, entryAmount: 5_000_000n, minPlayers: 2, joinLeadS: 45, windowS: 15, deltaS: 55,
  autoFinalizeS: 60, skipRate: 0.15, speed: 1, latencyMs: 0,
});
export const MODEL_BATTLE_ADDRESS = 'model-battle';
export const MODEL_PLAYER = 'model-player';
const MODEL_MINT = 'model-test-usdc';
const MODEL_VAULT = 'model-vault';

export type ModelRefusal = Readonly<{t: number; player: Address | null; action: string; error: string}>;
export type ModelInspection = Readonly<{
  players: readonly Readonly<{address: Address; tickets: number; lives: number; picks: readonly number[]; claimed: boolean; refunded: boolean}>[];
  vault: bigint;
  applied: readonly Applied[];
  refusals: readonly ModelRefusal[];
  pendingEvents: number;
}>;

/** The piggy bank as the local player sees it (MODEL only), rebuilt at every publish. */
export type KopState = Readonly<{
  /** Ticket price, its seat and piggy-bank shares, micro USDC. */
  ticketMicro: number;
  seatMicro: number;
  piggyPerTicket: number;
  /** Piggy bank of the match so far, micro USDC. */
  piggyMicro: number;
  /** Full time reached: boosts are fixed. */
  finished: boolean;
  /** The battle was cancelled: the piggy-bank share is refunded with the seat. */
  cancelled: boolean;
  results: readonly KopRoundResult[];
  /** The local player's points and boost; null for a spectator or before joining. */
  me: Readonly<{
    points: number;
    roundPoints: ReadonlyMap<number, number>;
    linePicks: ReadonlyMap<number, number>;
    /** Boost now (the split if the match ended now) or at full time, micro USDC. */
    boostMicro: number;
    /** Piggy-bank share refunded after a cancel, micro USDC (0 otherwise). */
    refundMicro: number;
    alive: boolean;
  }> | null;
}>;

export type KopHandle = Readonly<{
  get(): KopState;
  subscribe(listener: () => void): () => void;
  /** An out player's answer to round k for the piggy bank; false when not allowed. */
  linePick(k: number, outcome: number): boolean;
}>;

export type ModelBattle = Readonly<{
  source: BattleSource;
  /** The piggy bank (null unless `kop` is set). */
  kop: KopHandle | null;
  actions: BattleActions;
  /** Run every event due at the current clock (the only driver when `timers` is null). */
  advance(): void;
  /** Chain unix seconds now. */
  chainNow(): number;
  kickoffUnix: number;
  births: readonly TimedBirth[];
  inspect(): ModelInspection;
}>;

type Ev = {t: number; order: number; run: (t: number) => void};

function hexBytes(hex: string): Uint8Array {
  if (!/^[0-9a-f]{64}$/.test(hex)) throw new RangeError('journal sha256 must be 64 lowercase hex digits');
  return Uint8Array.from(hex.match(/../g)!, b => parseInt(b, 16));
}

/**
 * Weights of a simulated pick per outcome (in outcome order), fixed per round shape and never
 * derived from the journal answer: next goal [home, away, nobody] 2:2:1, a yes/no round 1:1. So
 * the tally shown once a window closes does not give the answer away, and skipping (taking the
 * majority) is as risky as it is for real players.
 */
export function crowdWeights(outcomes: number): readonly number[] {
  return outcomes === 3 ? [2, 2, 1] : Array.from({length: outcomes}, () => 1);
}

/** The 1-based outcome that `u` in [0, 1) selects from `weights`. */
export function weightedOutcome(weights: readonly number[], u: number): number {
  const total = weights.reduce((x, y) => x + y, 0);
  let x = u * total;
  for (let i = 0; i < weights.length; i += 1) {
    x -= weights[i]!;
    if (x < 0) return i + 1;
  }
  return weights.length;
}

/** The local MODEL player joins with one ticket. */
export const MODEL_PLAYER_TICKETS = 1;

/**
 * Tickets of a simulated player from a uniform draw `u` in [0, 1): one for 60 %, two for 25 %,
 * three for 15 %, so the tally, the majority and the bonus third weigh tickets as on chain.
 */
export function simulatedTickets(u: number): number {
  return u < 0.6 ? 1 : u < 0.85 ? 2 : 3;
}

/**
 * Tickets of a simulated player in a crowd with whales, from two uniform draws in [0, 1): 72 % small
 * (1-3 tickets), 23 % mid-size (10-300, log-uniform), 5 % whales (1,000-5,000, log-uniform).
 */
export function crowdTickets(u: number, v: number): number {
  if (u < 0.72) return 1 + Math.floor(v * 3);
  if (u < 0.95) return Math.round(10 * 30 ** v);
  return Math.round(1000 * 5 ** v);
}

function checkNumber(name: string, value: number, min: number, max = Number.MAX_SAFE_INTEGER, integer = true): void {
  if (!(value >= min && value <= max) || (integer && !Number.isInteger(value))) throw new RangeError(`${name} out of range`);
}

export function createModelBattle(options: ModelOptions): ModelBattle {
  const o = {...MODEL_DEFAULTS, ...options};
  checkNumber('players', o.players, 0, 10_000);
  checkNumber('joinLeadS', o.joinLeadS, 5, 3600);
  checkNumber('autoFinalizeS', o.autoFinalizeS, 0, 3600);
  checkNumber('skipRate', o.skipRate, 0, 1, false);
  checkNumber('speed', o.speed, 0.01, 10_000, false);
  checkNumber('latencyMs', o.latencyMs, 0, 60_000, false);
  const playerTickets = o.playerTickets ?? MODEL_PLAYER_TICKETS;
  checkNumber('playerTickets', playerTickets, 1, 1_000_000);
  const parsed = parseJournal(o.journalText);
  if (!parsed.ok) throw new RangeError(`journal refused: ${parsed.error.code} at ${parsed.error.path}`);
  const now = o.now ?? (() => Date.now());
  const timers: Timers | null = o.timers === undefined ? {set: (run, ms) => setTimeout(run, ms), clear: h => clearTimeout(h as ReturnType<typeof setTimeout>)} : o.timers;
  const startMs = now();
  const startUnix = o.startUnix ?? Math.floor(startMs / 1000);
  checkNumber('startUnix', startUnix, 0);
  const kickoff = startUnix + o.joinLeadS;

  const engine = new ModelEngine({
    battleId: 1n, matchId: hexBytes(o.journalSha256), rulesHash: new Uint8Array(32), entryAmount: o.entryAmount,
    minPlayers: o.minPlayers, joinDeadline: kickoff, windowSecs: o.windowS, deltaSecs: o.deltaS,
  }, startUnix, o.bonusLife ?? true);
  const derived = deriveBirths(parsed.journal, schedule(parsed.journal, 0), {window_s: o.windowS, delta_s: o.deltaS});
  const rand = prng(o.seed);
  const unit = () => rand() / 2 ** 32;
  const tieRand = () => BigInt(rand());
  // Piggy bank: its own ledger and PRNG, so the crowd stream and every battle result stay the same.
  const kopStay = o.kopStay ?? KOP_DEFAULTS.stay;
  checkNumber('kopStay', kopStay, 0, 1, false);
  const kop = o.kop ? new KopLedger(Math.round(Number(o.entryAmount) / (1 - KOP_DEFAULTS.lam))) : null;
  const kopRand = prng((o.seed ^ 0x5bd1e995) >>> 0);
  const kopUnit = () => kopRand() / 2 ** 32;
  /** Simulated knocked-out players: do they keep answering (drawn once, at the knock-out)? */
  const stays = new Map<Address, boolean>();

  // Event queue ordered by (chain second, insertion order).
  const queue: Ev[] = [];
  let order = 0;
  const at = (t: number, run: (t: number) => void) => {
    const ev = {t, order: order++, run};
    let i = queue.length;
    while (i > 0 && queue[i - 1]!.t > t) i -= 1;
    queue.splice(i, 0, ev);
  };
  const refusals: ModelRefusal[] = [];
  const applied: Applied[] = [];
  const attempt = (t: number, player: Address | null, action: string, run: () => void) => {
    try {
      run();
    } catch (e) {
      if (!(e instanceof ProgramError)) throw e;
      refusals.push(Object.freeze({t, player, action, error: e.code}));
    }
  };

  const simulated = Array.from({length: o.players}, (_, i) => `sim-${String(i + 1).padStart(3, '0')}`);
  for (const address of simulated) {
    const joinAt = startUnix + Math.floor(unit() * (o.joinLeadS - 1)), tickets = o.crowd === 'whales' ? crowdTickets(unit(), unit()) : simulatedTickets(unit());
    at(joinAt, t => attempt(t, address, 'join', () => {
      engine.join(address, tickets, t);
      kop?.join(address, tickets);
    }));
  }
  /** Simulated survivors claim (entrants refund) a few seconds after the battle settles. */
  const afterSettle = (t: number, action: 'claim' | 'refund') => {
    for (const address of simulated) {
      const p = engine.player(address);
      if (!p || (action === 'claim' && p.lives === 0)) continue;
      at(t + 1 + Math.floor(unit() * 20), s => attempt(s, address, action, () => (action === 'claim' ? engine.claimPrize(address) : engine.refund(address))));
    }
  };
  at(kickoff, t => attempt(t, null, 'start', () => {
    if (!engine.start(t)) {
      kop?.cancel();
      afterSettle(t, 'refund');
    }
  }));

  const simulatePicks = (k: number, t: number) => {
    const weights = crowdWeights(engine.rounds[k]!.outcomes);
    if (kop) {
      // Out players who stayed answer for the piggy bank only (hidden until the window closes).
      for (const address of simulated) {
        const p = engine.player(address);
        // A stayer answers every round (as the research model: no misses after a knock-out).
        if (!p || p.lives > 0 || !stays.get(address)) continue;
        kop.linePick(address, k, weightedOutcome(weights, kopUnit()));
      }
    }
    for (const address of simulated) {
      const p = engine.player(address);
      if (!p || p.lives === 0) continue;
      const skip = unit() < o.skipRate, choice = unit(), delay = Math.floor(unit() * o.windowS);
      if (skip) continue;
      const outcome = weightedOutcome(weights, choice);
      at(t + delay, s => attempt(s, address, 'pick', () => engine.submitPick(address, k, outcome, s)));
    }
  };
  const finalize = (t: number) => {
    engine.finalize();
    afterSettle(t, 'claim');
  };
  const drive = (a: DriverAction) => (t: number) => attempt(t, null, a.op, () => {
    // The driver stops once the battle is not live (cancelled before kickoff).
    if (engine.state !== BATTLE_STATE.live) refuse('NotLive');
    switch (a.op) {
      case 'open_round':
        simulatePicks(engine.openRound(a.cause_seq, a.kind, a.team, a.outcomes, a.crosses_half, t), t);
        return;
      case 'close_window':
        engine.closeWindow(a.k, t);
        return;
      case 'resolve_round':
        // A batch (one keeper transaction on chain) is adjacent in the plan at one `at`, so its
        // resolves run back to back in ascending k within one chain second.
        applied.push(engine.resolveRound(a.k, a.winner, kickoff + a.event_at, a.answer_half, t, tieRand));
        if (kop) {
          kop.resolve(a.k, applied[applied.length - 1]!.winner, address => engine.player(address)?.picks[a.k] ?? 0);
          for (const address of simulated) {
            const p = engine.player(address);
            if (p && p.lives === 0 && !stays.has(address)) stays.set(address, kopUnit() < kopStay);
          }
        }
        return;
      case 'halftime':
        engine.halftime();
        return;
      case 'end_match':
        engine.endMatch(t);
        kop?.finish(address => (engine.player(address)?.lives ?? 0) > 0);
        at(t + o.autoFinalizeS, s => attempt(s, null, 'finalize', () => {
          if (engine.state === BATTLE_STATE.ended) finalize(s);
        }));
        return;
    }
  });
  for (const a of derived.plan) at(kickoff + a.at, drive(a));

  // ---- clock, snapshot, notifications
  const chainExact = () => startUnix + ((now() - startMs) / 1000) * o.speed;
  const chainSec = () => Math.floor(chainExact());
  let player: Address | null = o.player === undefined ? MODEL_PLAYER : o.player;
  const listeners = new Set<() => void>();
  let ops: readonly OpView[] = Object.freeze([]);
  let state: SourceState = {status: 'loading'};
  let timer: unknown = null;
  let disposed = false;

  const snapshot = (): BattleSnapshot => {
    const exact = chainExact(), unix = Math.floor(exact), wall = now();
    const slot = BigInt(Math.floor((exact - startUnix) * 2.5));
    return Object.freeze({
      battleAddress: MODEL_BATTLE_ADDRESS, battle: engine.battleAccount(MODEL_MINT, MODEL_VAULT),
      entry: player ? engine.entryAccount(MODEL_BATTLE_ADDRESS, player) : null,
      clock: Object.freeze({unix: BigInt(unix), slot, observedAtMs: wall - ((exact - unix) * 1000) / o.speed, rate: o.speed}),
      contextSlot: slot, fetchedAtMs: wall, source: 'model' as const,
    });
  };
  const emit = () => {
    for (const l of [...listeners]) l();
  };
  const isAlive = (address: string) => (engine.player(address)?.lives ?? 0) > 0;
  const kopSnapshot = (): KopState => {
    const ledger = kop!;
    const view = player ? ledger.view(player) : null;
    return Object.freeze({
      ticketMicro: ledger.ticketMicro, seatMicro: ledger.seatPerTicket, piggyPerTicket: ledger.piggyPerTicket,
      piggyMicro: ledger.piggyMicro, finished: ledger.finished, cancelled: ledger.cancelled, results: Object.freeze([...ledger.results]),
      me: view && player ? Object.freeze({
        points: ledger.points(player, isAlive), roundPoints: view.roundPoints, linePicks: view.linePicks,
        boostMicro: ledger.boostOf(player, isAlive), refundMicro: ledger.refundOf(player), alive: isAlive(player),
      }) : null,
    });
  };
  let kopState: KopState | null = null;
  const publish = () => {
    state = Object.freeze({status: 'ready', snapshot: snapshot(), stale: false});
    if (kop) kopState = kopSnapshot();
    emit();
  };
  const schedule_ = () => {
    if (!timers || disposed) return;
    if (timer !== null) timers.clear(timer);
    timer = null;
    const next = queue[0];
    if (!next) return;
    timer = timers.set(() => {
      timer = null;
      advance();
    }, Math.max(0, Math.ceil(((next.t - chainExact()) * 1000) / o.speed)) + 1);
  };
  /**
   * Run due events; returns whether any ran. A snapshot is published after every event that
   * applies a step, so a reader sees each round's result on its own (eliminations are the alive
   * difference between consecutive snapshots, screen-state.ts `trackEliminations`).
   */
  const runDue = (): boolean => {
    const t = chainSec();
    let ran = false;
    while (queue.length > 0 && queue[0]!.t <= t) {
      const ev = queue.shift()!;
      const steps = engine.steps.length;
      ev.run(ev.t);
      ran = true;
      if (engine.steps.length !== steps) publish();
    }
    return ran;
  };
  function advance(): void {
    if (disposed) return;
    if (runDue() || state.status !== 'ready') publish();
    schedule_();
  }

  const setOp = (next: OpView) => {
    ops = Object.freeze([...ops.filter(x => x.id !== next.id), next]);
  };
  let opSeq = 0;
  const act = (action: OpView['action'], round: number | null, outcome: number | null, run: (address: Address, t: number) => void): Promise<OpResult> => {
    const id = `op-${++opSeq}`;
    const base = {id, action, round, outcome};
    setOp(Object.freeze({...base, status: 'pending', error: null}));
    emit();
    return new Promise<OpResult>((resolve, reject) => {
      const land = () => {
        try {
          runDue();
          if (player === null) refuse('NoWallet');
          run(player!, chainSec());
          setOp(Object.freeze({...base, status: 'confirmed', error: null}));
          resolve({ok: true, id});
        } catch (e) {
          if (!(e instanceof ProgramError)) {
            reject(e);
            return;
          }
          setOp(Object.freeze({...base, status: 'failed', error: e.code}));
          resolve({ok: false, id, error: e.code});
        }
        publish();
        schedule_();
      };
      if (o.latencyMs > 0 && timers) timers.set(land, o.latencyMs);
      else land();
    });
  };

  const source: BattleSource = {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    setPlayer(address) {
      player = address;
      publish();
    },
    async refresh() {
      runDue();
      publish();
      schedule_();
    },
    dispose() {
      disposed = true;
      if (timer !== null && timers) timers.clear(timer);
      timer = null;
      listeners.clear();
    },
  };
  const actions: BattleActions = {
    join: () => act('join', null, null, (address, t) => {
      engine.join(address, playerTickets, t);
      kop?.join(address, playerTickets);
    }),
    pick: (round, outcome) => act('pick', round, outcome, (address, t) => engine.submitPick(address, round, outcome, t)),
    claim: () => act('claim', null, null, address => engine.claimPrize(address)),
    refund: () => act('refund', null, null, address => engine.refund(address)),
    finalize: () => act('finalize', null, null, (_address, t) => finalize(t)),
    operations: () => ops,
    subscribe: source.subscribe,
  };

  const kopHandle: KopHandle | null = kop ? Object.freeze({
    get: () => kopState ?? (kopState = kopSnapshot()),
    subscribe: source.subscribe,
    linePick(k: number, outcome: number): boolean {
      runDue();
      const t = chainSec(), r = engine.rounds[k];
      const p = player ? engine.player(player) : undefined;
      // Only an out entry, in a round still open and before its window ends, with a valid outcome.
      // An entry that already picked round k in the battle (before it was knocked out) keeps that pick.
      if (!player || !p || p.lives > 0 || p.picks[k] !== 0 || !r || r.status !== ROUND_STATUS.open || t >= r.windowEnd) return false;
      if (!(Number.isInteger(outcome) && outcome >= 1 && outcome <= r.outcomes)) return false;
      const ok = kop.linePick(player, k, outcome);
      publish();
      schedule_();
      return ok;
    },
  }) : null;

  advance();
  return Object.freeze({
    source, kop: kopHandle, actions, advance, chainNow: chainSec, kickoffUnix: kickoff, births: derived.births,
    inspect: () => Object.freeze({
      players: engine.players.map(p => Object.freeze({address: p.address, tickets: p.tickets, lives: p.lives, picks: Object.freeze([...p.picks]), claimed: p.claimed, refunded: p.refunded})),
      vault: engine.vault, applied: Object.freeze([...applied]), refusals: Object.freeze([...refusals]), pendingEvents: queue.length,
    }),
  });
}
