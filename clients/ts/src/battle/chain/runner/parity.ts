/** The applied rounds on chain against the births file (README §9): reason and winner per round,
 * with lateness. A late open can only turn a predicted counted round into a first-window void
 * (the program voids by its own `open_ts`); that is reported as explained, not hidden. */
import { ROUND_REASON, ROUND_STATUS, type KeeperBattleView } from '../driver.js';
import type { BattleMatch } from './match.js';

export type ParityDiscrepancy = Readonly<{
  k: number;
  expected: Readonly<{ void_hint: string | null; winner: number }> | null;
  chain: Readonly<{ reason: number; winner: number }>;
  event_ts_ok: boolean;
  open_late_s: string;
  explained_by_late: boolean;
}>;
export type ParityReport = Readonly<{
  applied: number; matched: number; explained_by_late: number; unexplained: number;
  discrepancies: readonly ParityDiscrepancy[];
}>;

export function compareBirths(match: BattleMatch, battle: Pick<KeeperBattleView, 'roundsLen' | 'rounds' | 'joinDeadline'>): ParityReport {
  const W = BigInt(match.params.window_s), D = BigInt(match.params.delta_s), jd = battle.joinDeadline;
  let applied = 0, matched = 0, explained = 0, unexplained = 0;
  const discrepancies: ParityDiscrepancy[] = [];
  for (let k = 0; k < battle.roundsLen; k++) {
    const r = battle.rounds[k]!;
    if (r.status !== ROUND_STATUS.applied) continue;
    applied += 1;
    const b = match.births[k];
    const chain = { reason: r.reason, winner: r.winner };
    if (!b) {
      unexplained += 1;
      discrepancies.push({ k, expected: null, chain, event_ts_ok: false, open_late_s: '0', explained_by_late: false });
      continue;
    }
    const eventOk = r.eventTs === jd + BigInt(b.answer_at);
    const planned = jd + BigInt(b.open_at);
    const ok = eventOk && (b.void_hint === null
      ? r.reason !== ROUND_REASON.void && r.winner === b.winner
      : r.reason === ROUND_REASON.void && r.winner === 0);
    if (ok) { matched += 1; continue; }
    const byLate = b.void_hint === null && r.reason === ROUND_REASON.void && eventOk
      && r.eventTs < r.openTs + W + D && r.eventTs >= planned + W + D;
    if (byLate) explained += 1; else unexplained += 1;
    discrepancies.push({
      k, expected: { void_hint: b.void_hint, winner: b.winner }, chain, event_ts_ok: eventOk,
      open_late_s: String(r.openTs - planned), explained_by_late: byLate,
    });
  }
  return Object.freeze({ applied, matched, explained_by_late: explained, unexplained, discrepancies: Object.freeze(discrepancies) });
}
