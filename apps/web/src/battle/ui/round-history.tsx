// Settled rounds, newest first: answer, why it did or did not count (engine::Reason), whether it
// gave its pickers a bonus life (Round.bonus), the player's effective pick and life (or "out" once
// knocked out), players knocked out (alive-wallets diff; "—" when unknown), fee and the tally in
// tickets.
import {Badge} from '../../components/ui/badge';
import {formatUsdExact2} from '../../display/format';
import {battleCopy as copy} from '../copy';
import {REASON} from '../model/rules';
import type {AppliedRow, HistoryRow} from '../model/screen-state';

function you(row: AppliedRow): string | null {
  if (row.myPick === null) return null;
  if (row.wasOut) return copy.history.out;
  const pick = row.myEffective === null ? copy.history.skipped : `${row.labels[row.myEffective - 1] ?? row.myEffective}${row.myPick === 0 ? ` (${copy.history.majority})` : ''}`;
  if (row.lifeLost === null) return pick;
  return `${pick} · ${row.lifeLost ? copy.history.lifeLost : row.lifeGained ? copy.history.lifeGained : copy.history.kept}`;
}

function Applied({row}: Readonly<{row: AppliedRow}>) {
  const mine = you(row);
  const answer = row.winner ? row.labels[row.winner - 1] ?? String(row.winner) : copy.history.voidAnswer;
  return <li className="battle-history-row" data-reason={row.reason} data-life-lost={row.lifeLost ? 'true' : undefined}>
    <p className="battle-history-head">
      <span className="battle-card-label">{copy.round.label(row.k)}</span>
      <Badge variant="neutral" className="battle-reason" data-reason={row.reason}>{copy.reason[row.reason] ?? String(row.reason)}</Badge>
      {row.bonus ? <Badge variant="neutral" className="battle-reason" data-bonus="true">{copy.history.bonus}</Badge> : null}
    </p>
    <p className="battle-history-title">{row.title}</p>
    <dl className="battle-history-facts">
      <div><dt>{copy.history.answer}</dt><dd>{answer}{row.answer ? <span className="battle-muted"> · {row.answer}</span> : null}</dd></div>
      {mine !== null ? <div><dt>{copy.history.you}</dt><dd>{mine}</dd></div> : null}
      <div><dt>{copy.history.knockedOut}</dt><dd>{row.knockedOut ?? copy.history.unknown}</dd></div>
      <div><dt>{copy.history.fee}</dt><dd>{formatUsdExact2(row.reason === REASON.counted ? row.fee : 0n)}</dd></div>
      <div><dt>{copy.history.tally}</dt><dd>{row.labels.map((l, i) => `${l} ${row.tally[i] ?? 0}`).join(' · ')}</dd></div>
    </dl>
  </li>;
}

export function RoundHistory({history, players, alive}: Readonly<{history: readonly HistoryRow[]; players: number; alive: number}>) {
  const rows = [...history].reverse();
  return <section className="battle-card battle-history" aria-labelledby="battle-history-title">
    <h3 id="battle-history-title" className="battle-card-label">{copy.history.title}</h3>
    {rows.length === 0 ? <p className="battle-note">{copy.history.empty}</p> : <>
      <p className="battle-note">{copy.history.totalOut(players - alive)}</p>
      <ol className="battle-history-list">
        {rows.map(row => row.kind === 'halftime'
          ? <li key={`h${row.index}`} className="battle-history-row battle-history-halftime"><p className="battle-history-title">{copy.history.halftime}</p></li>
          : <Applied key={`r${row.k}`} row={row}/>)}
      </ol>
    </>}
  </section>;
}
