/** The match a keeper runs: the FP-066 journal, its births file checked byte for byte, and the
 * driver plan derived from zero (`schedule(journal, 0)`), as the births file is. */
import {
  birthsFile, birthsFileText, deriveBirths, journalSha256, parseJournal, schedule, type Journal,
} from '../../journal/index.js';
import { hashBytes } from '../../../transaction.js';
import { checkKeeperPlan, type KeeperClose, type KeeperPlanAction, type KeeperPlanBinding } from '../driver.js';
import { RunnerRefusal } from './refusal.js';

/** Event kinds on which the journal's reducer closes every open window (births.ts `closeWindows`).
 * A mirror: `checkKeeperPlan` refuses a planned close no closing event explains, so a new kind in
 * the reducer stops the keeper instead of closing other windows. */
export const CLOSING_EVENT_KINDS: readonly string[] = Object.freeze(['var_start', 'penalty_awarded', 'feed_gap']);

const PARAM_KEYS = ['window_s', 'delta_s', 'late_s', 'max_open', 'max_rounds', 'flat_s', 'ratio', 'halftime_s'] as const;
export type MatchParams = Readonly<Record<(typeof PARAM_KEYS)[number], number>>;
type Derived = ReturnType<typeof deriveBirths>;

export type BattleMatch = Readonly<{
  journal: Journal;
  journalSha256: string;
  birthsSha256: string;
  params: MatchParams;
  /** Event times in seconds from kickoff. */
  at: readonly number[];
  births: Derived['births'];
  skipped: Derived['skipped'];
  plan: readonly KeeperPlanAction[];
  closes: readonly KeeperClose[];
  binding: KeeperPlanBinding;
}>;

function params(births: unknown): MatchParams {
  const bad = () => new RunnerRefusal('births', 'params');
  if (births === null || typeof births !== 'object' || Array.isArray(births)) throw bad();
  const p = (births as Record<string, unknown>).params;
  if (p === null || typeof p !== 'object' || Array.isArray(p)) throw bad();
  const keys = Object.keys(p);
  if (keys.length !== PARAM_KEYS.length || !PARAM_KEYS.every(k => keys.includes(k))) throw bad();
  const out = Object.fromEntries(PARAM_KEYS.map(k => [k, (p as Record<string, unknown>)[k]]));
  if (!PARAM_KEYS.every(k => Number.isSafeInteger(out[k]))) throw bad();
  return Object.freeze(out) as MatchParams;
}

export function hexBytes(hex: string): Uint8Array {
  if (!/^[0-9a-f]{64}$/.test(hex)) throw new RunnerRefusal('journal', 'digest');
  return Uint8Array.from(hex.match(/../g)!, h => parseInt(h, 16));
}

/** Admit the journal and its births file. The births file must equal the one the journal module
 * derives for its own params, so the keeper runs the reviewed births and nothing else. */
export async function loadMatch(journalText: string, birthsText: string): Promise<BattleMatch> {
  const parsed = parseJournal(journalText);
  if (!parsed.ok) throw new RunnerRefusal('journal', parsed.error.code);
  const journal = parsed.journal;
  const sha = await journalSha256(journalText);
  let declared: unknown;
  try { declared = JSON.parse(birthsText); } catch { throw new RunnerRefusal('births', 'json'); }
  const p = params(declared);
  let expected: string;
  try { expected = birthsFileText(birthsFile(journal, sha, p)); } catch { throw new RunnerRefusal('births', 'derive'); }
  if (expected !== birthsText) throw new RunnerRefusal('births', 'differs from the journal');
  const at = schedule(journal, 0, { flat_s: p.flat_s, ratio: p.ratio, halftime_s: p.halftime_s });
  const derived = deriveBirths(journal, at, { window_s: p.window_s, delta_s: p.delta_s, late_s: p.late_s, max_open: p.max_open, max_rounds: p.max_rounds });
  const plan = derived.plan as readonly KeeperPlanAction[];
  const closes = journal.events.flatMap((e, i) => CLOSING_EVENT_KINDS.includes(e.kind) ? [{ seq: e.seq, at: at[i]! }] : []);
  const bad = checkKeeperPlan(plan, closes);
  if (bad) throw new RunnerRefusal('plan', bad.reason);
  const birthsSha256 = await hashBytes(new TextEncoder().encode(birthsText));
  return Object.freeze({
    journal, journalSha256: sha, birthsSha256, params: p, at: Object.freeze([...at]),
    births: derived.births, skipped: derived.skipped, plan, closes: Object.freeze(closes),
    binding: Object.freeze({ matchId: hexBytes(sha), windowSecs: BigInt(p.window_s), deltaSecs: BigInt(p.delta_s) }),
  });
}
