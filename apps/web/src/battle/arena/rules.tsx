// The arena's rules (operator 2026-12-09): a short walkthrough with an animated picture per step, shown before
// the first Play and from the Rules button, and the rules block under the board, written like a prediction
// market's "Rules" section with its resolution source and resolver. Both describe the MODEL battle as it runs
// (model/rules.ts, model/kop.ts): a scripted match, simulated players, test USDC.
import {useEffect, useState} from 'react';

type TourStep = Readonly<{id: 'tickets' | 'call' | 'out' | 'split'; title: string; text: string}>;

export const TOUR: readonly TourStep[] = Object.freeze([
  {id: 'tickets', title: 'Buy tickets', text: '$10 a ticket: $9 goes into the jackpot, $1 into the boost fund. More tickets, a bigger share.'},
  {id: 'call', title: 'Call every moment', text: 'A question pops up at kickoff and at every goal. Pick before the timer runs out. No pick? You go with the majority.'},
  {id: 'out', title: 'Wrong call, you are out', text: 'A wrong call costs a life; with none left you are out. Out? Keep calling: right answers build a boost for your next game.'},
  {id: 'split', title: 'Survivors take the jackpot', text: 'The multiplier grows as others drop out. At full time the jackpot is split between the surviving tickets.'},
]);

/** The picture of a step: plain elements moved by transform and opacity; with reduced motion it stands still. */
function Art({id}: Readonly<{id: TourStep['id']}>) {
  if (id === 'tickets') {
    return <div className="arena-tour-tickets">
      {[0, 1, 2].map(i => <span key={i} className="arena-tour-ticket" style={{'--d': `${i * 0.45}s`} as React.CSSProperties}>$10</span>)}
      <span className="arena-tour-pot"><b>Jackpot</b><small>$9 a ticket</small></span>
      <span className="arena-tour-fund"><b>Boost fund</b><small>$1 a ticket</small></span>
    </div>;
  }
  if (id === 'call') {
    return <div className="arena-tour-q">
      <small>Goal · 12′</small>
      <b>Who scores next?</b>
      <i className="arena-tour-timer"/>
      <span className="arena-tour-opts"><span>England</span><span data-pick="yes">Argentina</span><span>Nobody</span></span>
      <em>No pick = the majority’s answer</em>
    </div>;
  }
  if (id === 'out') {
    return <div className="arena-tour-ring">
      {Array.from({length: 16}, (_, i) => <i key={i} data-out={i % 3 === 1 || i % 5 === 3 ? 'yes' : 'no'}
        style={{'--a': `${i * 22.5}deg`, '--d': `${0.6 + (i % 4) * 0.25}s`} as React.CSSProperties}/>)}
      <span className="arena-tour-you">YOU</span>
    </div>;
  }
  return <div className="arena-tour-split">
    <span className="arena-tour-x"><b>×1.0</b><b>×2.4</b><b>×6.6</b></span>
    <small>jackpot ÷ (surviving tickets × $10)</small>
  </div>;
}

/**
 * The walkthrough: four steps, Back / Next, Skip. `doneLabel` names the last button: Play before the first game
 * (Skip and Play go on to the wallet), Close from the Rules button. Escape only closes (`onClose`).
 */
