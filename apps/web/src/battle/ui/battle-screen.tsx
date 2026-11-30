// The Battle screen for one UiState (model/screen-state.ts, design 2.4): match strip, stats, the
// state's headline and its main card (lobby, open rounds, settlement), round history, verify
// panel and operation toasts. The same component serves the MODEL and (step 4) chain sources.
//
// Accessibility: two polite status regions, one for the headline (silent while a stale or error
// data state speaks instead) and one for the latest settled round, so each is spoken only when its
// own text changes; countdown digits are a timer, not live. When an action becomes available (a
// pickable round, claim, refund, finalize), focus moves to it only if focus is not already on
// something usable (a resting point such as a round's status line counts as free), so a keyboard
// user is never pulled away mid-task.
import {useCallback, useEffect, useRef} from 'react';
import {DataState} from '../../components/data-state';
import {ToastProvider, ToastViewport} from '../../components/ui/toast';
import {battleCopy as copy} from '../copy';
import type {JournalView} from '../model/journal-view';
import type {AppliedRow, BattleView, UiState} from '../model/screen-state';
import type {BattleActions, BattleSnapshot, OpView} from '../source/types';
import {LobbyCard} from './lobby-card';
import {MatchStrip} from './match-strip';
import {PayoutCard} from './payout-card';
import {OpsToasts} from './ops-toasts';
import {RoundCard} from './round-card';
import {RoundHistory} from './round-history';
import {StatsBar} from './stats-bar';
import {VerifyPanel} from './verify-panel';

type Shown = Exclude<UiState, Readonly<{kind: 'loading'}>>;

export function headline(ui: Shown): string {
  if (ui.kind === 'unavailable') return copy.unavailable;
  return ui.kind === 'live' ? copy.focus[ui.focus] : copy.headline[ui.kind];
}

export function resultText(row: AppliedRow): string {
  const answer = row.winner ? row.labels[row.winner - 1] ?? String(row.winner) : copy.history.voidShort;
  const parts = [`${copy.round.label(row.k)}: ${answer}`, copy.reason[row.reason] ?? String(row.reason)];
  if (row.lifeLost !== null) parts.push(row.lifeLost ? 'You lost a life' : row.lifeGained ? 'You won a bonus life' : 'You kept your lives');
  if (row.knockedOut !== null) parts.push(`${row.knockedOut} knocked out`);
  return parts.join('. ') + '.';
}

/** The control that needs the player now, as a `data-action-key`, or null. */
export function actionKey(ui: UiState, wallet = true): string | null {
  switch (ui.kind) {
    case 'live': {
      const card = ui.view.rounds.find(r => r.canPick);
      return card ? `round:${card.k}` : null;
    }
    case 'final_claim': return ui.pending ? null : 'claim';
    case 'cancelled': return ui.refund !== null && !ui.pending ? 'refund' : null;
    case 'ended': return ui.finalizeAvailable && !ui.pending ? 'finalize' : null;
    case 'not_joined': return wallet ? 'join' : null;
    default: return null;
  }
}

function focusIsFree(): boolean {
  const active = document.activeElement as HTMLElement | null;
  if (!active || active === document.body || !active.isConnected) return true;
  return active.matches(':disabled, [aria-disabled="true"], [data-focus-rest]');
}

function useActionFocus(key: string | null): void {
  const previous = useRef<string | null | undefined>(undefined);
  useEffect(() => {
    const first = previous.current === undefined;
    const changed = key !== previous.current;
    previous.current = key;
    if (first || !changed || key === null || !focusIsFree()) return;
    document.querySelector<HTMLElement>(`[data-action-key="${key}"]`)?.focus();
  }, [key]);
}

export type BattleScreenProps = Readonly<{
  ui: UiState;
  /** The snapshot the view was built from (the last one when stale or unavailable). */
  snapshot: BattleSnapshot | null;
  ops: readonly OpView[];
  actions: BattleActions;
  journal: JournalView | null;
  /** MODEL: the scripted-match label and the simulated crowd seed. */
  model: Readonly<{seed: number}> | null;
  /** A wallet (or the MODEL fake signer) is there to join; false for a spectator without one. */
  wallet: boolean;
}>;

