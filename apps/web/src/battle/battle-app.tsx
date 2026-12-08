// Composition root of the Battle page. The URL picks the mode and MODEL is never a silent
// fallback: `?model` runs the MODEL arena (arena/arena.tsx: Play, then the scripted match plays itself
// with simulated players, not on chain; `&autoplay` starts at once), `?model&table` (or any flag
// below but seed) the full MODEL screen with every state, the lobby and the verify panel;
// `?battle=<address>` reads that battle live from Solana devnet as a spectator (devnet-view.tsx,
// no wallet: decision 2026-11-28 #3); anything else lists the devnet battles.
//
// MODEL flags (all optional, anything invalid keeps the default):
//   seed=N             another simulated crowd (0..999999999)
//   speed=X            chain seconds per wall second, 0.25..60 (the fake signer's latency scales with it)
//   latency=S          chain seconds before the fake signer's operation lands, 0..30 (default 0.7): a
//                      slow wallet, so a pick sent near the cutoff lands after the window and is refused
//   scenario=cancel    nobody else joins: the battle is cancelled at kickoff and entries are refunded
//   scenario=watch     no local wallet: a spectator view
//   kop=0              without the piggy bank (model/kop.ts, decision 2026-12-07), as the program plays today
import {useEffect, useState, useSyncExternalStore} from 'react';
import {journalSha256, parseJournal} from '@flashpoint/client/battle/journal';
import {DataState} from '../components/data-state';
import {battleCopy as copy} from './copy';
import {MODEL_JOURNAL} from './journals';
import {createJournalView, type JournalView} from './model/journal-view';
import {derive, eliminationsStore, type EliminationsStore} from './model/screen-state';
import {createModelBattle, MODEL_DEFAULTS, MODEL_PLAYER, type KopHandle, type KopState, type ModelBattle, type ModelOptions} from './source/model-source';
import {ArenaApp} from './arena/arena';
import {DevnetBattleView, DevnetIndex} from './devnet-view';
import {BattleHeader} from './ui/battle-header';
import {BattleScreen} from './ui/battle-screen';
import {useChainNow} from './ui/countdown';

export type BattleMode = 'model' | 'devnet' | 'index';
export type ModelScenario = 'match' | 'cancel' | 'watch';
export type ModelFlags = Readonly<{seed: number; speed: number; latencyS: number; scenario: ModelScenario; kop: boolean}>;

/** MODEL ticket with the piggy bank: 10 test USDC, of which 9 is the battle seat (the program's entry). */
export const KOP_SEAT_MICRO = 9_000_000n;

/** Chain seconds the fake signer takes to land an operation by default. */
export const MODEL_LATENCY_S = 0.7;

export function battleMode(search: string): BattleMode {
  const params = new URLSearchParams(search);
  if (params.has('model')) return 'model';
  return params.has('battle') ? 'devnet' : 'index';
}

/** `?seed=N` replays another simulated crowd; anything else keeps the default. */
export function modelSeed(search: string): number {
  const raw = new URLSearchParams(search).get('seed');
  return raw !== null && /^\d{1,9}$/.test(raw) ? Number(raw) : MODEL_DEFAULTS.seed;
}

export function modelFlags(search: string): ModelFlags {
  const params = new URLSearchParams(search);
  const decimal = (raw: string | null) => (raw !== null && /^\d{1,2}(\.\d{1,2})?$/.test(raw) ? Number(raw) : null);
  const speed = decimal(params.get('speed')) ?? MODEL_DEFAULTS.speed;
  const latency = decimal(params.get('latency')) ?? MODEL_LATENCY_S;
  const scenario = params.get('scenario');
  return Object.freeze({
    seed: modelSeed(search),
    speed: speed >= 0.25 && speed <= 60 ? speed : MODEL_DEFAULTS.speed,
    latencyS: latency <= 30 ? latency : MODEL_LATENCY_S,
    scenario: scenario === 'cancel' || scenario === 'watch' ? scenario : 'match',
    kop: params.get('kop') !== '0',
  });
}

/** createModelBattle options for the flags (journal bytes and hash added by the caller). */
export function modelOptions(flags: ModelFlags): Omit<ModelOptions, 'journalText' | 'journalSha256'> {
  return {
    seed: flags.seed, speed: flags.speed, latencyMs: Math.round((flags.latencyS * 1000) / flags.speed),
    ...(flags.scenario === 'cancel' ? {players: 0} : {}),
    ...(flags.scenario === 'watch' ? {player: null} : {}),
    ...(flags.kop ? {kop: true, entryAmount: KOP_SEAT_MICRO} : {}),
  };
}