export function RulesTour({onDone, onClose, doneLabel}: Readonly<{onDone: () => void; onClose: () => void; doneLabel: string}>) {
  const [i, setI] = useState(0);
  const step = TOUR[i]!, last = i === TOUR.length - 1;
  // Focus goes back to what opened the walkthrough, unless what comes next (the wallet) took it. Read on the first
  // render, before the dialog's own button takes focus.
  const [opener] = useState(() => (typeof document !== 'undefined' && document.activeElement instanceof HTMLElement ? document.activeElement : null));
  useEffect(() => () => {
    if (opener?.isConnected && (document.activeElement === null || document.activeElement === document.body)) opener.focus();
  }, [opener]);
  // Escape closes the walkthrough only, not a window under it (captured before their own Escape listeners).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      onClose();
    };
    addEventListener('keydown', onKey, true);
    return () => removeEventListener('keydown', onKey, true);
  }, [onClose]);
  return <div className="arena-popup-wrap arena-tour-wrap">
    <div className="arena-tour" role="dialog" aria-modal="true" aria-label="How Royal Battle works">
      <div className="arena-tour-art" key={step.id} aria-hidden="true"><Art id={step.id}/></div>
      <div className="arena-tour-copy" aria-live="polite">
        <p className="arena-tour-n">Step {i + 1} of {TOUR.length}</p>
        <h2>{step.title}</h2>
        <p>{step.text}</p>
      </div>
      <div className="arena-tour-dots" aria-hidden="true">{TOUR.map((s, k) => <i key={s.id} data-on={k === i ? 'yes' : 'no'}/>)}</div>
      <footer className="arena-popup-actions">
        <button type="button" className="arena-popup-ghost" onClick={i === 0 ? onDone : () => setI(i - 1)}>{i === 0 ? 'Skip' : 'Back'}</button>
        <button type="button" className="arena-popup-primary" onClick={last ? onDone : () => setI(i + 1)} autoFocus data-action-key="rules-next">{last ? doneLabel : 'Next'}</button>
      </footer>
      <p className="arena-tour-fine">Simulation · scripted match · test USDC</p>
    </div>
  </div>;
}

/** The rules in full, a paragraph each, as the MODEL battle plays them (model/rules.ts, docs/submission/RULES.md). */
const RULES: readonly string[] = Object.freeze([
  'This battle is one football match, England v Argentina, played as a scripted replay. A ticket costs $10: $9 goes into the jackpot, $1 into the boost fund.',
  'A question opens at kickoff and at every match moment: who scores next, will a team equalise. Pick within the window (15 seconds on the battle clock; picks close 3 seconds before it ends). No pick means you go with the majority: the answer with the most tickets.',
  'A wrong call costs a life. You start with one; with none left you are out. In a counted round opened in the second half, if fewer than a third of the round\'s picks (counted in tickets) chose the right answer and you picked it yourself, you earn a second life (never more than two).',
  'A round does not count if it is void (answered too early, or its goal is overturned by VAR), nobody picked, nobody alive got it right, or only one player is left. Each counted round takes 2% of the jackpot as a fee.',
  'At full time the jackpot is split equally between the surviving tickets, rounded down. If the battle is cancelled or too few players join, every ticket is refunded in full.',
  'Out? Keep calling. Right answers earn points, more when few got it right. At full time the boost fund is split by points into a boost on your next ticket at this table; it pays only through a win.',
]);

const PAYOUT: readonly string[] = Object.freeze([
  'Your multiplier = the jackpot ÷ (alive tickets × $10): what a surviving ticket is worth against what it cost. It shows once the first question is answered; it grows as players drop out, and each counted round takes its 2% fee.',
  'Your share if it ended now = the jackpot ÷ alive tickets, rounded down, × your tickets. The leaderboard ranks positions by this value; PnL is the share minus the $10 paid for every ticket.',
  'Until the first answer the page shows positions only. Knocked out, a position is worth nothing in this battle; the boost carries on to your next ticket.',
]);

/** "Rules" under the board, as on a prediction market: the rules, the payout, the resolution source and resolver. */
export function RulesBlock({journalSha256}: Readonly<{journalSha256: string}>) {
  const [tab, setTab] = useState<'rules' | 'payout'>('rules');
  return <section className="arena-board arena-rules" aria-label="Rules">
    <div className="arena-tabs" role="tablist">
      {([['rules', 'Rules'], ['payout', 'Payout']] as const).map(([id, label]) =>
        <button key={id} type="button" role="tab" aria-selected={tab === id} data-on={tab === id ? 'yes' : 'no'} onClick={() => setTab(id)}>{label}</button>)}
    </div>
    <div className="arena-rules-text">{(tab === 'rules' ? RULES : PAYOUT).map(p => <p key={p}>{p}</p>)}</div>
    <div className="arena-rules-meta">
      <div><span>Resolution source</span><b>Match journal · England v Argentina (scripted)</b><small title={journalSha256}>sha256 {journalSha256.slice(0, 12)}…</small></div>
      <div><span>Resolver</span><b>MODEL engine in this browser</b><small>Simulation · test USDC · nothing on chain</small></div>
    </div>
  </section>;
}
