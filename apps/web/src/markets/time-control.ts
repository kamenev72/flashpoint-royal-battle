import {useCallback, useSyncExternalStore} from 'react';
import type {MatchPeriod as ApiMatchPeriod, NativeTermsInput} from '@flashpoint/client';
import type {OutcomeRole} from './market-model';
import type {MarketEconomics} from './market-economics';

export const HALF_TIME_MINUTE = 45;
export const FULL_TIME_MINUTE = 90;
export const NEW_MARKET_WINDOW_MINUTES = 5;
/** MODEL only (operator 2026-10-25): sub-minute ticks per match minute of the scripted replay; `TimeSnapshot.tick` counts them. */
export const MODEL_TICKS_PER_MINUTE = 8;
/** One canonical MODEL tick validator for state keys and displayed entry cutoffs. */
export function modelTick(tick: number | undefined): number | null {
  const value = tick ?? 0;
  return Number.isSafeInteger(value) && value >= 0 && value < MODEL_TICKS_PER_MINUTE ? value : null;
}
/** Seconds into the minute of a sub-minute MODEL tick (0 at the stop itself). */
export function tickOffsetSeconds(tick: number | undefined): number {
  return tick !== undefined && Number.isSafeInteger(tick) && tick > 0 && tick < MODEL_TICKS_PER_MINUTE ? Math.floor(60 * tick / MODEL_TICKS_PER_MINUTE) : 0;
}
export type MatchPeriod = ApiMatchPeriod;
export type TimeSub = 'pre' | 'post' | null;
export type TimeAt = Readonly<{minute: number; sub: TimeSub}>;
export type MarketKind = 'next_goal' | 'equalizer';
export type PauseReason = 'answer_known' | 'var_review' | 'period_end';
export type ScriptMarket = Readonly<{
  marketId: string; kind: MarketKind; period: 1 | 2; birth: TimeAt; end: TimeAt;
  followRank: 0 | 1; question: string; terms: NativeTermsInput;
}>;
type MomentBase = Readonly<{id: string; at: TimeAt}>;
export type MatchMoment = MomentBase & (
  | Readonly<{kind: 'kickoff' | 'half_time' | 'full_time'}>
  | Readonly<{kind: 'goal'; side: 1 | 2; score: readonly [number, number]; valid: boolean; review: Readonly<{until: TimeAt}> | null}>
  | Readonly<{kind: 'var'; until: TimeAt; goalId: string}>
  | Readonly<{kind: 'birth'; marketId: string; family: MarketKind; period: 1 | 2; followRank: 0 | 1; question: string}>
  | Readonly<{kind: 'pause'; marketId: string; reason: PauseReason}>
  | Readonly<{kind: 'resume' | 'settle'; marketId: string}>
  | Readonly<{kind: 'entry'; marketId: string; entryId: string; outcomeIndex: number; outcomeLabel: string; role: OutcomeRole; tick?: number}>
);
export type TimeEntry = Readonly<{
  id: string; marketId: string; outcome: number; at: TimeAt; tick?: number;
  grossMicro: bigint; sharesQ64: bigint; curvePriceQ64: bigint;
}>;
export type TimeEntries = Readonly<{revision: number; entries: readonly TimeEntry[]}>;
export type TimeSnapshot = Readonly<{
  minute: number; sub: TimeSub; committed: TimeAt; period: MatchPeriod;
  score: readonly [number, number]; varActive: boolean;
  dragging: boolean; playing: boolean; follow: boolean; held: boolean; speed: 1 | 4;
  selectedMarketId: string | null; projectionSeq: string;
  /** MODEL only (operator 2026-10-25): sub-minute tick of the committed stop, 0 at the stop itself; absent means 0. */
  tick?: number;
}>;
/** A drag previews the whole stop (tick 0); malformed ticks never admit an entry. */
export function modelPreviewTick(snapshot: TimeSnapshot): number {
  const tick = modelTick(snapshot.tick);
  return tick === null ? -1 : snapshot.dragging ? 0 : tick;
}
export type SeekOptions = Readonly<{phase: 'drag' | 'commit'; sub?: Exclude<TimeSub, null>}>;
/** Source-owned freshness of the match clock (`MarketsProjection.freshness`, or the client's own timeout). */
export type TimeFreshness = 'fresh' | 'stale' | 'unknown';
/** `live`: in play, fresh, healthy; `paused`: VAR, half-time or a paused replay; `stale`: the clock stands on old data. */
export type TimeState = 'live' | 'paused' | 'stale' | 'unknown' | 'off';
/**
 * Read-only match time every reader may see: whole minutes and the period only, never seconds or an extrapolated tick.
 * `minute` is absolute elapsed match minutes (second half continues from 45); null when the source has no clock.
 */