function labelsFor(view: BattleView | null, k: number): readonly string[] {
  return view?.rounds.find(r => r.k === k)?.labels ?? view?.history.find((h): h is AppliedRow => h.kind === 'round_applied' && h.k === k)?.labels ?? [];
}

export function BattleScreen({ui, snapshot, ops, actions, journal, model, wallet}: BattleScreenProps) {
  const view = ui.kind === 'loading' ? null : ui.view;
  const pickLabel = useCallback((k: number, outcome: number) => labelsFor(view, k)[outcome - 1] ?? `Outcome ${outcome}`, [view]);
  useActionFocus(actionKey(ui, wallet));
  const lastApplied = view ? [...view.history].reverse().find((h): h is AppliedRow => h.kind === 'round_applied') ?? null : null;
  const toasts = <><OpsToasts ops={ops} pickLabel={pickLabel}/><ToastViewport className="battle-toasts" label={`${copy.ops.region} ({hotkey})`}/></>;

  if (ui.kind === 'loading') return <DataState kind="loading">{copy.loading}</DataState>;
  if (!view || !snapshot) return <DataState kind="error">{ui.kind === 'unavailable' ? ui.error : copy.stale}</DataState>;

  const frozen = ui.kind === 'stale' || ui.kind === 'unavailable';
  const clock = snapshot.clock;
  const sending = (k: number) => ops.find(o => o.status === 'pending' && o.action === 'pick' && o.round === k)?.outcome ?? null;
  const pick = (k: number, outcome: 1 | 2 | 3) => void actions.pick(k, outcome);
  const cards = view.rounds.length > 0
    ? <div className="battle-rounds">{view.rounds.map(card => <RoundCard key={card.k} card={card} clock={clock} stale={frozen} sending={sending(card.k)} onPick={pick}/>)}</div>
    : null;
  const p = view.player;

  let main;
  switch (ui.kind) {
    case 'not_joined': case 'joining': case 'joined_waiting': case 'join_closed': case 'awaiting_start':
      main = <LobbyCard ui={ui} clock={clock} onJoin={() => void actions.join()} model={model !== null} wallet={wallet}/>;
      break;
    case 'live':
      main = <>
        {ui.overlay === 'out' && p.kind === 'entered' ? <p className="battle-out" role="note">{copy.out(p.outAtRound)}</p> : null}
        {cards}
      </>;
      break;
    case 'ended': case 'final_claim': case 'final_claimed': case 'final_out': case 'final_watch': case 'cancelled':
      main = <PayoutCard ui={ui} model={model !== null} actions={{onClaim: () => void actions.claim(), onRefund: () => void actions.refund(), onFinalize: () => void actions.finalize()}}/>;
      break;
    case 'stale': case 'unavailable':
      main = cards;
      break;
  }

  return <ToastProvider swipeDirection="right">
    <div className="battle-screen" data-ui={ui.kind} data-focus={ui.kind === 'live' ? ui.focus : undefined}>
      {ui.kind === 'stale' ? <DataState kind="stale">{copy.stale}</DataState> : null}
      {ui.kind === 'unavailable' ? <DataState kind="error">{ui.error}</DataState> : null}
      <MatchStrip view={view} scripted={model !== null} evidence={journal?.journal.evidence ?? null}/>
      <StatsBar view={view}/>
      <div className="battle-layout">
        <section className="battle-focus" aria-labelledby="battle-headline">
          <h2 id="battle-headline" className="battle-headline">{headline(ui)}</h2>
          {ui.kind === 'live' ? <p className="battle-note">{copy.focusNote[ui.focus]}</p> : null}
          {main}
        </section>
        <aside className="battle-side" aria-label={`${copy.history.title} · ${copy.verify.title}`}>
          <RoundHistory history={view.history} players={view.players} alive={view.alive}/>
          <VerifyPanel battle={snapshot.battle} address={snapshot.battleAddress} journal={journal}
            source={model !== null ? {kind: 'model', seed: model.seed} : {kind: 'devnet', slot: snapshot.contextSlot, vault: snapshot.vault ?? null}}/>
        </aside>
      </div>
      <p className="ui-visually-hidden" role="status" data-region="headline">{frozen ? '' : headline(ui)}</p>
      <p className="ui-visually-hidden" role="status" data-region="result">{lastApplied ? resultText(lastApplied) : ''}</p>
    </div>
    {toasts}
  </ToastProvider>;
}
