// Devnet viewer (FP-066 step 4; decision 2026-11-28 #3): the list of the battles played on Solana
// devnet and one battle read live from devnet, always as a spectator. There is no wallet in the
// browser, so every action is refused before it is built; the screen, the round history and the
// verify panel are the same components as in MODEL.
import {useEffect, useMemo, useState, useSyncExternalStore} from 'react';
import type {Address} from '@solana/kit';
import {DataState} from '../components/data-state';
import {battleCopy as copy} from './copy';
import {journalForMatch} from './journals';
import {isStale} from './model/chain-clock';
import {hex, type JournalView} from './model/journal-view';
import {derive, eliminationsStore, type EliminationsStore} from './model/screen-state';
import {DEVNET_BATTLES} from './source/devnet-battles';
import {battleAddressFromQuery, createDevnetReader, type JsonFetch} from './source/devnet-read';
import {createDevnetSource, type DevnetSource} from './source/devnet-source';
import type {BattleAccount, BattleActions, OpResult, OpView, SourceState} from './source/types';
import {BattleScreen} from './ui/battle-screen';
import {useChainNow} from './ui/countdown';

const NO_OPS: readonly OpView[] = Object.freeze([]);
const refused = async (): Promise<OpResult> => ({ok: false, id: 'read-only', error: 'NoWallet'});
/** The viewer's actions: none. Kept as an object so the shared screen needs no special case. */
export const READ_ONLY_ACTIONS: BattleActions = Object.freeze({
  join: refused, pick: refused, claim: refused, refund: refused, finalize: refused,
  operations: () => NO_OPS,
  subscribe: () => () => undefined,
});

const browserFetch: JsonFetch = (url, init) => fetch(url, init);

export function DevnetIndex() {
  return <section className="battle-card battle-index" aria-labelledby="battle-index-title">
    <h2 id="battle-index-title" className="battle-headline">{copy.devnet.indexTitle}</h2>
    <p className="battle-note">{copy.devnet.indexNote}</p>
    <ul className="battle-index-list">
      {DEVNET_BATTLES.map(b => <li key={b.address}>
        <a href={`?battle=${b.address}`}>{b.title}</a>
        <span className="battle-muted"> {b.note}</span>
        <span className="battle-mono battle-hash battle-index-address">{b.address}</span>
      </li>)}
    </ul>
    <p className="battle-note">{copy.devnet.modelNote} <a href="?model">{copy.openModel}</a></p>
  </section>;
}

export function DevnetBattleView({search, fetch = browserFetch}: Readonly<{search: string; fetch?: JsonFetch}>) {
  const address = useMemo(() => {
    try {
      return battleAddressFromQuery(search);
    } catch {
      return null;
    }
  }, [search]);
  if (address === null) return <DataState kind="error">{copy.devnet.badAddress} <a href="?">{copy.devnet.back}</a></DataState>;
  return <DevnetBattle address={address} fetch={fetch}/>;
}

type Loaded = Readonly<{source: DevnetSource; eliminations: EliminationsStore}>;

function DevnetBattle({address, fetch}: Readonly<{address: Address; fetch: JsonFetch}>) {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  useEffect(() => {
    const source = createDevnetSource({address, reader: createDevnetReader({fetch})});
    const eliminations = eliminationsStore(source);
    setLoaded({source, eliminations});
    return () => {
      eliminations.dispose();
      source.dispose();
    };
  }, [address, fetch]);
  if (loaded === null) return <DataState kind="loading">{copy.devnet.loading}</DataState>;
  return <DevnetScreen loaded={loaded}/>;
}

/** The journal the battle names in match_id, once its sha256 is known; null for an unknown match. */
function useMatchedJournal(battle: BattleAccount | null): JournalView | null {
  const matchHex = battle ? hex(battle.matchId) : null;
  const windowS = battle ? Number(battle.windowSecs) : 0;
  const deltaS = battle ? Number(battle.deltaSecs) : 0;
  const [found, setFound] = useState<Readonly<{key: string; view: JournalView | null}> | null>(null);
  const key = `${matchHex}:${windowS}:${deltaS}`;
  useEffect(() => {
    if (matchHex === null) return;
    let live = true;
    journalForMatch(matchHex, {window_s: windowS, delta_s: deltaS}).then(view => {
      if (live) setFound({key, view});
    }, () => {
      if (live) setFound({key, view: null});
    });
    return () => {
      live = false;
    };
  }, [key, matchHex, windowS, deltaS]);
  return found?.key === key ? found.view : null;
}

/**
 * The source marks a snapshot stale after any failed read; the viewer shows it as stale only once
 * the last good read is STALE_AFTER_MS old, and also when a read hangs or the tab comes back from
 * hidden with an old snapshot (no failure is reported then).
 */
export function viewerState(state: SourceState, nowMs: number): SourceState {
  if (state.status !== 'ready') return state;
  const stale = isStale(state.snapshot.fetchedAtMs, nowMs);
  return stale === state.stale ? state : {...state, stale};
}

function DevnetScreen({loaded}: Readonly<{loaded: Loaded}>) {
  const {source, eliminations} = loaded;
  const published = useSyncExternalStore(source.subscribe, source.getState);
  const knockedOut = useSyncExternalStore(eliminations.subscribe, eliminations.get);
  const state = viewerState(published, Date.now());
  const snapshot = state.status === 'ready' ? state.snapshot : state.status === 'error' ? state.last ?? null : null;
  const stale = state.status !== 'ready' || state.stale;
  const journal = useMatchedJournal(snapshot?.battle ?? null);
  const nowMs = useChainNow(snapshot && !stale ? snapshot.clock : null);
  const ui = derive({state, nowMs, ops: NO_OPS, journal, eliminations: knockedOut});
  return <BattleScreen ui={ui} snapshot={snapshot} ops={NO_OPS} actions={READ_ONLY_ACTIONS} journal={journal} model={null} wallet={false}/>;
}
