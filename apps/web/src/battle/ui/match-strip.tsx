// Teams, score and minute from the match journal, revealed only up to event R (design 4.5): the
// latest cause of an opened round, answer of an applied round, half time once the second half
// started and full time once the match ended. Nothing later is shown, so the strip never spoils a
// round. Static score: no score animation on a replayed journal (DS3 §5 Score change).
import {DataState} from '../../components/data-state';
import {battleCopy as copy} from '../copy';
import {eventMinute, type Reveal} from '../model/journal-view';
import type {BattleView} from '../model/screen-state';

export function periodText(view: Pick<BattleView, 'started'>, reveal: Reveal): string {
  if (!view.started) return copy.match.preMatch;
  if (reveal.kind === 'full_time') return copy.match.period.full_time;
  if (reveal.kind === 'half_time') return copy.match.period.half_time;
  return reveal.half === 1 ? copy.match.period.live1 : copy.match.period.live2;
}

export function MatchStrip({view, scripted, evidence = null}: Readonly<{view: BattleView; scripted: boolean; evidence?: string | null}>) {
  if (view.journal === 'none') return null;
  if (view.journal === 'mismatch' || !view.reveal || !view.teams) return <DataState kind="unknown">{copy.match.mismatch}</DataState>;
  const r = view.reveal, [home, away] = view.teams;
  const minute = eventMinute({clock_s: r.clockS, half: r.half});
  const score = `${r.score[0]}–${r.score[1]}`;
  return <section className="battle-match" aria-label={copy.match.label}>
    <p className="battle-match-source">{scripted ? copy.match.scripted : (evidence !== null ? copy.match.evidence[evidence] : undefined) ?? copy.match.replay}</p>
    <div className="battle-score">
      <span className="battle-team">{home}</span>
      <strong className="battle-score-value">{score}</strong>
      <span className="battle-team">{away}</span>
    </div>
    <p className="battle-match-period">
      <span>{periodText(view, r)}</span>
      {view.started ? <span>{minute}</span> : null}
      {r.underReview ? <span className="battle-match-review">{copy.match.review}</span> : null}
    </p>
  </section>;
}
