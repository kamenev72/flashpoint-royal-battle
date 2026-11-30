// Header stats of the battle: alive / players, pot, fee total, half and the player's lives.
// Money is exact (display/format.ts formatUsdExact2, the same digits, never rounded); no animated digits.
import {formatUsdExact2} from '../../display/format';
import {battleCopy as copy} from '../copy';
import type {BattleView} from '../model/screen-state';
import {BATTLE_STATE} from '../source/types';
import {Lives} from './lives';

export function halfText(view: Pick<BattleView, 'state' | 'half'>): string {
  if (view.state === BATTLE_STATE.cancelled) return copy.stats.cancelled;
  if (view.state === BATTLE_STATE.ended || view.state === BATTLE_STATE.final) return copy.stats.fullTime;
  return copy.stats.halves[view.half] ?? copy.stats.halves[0]!;
}

export function StatsBar({view}: Readonly<{view: BattleView}>) {
  const p = view.player;
  return <dl className="battle-stats" aria-label={copy.stats.label}>
    <div><dt>{copy.stats.alive}</dt><dd>{view.alive} / {view.players}</dd></div>
    <div><dt>{view.started ? copy.stats.pot : copy.stats.entries}</dt><dd>{formatUsdExact2(view.pot)}</dd></div>
    <div><dt>{copy.stats.fees}</dt><dd>{formatUsdExact2(view.feeTotal)}</dd></div>
    <div><dt>{copy.stats.half}</dt><dd>{halfText(view)}</dd></div>
    {p.kind === 'entered' ? <div><dt>{copy.stats.lives}</dt><dd><Lives lives={p.lives} max={p.maxLives}/></dd></div> : null}
  </dl>;
}
