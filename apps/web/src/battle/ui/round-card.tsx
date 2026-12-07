// One open flash round: question, outcomes (components/ui/toggle-group.tsx, the DS3 OutcomeButton),
// the countdown and a state line. A pick is final on chain, and the radio group checks an item
// as arrow keys move focus, so choosing is local and a separate "Lock in" button sends it.
// The countdown runs to the pick cutoff (window_end minus the guard), then to window_end.
// The lock button turns busy and then goes away once the pick is in, so a lock pressed while
// focused hands focus to the card's status line (a resting point that reads the pick's state)
// instead of dropping it to the page body.
import {useRef, useState, type MouseEvent} from 'react';
import {Button} from '../../components/ui/button';
import {ToggleGroup, ToggleGroupItem} from '../../components/ui/toggle-group';
import type {OutcomeRole} from '../../markets/market-model';
import {battleCopy as copy} from '../copy';
import {PICK_GUARD_S} from '../model/chain-clock';
import type {RoundCard as Card} from '../model/screen-state';
import type {ChainClock} from '../source/types';
import {Countdown} from './countdown';

/** Outcome colour roles by stable outcome id: teams A/B and the neutral "Nobody"; Yes/No. */
export function outcomeRoles(kind: number, outcomes: number): readonly OutcomeRole[] {
  if (kind === 0 && outcomes === 3) return ['a', 'b', 'd'];
  if (outcomes === 2) return ['yes', 'no'];
  return ['a', 'b', 'c'];
}

export function roundStatus(card: Card, kop = false): string {
  const label = card.labels[card.myPick - 1] ?? '';
  if (kop) {
    // An out player answering for the piggy bank (model/kop.ts): no majority, no battle.
    if (card.myPick) return copy.kop.picked(label);
    if (card.blocked === 'closing') return copy.round.closing;
    if (card.blocked === 'closed' || card.state === 'window_closed') return copy.kop.closedNoAnswer;
    if (card.blocked === 'stale') return copy.round.stale;
    return copy.kop.roundOpen;
  }
  switch (card.blocked) {
    case 'picked': return copy.round.picked(label);
    case 'sending': return copy.round.sending;
    case 'stale': return copy.round.stale;
    case 'spectator': return copy.round.spectator;
    case 'out': return copy.round.out;
    case 'closing': return copy.round.closing;
    case 'closed': return copy.round.closedNoPick;
    case null: return card.state === 'window_closed' ? copy.round.closed : copy.round.open;
  }
}

export type RoundCardProps = Readonly<{
  card: Card;
  clock: ChainClock;
  stale: boolean;
  /** Outcome of the player's pick that is still being sent, if any. */
  sending: number | null;
  onPick: (k: number, outcome: 1 | 2 | 3) => void;
  guardS?: number;
  /** An out player answering for the piggy bank (MODEL, model/kop.ts): its own texts. */
  kop?: boolean;
}>;

export function RoundCard({card, clock, stale, sending, onPick, guardS = PICK_GUARD_S, kop = false}: RoundCardProps) {
  const [choice, setChoice] = useState('');
  const status = useRef<HTMLParagraphElement>(null);
  const k = card.k, id = `battle-round-${k}`;
  const roles = outcomeRoles(card.kind, card.outcomes);
  const locked = card.myPick || sending || 0;
  const value = locked ? String(locked) : card.canPick ? choice : '';
  const chosen = Number(choice);
  const label = copy.round.label(k);
  const send = (event: MouseEvent<HTMLButtonElement>) => {
    if (!(card.canPick && chosen >= 1 && chosen <= card.outcomes)) return;
    if (document.activeElement === event.currentTarget) status.current?.focus();
    onPick(k, chosen as 1 | 2 | 3);
  };
  return <article className="battle-card battle-round" data-state={card.state} data-kop={kop ? '' : undefined} aria-labelledby={`${id}-title`}>
    <header className="battle-round-head">
      <p className="battle-card-label">{label}</p>
      {card.state === 'round_open' ? <Countdown deadline={card.windowEnd - BigInt(guardS)} clock={clock} stale={stale} label={copy.round.pickCloses} name={label} size="lg"/>
        : card.state === 'round_closing' ? <Countdown deadline={card.windowEnd} clock={clock} stale={stale} label={copy.round.windowCloses} name={label}/>
        : null}
    </header>
    <h3 id={`${id}-title`} className="battle-round-title" tabIndex={-1} data-action-key={card.canPick ? `round:${k}` : undefined}>{card.title}</h3>
    {card.cause ? <p className="battle-micro">{copy.round.openedBy(card.cause)}</p> : null}
    <ToggleGroup type="single" className="battle-outcomes" value={value} onValueChange={setChoice} disabled={!card.canPick}
      aria-labelledby={`${id}-title`} aria-describedby={`${id}-status`}>
      {card.labels.map((text, i) => <ToggleGroupItem key={i} value={String(i + 1)} data-outcome-role={roles[i]}>{text}</ToggleGroupItem>)}
    </ToggleGroup>
    {card.canPick || card.blocked === 'sending'
      ? <div className="battle-actions">
          <Button variant="primary" disabled={!card.canPick || !card.labels[chosen - 1]} loading={card.blocked === 'sending'} onClick={send}>
            {card.blocked === 'sending' ? copy.round.sending : card.labels[chosen - 1] ? (kop ? copy.kop.lock : copy.round.lock)(card.labels[chosen - 1]!) : copy.round.lockIdle}
          </Button>
        </div>
      : null}
    <p ref={status} id={`${id}-status`} className="battle-round-status" tabIndex={-1} data-focus-rest="" data-blocked={card.blocked ?? undefined}>{roundStatus(card, kop)}</p>
    {card.tally ? <p className="battle-tally"><span className="battle-card-label">{copy.round.tally}</span> {card.labels.map((text, i) => `${text} ${card.tally![i] ?? 0}`).join(' · ')}</p> : null}
  </article>;
}