export type TimeReading = Readonly<{minute: number | null; period: MatchPeriod | null; freshness: TimeFreshness; state: TimeState; ageMs: string | null}>;
/** Read-only time source: MODEL replay and the live projection both implement it; it carries no playback action. */
export type MatchTimeSource = Readonly<{subscribe: (listener: () => void) => () => void; getReading: () => TimeReading}>;
/** MODEL only: the scripted replay's read side (frame snapshot, script moments, entries, catalogue). */
export type ModelTimeline = Readonly<{
  subscribe: (listener: () => void) => () => void;
  getSnapshot: () => TimeSnapshot;
  getMoments: () => readonly MatchMoment[];
  getEntries: () => TimeEntries;
  markets: readonly ScriptMarket[];
  kickoffUnix: bigint;
  evidence: Readonly<{label: string; currency: string; wallet: string}>;
  /** MODEL only: engine economics of any born market at the committed stop, so every market row can show its prices. */
  economicsOf?: (marketId: string) => MarketEconomics | null;
}>;
/** MODEL only: replay playback. A live source never has one, so live UI cannot seek, play or step. */
export type PlaybackController = Readonly<{
  seek: (minute: number, options: SeekOptions) => void;
  stepMoment: (direction: 1 | -1) => void;
  play: () => void; pause: () => void; setSpeed: (speed: 1 | 4) => void;
  setFollow: (follow: boolean) => void;
  selectMarket: (id: string) => boolean;
  resetEntries: () => void; setHold: (held: boolean) => void;
  playbackStepMs?: Readonly<Record<1 | 4, number>>;
}>;
/** The MODEL replay: its timeline plus playback. */
export type MatchTimeControl = ModelTimeline & PlaybackController;
const modelReadings = new WeakMap<TimeSnapshot, TimeReading>();
/** MODEL frame as a read-only reading: scripted, so always fresh; it ticks only while the replay plays. */
export function modelReading(snapshot: TimeSnapshot): TimeReading {
  let reading = modelReadings.get(snapshot);
  if (!reading) {
    const inPlay = snapshot.period === 'first_half' || snapshot.period === 'second_half';
    const state: TimeState = !inPlay ? (snapshot.period === 'half_time' ? 'paused' : 'off') : snapshot.varActive || !snapshot.playing ? 'paused' : 'live';
    reading = Object.freeze({minute: snapshot.minute, period: snapshot.period, freshness: 'fresh', state, ageMs: null});
    modelReadings.set(snapshot, reading);
  }
  return reading;
}
/** Read-only view of a MODEL replay; the playback controller stays with its owner. */
export function modelTimeSource(control: Pick<ModelTimeline, 'subscribe' | 'getSnapshot'>): MatchTimeSource {
  return Object.freeze({subscribe: control.subscribe, getReading: () => modelReading(control.getSnapshot())});
}
/** `moments` (optional) lets Follow leave a market once it is decided/settled/ended; without it only births move the selection. */
type FollowInput = Readonly<{markets: readonly ScriptMarket[]; from: TimeAt; to: TimeAt; selectedId: string | null; follow: boolean; moments?: readonly MatchMoment[]}>;
type CueInput = Readonly<{markets: readonly ScriptMarket[]; moments: readonly MatchMoment[]; at: TimeAt; selectedId: string | null; windowMinutes?: number}>;
export function positionRank(at: TimeAt): number {
  if (!at || !Number.isInteger(at.minute) || at.minute < 0 || at.minute > FULL_TIME_MINUTE || (at.sub !== 'pre' && at.sub !== null && at.sub !== 'post')) {
    throw new RangeError('Invalid time position');
  }
  return at.minute * 3 + (at.sub === 'pre' ? 0 : at.sub === null ? 1 : 2);
}
export function minuteLabel(at: TimeAt): string {
  positionRank(at);
  return `${at.minute}′${at.sub === 'pre' ? ' (before)' : ''}`;
}
const MARKET_ID = /^[a-f0-9]{64}$/;
function validateMarkets(markets: readonly ScriptMarket[], selectedId: string | null): void {
  if (selectedId !== null && (typeof selectedId !== 'string' || !MARKET_ID.test(selectedId))) throw new RangeError('Invalid selected market id');
  const ids = new Set<string>();
  for (const market of markets) {
    if (!market || typeof market.marketId !== 'string' || !MARKET_ID.test(market.marketId) || ids.has(market.marketId)) throw new RangeError('Invalid or duplicate market id');
    if (market.kind !== 'next_goal' && market.kind !== 'equalizer') throw new RangeError('Invalid market kind');
    if (market.followRank !== 0 && market.followRank !== 1) throw new RangeError('Invalid market follow rank');
    positionRank(market.birth);
    ids.add(market.marketId);
  }
}
/** Catalogue order is the final tie-breaker; callers never mutate the catalogue. */
function newest(markets: readonly ScriptMarket[]): ScriptMarket | undefined {
  let best: ScriptMarket | undefined;
  for (const market of markets) {
    if (!best || positionRank(market.birth) > positionRank(best.birth) || (positionRank(market.birth) === positionRank(best.birth) && market.followRank < best.followRank)) best = market;
  }
  return best;
}
/** Original public horizon and closure known at the displayed frame; future engine stops stay private. */
export function scriptMarketWindowAt(market:Pick<ScriptMarket,'marketId'|'birth'|'period'>,moments:readonly MatchMoment[],at:TimeAt):Readonly<{fromMinute:number;toMinute:number;closedAt:TimeAt|null}>|null {
 const rank=positionRank(at),birth=positionRank(market.birth);if(rank<birth)return null;
 const toMinute=market.period===1?HALF_TIME_MINUTE:FULL_TIME_MINUTE;
 let closedAt:TimeAt|null=null;
 for(const moment of moments){
  if(!('marketId' in moment)||moment.marketId!==market.marketId)continue;
  const closes=moment.kind==='settle'||(moment.kind==='pause'&&moment.reason!=='var_review');if(!closes)continue;
  const known=positionRank(moment.at);if(known<birth||known>rank||moment.at.minute>toMinute)continue;
  if(closedAt===null||known<positionRank(closedAt))closedAt=moment.at;
 }
 return {fromMinute:market.birth.minute,toMinute,closedAt};
}
/** The full-match market: template `match_winner`, or a market born at 0′ that ends at 90′. */
export function isMainScriptMarket(market: Pick<ScriptMarket, 'kind' | 'birth' | 'end'>): boolean {
  return (market.kind as string) === 'match_winner' || (market.birth?.minute === 0 && market.end?.minute === FULL_TIME_MINUTE);
}
/** Answer known, period ended or settled at `rank` (a VAR pause resumes, so it never finishes a market); or its end has passed. */
export function marketFinishedAt(market: ScriptMarket, moments: readonly MatchMoment[], rank: number): boolean {
  if (market.end && rank >= positionRank(market.end)) return true;
  return moments.some(moment => 'marketId' in moment && moment.marketId === market.marketId && positionRank(moment.at) <= rank
    && (moment.kind === 'settle' || (moment.kind === 'pause' && moment.reason !== 'var_review')));
}
export function followTarget({markets, from, to, selectedId, follow, moments}: FollowInput): string | null {
  validateMarkets(markets, selectedId);
  const fromRank = positionRank(from), toRank = positionRank(to);
  const alive = markets.filter(market => positionRank(market.birth) <= toRank);
  if (alive.length === 0) return null;
  if (follow && toRank > fromRank) {
    const crossed = newest(alive.filter(market => positionRank(market.birth) > fromRank));
    if (crossed) return crossed.marketId;
    // Operator 2026-10-14 round 2 (6a): moving forward, a selected market that becomes decided/settled/ended hands over to
    // the newest still-open market (Q12 followRank tie-break), else the main market. Never on a backward move.
    const selected = moments ? alive.find(market => market.marketId === selectedId) : undefined;
    if (selected && moments && marketFinishedAt(selected, moments, toRank) && !marketFinishedAt(selected, moments, fromRank)) {
      const open = newest(alive.filter(market => market.marketId !== selected.marketId && !marketFinishedAt(market, moments, toRank)));
      const main = alive.find(market => market.marketId !== selected.marketId && isMainScriptMarket(market));
      return open?.marketId ?? main?.marketId ?? selected.marketId;
    }
  }
  return alive.find(market => market.marketId === selectedId)?.marketId ?? newest(alive)!.marketId;
}
export function newMarketCue({markets, moments, at, selectedId, windowMinutes = NEW_MARKET_WINDOW_MINUTES}: CueInput): string | null {
  validateMarkets(markets, selectedId);
  const atRank = positionRank(at);
  const candidates = markets.filter(market => market.marketId !== selectedId && positionRank(market.birth) <= atRank && at.minute < market.birth.minute + windowMinutes && !moments.some(moment => (moment.kind === 'pause' || moment.kind === 'settle') && moment.marketId === market.marketId && positionRank(moment.at) <= atRank));
  return newest(candidates)?.marketId ?? null;
}
function sequence(text: string): bigint | null {
  if (typeof text !== 'string' || text.length > 20 || !/^(0|[1-9][0-9]*)$/.test(text)) return null;
  const value = BigInt(text);
  return value <= 18446744073709551615n ? value : null;
}
export function seqAtLeast(current: string, target: string): boolean {
  const currentSeq = sequence(current);
  if (currentSeq === null) return false;
  const targetSeq = sequence(target);
  return targetSeq === null || currentSeq >= targetSeq;
}
export function termsIdentity(row: NativeTermsInput): string {
  return [row.market_id, row.terms_hash, row.question_key, row.original_terms.canonical_hex].join('|');
}
export function behind(snapshot: TimeSnapshot): boolean {
  if (!snapshot.dragging) return false;
  const preview = positionRank(snapshot), committed = positionRank(snapshot.committed);
  return preview < committed || preview === committed && (modelTick(snapshot.tick) ?? -1) !== 0;
}
const noSubscription = (_listener: () => void) => () => {};
/** Subscribe to a primitive so unrelated frame updates do not render a consumer. */
export function useTimeSelector<T extends string | number | boolean | null>(control: Pick<MatchTimeControl, 'subscribe' | 'getSnapshot'> | undefined, select: (snapshot: TimeSnapshot) => T, fallback: T): T {
  const getSelection = useCallback(() => control ? select(control.getSnapshot()) : fallback, [control, select, fallback]);
  return useSyncExternalStore(control?.subscribe ?? noSubscription, getSelection, getSelection);
}
const NO_READING: TimeReading = Object.freeze({minute: null, period: null, freshness: 'unknown', state: 'off', ageMs: null});
/** Subscribe to a read-only time source (MODEL or live). */
export function useTimeReading(source: MatchTimeSource | undefined): TimeReading {
  const get = useCallback(() => source ? source.getReading() : NO_READING, [source]);
  return useSyncExternalStore(source?.subscribe ?? noSubscription, get, get);
}