/** `?model` without `table` and without the full screen's flags (kop, scenario, speed, latency): the arena. */
export function arenaView(search: string): boolean {
  const params = new URLSearchParams(search);
  return battleMode(search) === 'model' && !['table', 'kop', 'scenario', 'speed', 'latency'].some(k => params.has(k));
}

export function BattleApp({search}: Readonly<{search: string}>) {
  const mode = battleMode(search);
  const flags = modelFlags(search);
  if (arenaView(search)) return <ArenaApp seed={flags.seed} autoplay={new URLSearchParams(search).has('autoplay')}/>;
  return <div className="battle-shell">
    <a className="skip-link" href="#main-content">{copy.skip}</a>
    <BattleHeader wallet={mode === 'model' ? {kind: 'model', address: flags.scenario === 'watch' ? null : MODEL_PLAYER} : {kind: 'devnet'}} kop={mode === 'model' && flags.kop}/>
    <main id="main-content" className="battle-main" tabIndex={-1}>
      {mode === 'model' ? <ModelBattleView flags={flags}/> : mode === 'devnet' ? <DevnetBattleView search={search}/> : <DevnetIndex/>}
    </main>
  </div>;
}

type Loaded = Readonly<{battle: ModelBattle; journal: JournalView; eliminations: EliminationsStore}>;

function ModelBattleView({flags}: Readonly<{flags: ModelFlags}>) {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [error, setError] = useState<string | null>(null);
  const {seed, speed, latencyS, scenario, kop} = flags;
  useEffect(() => {
    let live = true;
    let created: Loaded | null = null;
    const parsed = parseJournal(MODEL_JOURNAL.text);
    if (!parsed.ok) {
      setError(`Journal refused: ${parsed.error.message}`);
      return;
    }
    journalSha256(MODEL_JOURNAL.text).then(sha => {
      if (!live) return;
      const battle = createModelBattle({journalText: MODEL_JOURNAL.text, journalSha256: sha, ...modelOptions({seed, speed, latencyS, scenario, kop})});
      created = {battle, eliminations: eliminationsStore(battle.source), journal: createJournalView(parsed.journal, sha, {window_s: MODEL_DEFAULTS.windowS, delta_s: MODEL_DEFAULTS.deltaS})};
      setLoaded(created);
    }).catch((e: unknown) => {
      if (live) setError(e instanceof Error ? e.message : String(e));
    });
    return () => {
      live = false;
      created?.eliminations.dispose();
      created?.battle.source.dispose();
    };
  }, [seed, speed, latencyS, scenario, kop]);
  if (error !== null) return <DataState kind="error">{error}</DataState>;
  if (loaded === null) return <DataState kind="loading">{copy.loading}</DataState>;
  return <ModelScreen loaded={loaded} seed={seed} wallet={scenario !== 'watch'}/>;
}

const NO_KOP = Object.freeze({subscribe: () => () => undefined, get: () => null});

/** The piggy bank's state (null when off), re-read at every publish of the MODEL source. */
function useKop(handle: KopHandle | null): KopState | null {
  const store = handle ?? NO_KOP;
  return useSyncExternalStore<KopState | null>(store.subscribe, store.get);
}

function ModelScreen({loaded, seed, wallet}: Readonly<{loaded: Loaded; seed: number; wallet: boolean}>) {
  const {battle: model, journal, eliminations} = loaded;
  const state = useSyncExternalStore(model.source.subscribe, model.source.getState);
  const ops = useSyncExternalStore(model.actions.subscribe, model.actions.operations);
  const knockedOut = useSyncExternalStore(eliminations.subscribe, eliminations.get);
  const kopState = useKop(model.kop);
  const snapshot = state.status === 'ready' ? state.snapshot : state.status === 'error' ? state.last ?? null : null;
  const stale = state.status !== 'ready' || state.stale;
  // Re-derive at every whole chain second (one-shot timers, never setInterval).
  const nowMs = useChainNow(snapshot && !stale ? snapshot.clock : null);
  const ui = derive({state, nowMs, ops, journal, eliminations: knockedOut});
  const kop = model.kop && kopState ? {state: kopState, linePick: (k: number, outcome: number) => void model.kop!.linePick(k, outcome)} : null;
  return <BattleScreen ui={ui} snapshot={snapshot} ops={ops} actions={model.actions} journal={journal} model={{seed}} wallet={wallet} kop={kop}/>;
}
