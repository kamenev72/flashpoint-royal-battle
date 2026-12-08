// The MODEL arena (FP-066 step 8, `/battle/?model`): Royal Battle as a short, self-playing scene on the
// MODEL source. One Play button joins one ticket; the scripted FP039 match then plays to full time on
// the arena's own clock (pace.ts): a question pops up at each match event, the crowd ring loses the
// players who called it wrong, the multiplier grows for those left, a knocked-out player keeps
// answering for a boost on the next game (model/kop.ts), and survivors split the jackpot. Everything
// on screen is read from the MODEL source and derive() (model/screen-state.ts), as on the full screen
// (`?model&table`); nothing here moves money or decides a result.
import {useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore} from 'react';
import {journalSha256, parseJournal, schedule} from '@flashpoint/client/battle/journal';
import {MODEL_JOURNAL} from '../journals';
import {createJournalView, type JournalView} from '../model/journal-view';
import {derive, eliminationsStore, type AppliedRow, type EliminationsStore, type RoundCard, type UiState} from '../model/screen-state';
import {createModelBattle, MODEL_PLAYER, type KopState, type ModelBattle} from '../source/model-source';
import {battleCopy} from '../copy';
import {kopCard} from '../ui/battle-screen';
import {dollars, formatX, HOLD_MS, matchClockAt, minuteText, multiplierX100, pace, PACE} from './pace';
import './arena.css';

/** The battle seat of the MODEL ticket with the piggy bank (battle-app.tsx KOP_SEAT_MICRO). */
const SEAT_MICRO = 9_000_000n;
const START_UNIX = 1_800_000_000;
const LOBBY_S = 12;
const FULL_S = 5400;

export type Session = Readonly<{
  m: ModelBattle;
  journal: JournalView;
  eliminations: EliminationsStore;
  clock: {virt: number};
  eventsChain: readonly number[];
  eventsClock: readonly number[];
}>;

type Flash = Readonly<{id: number; tone: 'goal' | 'out' | 'whistle' | 'life'; title: string; sub: string}>;

export function createSession(sha: string, seed: number): Session {
  const parsed = parseJournal(MODEL_JOURNAL.text);
  if (!parsed.ok) throw new Error(`Journal refused: ${parsed.error.message}`);
  const clock = {virt: 0};
  const m = createModelBattle({
    journalText: MODEL_JOURNAL.text, journalSha256: sha, seed, kop: true, entryAmount: SEAT_MICRO,
    joinLeadS: LOBBY_S, startUnix: START_UNIX, now: () => clock.virt, timers: null, latencyMs: 0,
  });
  const journal = createJournalView(parsed.journal, sha, {window_s: 15, delta_s: 55});
  const offsets = schedule(parsed.journal, 0);
  return Object.freeze({
    m, journal, clock, eliminations: eliminationsStore(m.source),
    eventsChain: offsets.map(o => m.kickoffUnix + o),
    eventsClock: parsed.journal.events.map(e => e.clock_s),
  });
}

export function ArenaApp({seed, autoplay}: Readonly<{seed: number; autoplay: boolean}>) {
  const [sha, setSha] = useState<string | null>(null);
  /** Plays started: 0 shows the Play screen, each Play or Restart is a new session. */
  const [run, setRun] = useState(autoplay ? 1 : 0);
  /** The session made for a run: a run never renders the session of an earlier one. */
  const [live, setLive] = useState<Readonly<{run: number; session: Session}> | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    journalSha256(MODEL_JOURNAL.text).then(h => live && setSha(h)).catch((e: unknown) => live && setError(String(e)));
    return () => { live = false; };
  }, []);
  // One session per run, joined with one ticket at once and disposed with the run.
  useEffect(() => {
    if (run === 0 || !sha) return;
    let s: Session;
    try {
      s = createSession(sha, seed);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return;
    }
    setLive({run, session: s});
    void s.m.actions.join();
    return () => {
      s.eliminations.dispose();
      s.m.source.dispose();
    };
  }, [run, sha, seed]);
  const start = useCallback(() => setRun(r => r + 1), []);

  return <div className="arena" data-started={run > 0 ? 'yes' : 'no'}>
    {error ? <p className="arena-error" role="alert">{error}</p> : null}
    {run === 0
      ? <StartScreen ready={sha !== null} onStart={start}/>
      : live?.run === run ? <ArenaRun key={run} session={live.session} seed={seed} onRestart={start} autoplay={autoplay}/> : null}
  </div>;
}

const PLAY = 'M7 4.5v15l12.5-7.5z';
const PAUSE = 'M6 4.5h4.5v15H6zM13.5 4.5H18v15h-4.5z';
const RESTART = 'M12 5a7 7 0 1 1-6.6 4.7l1.9.6A5 5 0 1 0 12 7v3L7.5 6 12 2z';
function Icon({d}: Readonly<{d: string}>) {
  return <svg className="arena-icon" viewBox="0 0 24 24" aria-hidden="true"><path d={d}/></svg>;
}

function TopBar({children}: Readonly<{children?: React.ReactNode}>) {
  return <header className="arena-top">
    <a className="arena-brand" href="/" aria-label="Flashpoint home">
      <img src="/brand/flashpoint-f-lava.png" alt="" width={26} height={25}/>
      <b>FLASHPOINT</b>
      <span>ROYAL BATTLE</span>
    </a>
    <span className="arena-chip" title="Scripted match, simulated players, test USDC. Nothing here is on chain.">SIMULATION</span>
    <div className="arena-top-tools">{children}</div>
  </header>;
}

function StartScreen({ready, onStart}: Readonly<{ready: boolean; onStart: () => void}>) {
  return <>
    <TopBar/>
    <main className="arena-start" id="main-content">
      <div className="arena-start-ring" aria-hidden="true">
        {Array.from({length: 24}, (_, i) => <i key={i} style={{'--i': i} as React.CSSProperties}/>)}
      </div>
      <h1 className="arena-start-title">Royal<br/>Battle</h1>
      <ol className="arena-steps">
        <li><b>Call it live</b><span>a question at every goal</span></li>
        <li><b>Multiplier</b><span>grows as others drop out</span></li>
        <li><b>Jackpot</b><span>to the last ones standing</span></li>
        <li><b>Out?</b><span>keep calling for a boost</span></li>
      </ol>
      <button type="button" className="arena-play" onClick={onStart} disabled={!ready} data-action-key="play">
        <span><Icon d={PLAY}/>Play</span><small>$10 ticket · England v Argentina</small>
      </button>
      <p className="arena-fine">Simulation · scripted match · 23 simulated players and you · test USDC</p>
    </main>
  </>;
}

const useKop = (m: ModelBattle): KopState | null => {
  const store = m.kop;
  return useSyncExternalStore(store ? store.subscribe : NOOP_SUB, store ? store.get : NULL_GET);
};
const NOOP_SUB = () => () => undefined;
const NULL_GET = () => null;

function ArenaRun({session, seed, onRestart, autoplay}: Readonly<{session: Session; seed: number; onRestart: () => void; autoplay: boolean}>) {
  const {m, journal, eliminations, clock} = session;
  const state = useSyncExternalStore(m.source.subscribe, m.source.getState);
  const ops = useSyncExternalStore(m.actions.subscribe, m.actions.operations);
  const knocked = useSyncExternalStore(eliminations.subscribe, eliminations.get);
  const kop = useKop(m);
  const [, setFrame] = useState(0);
  const [paused, setPaused] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [flashes, setFlashes] = useState<readonly Flash[]>([]);
  const flash = flashes[0] ?? null;
  const holdUntil = useRef(0);
  const reveal = useRef<{rows: readonly AppliedRow[]; until: number; from: bigint | null}>({rows: [], until: 0, from: null});
  const paceInput = useRef<() => number>(() => 0);

  // derive() takes the source's wall time (the virtual clock), the chain time follows from the Clock.
  const ui = derive({state, nowMs: clock.virt, ops, journal, eliminations: knocked});
  const view = ui.kind === 'loading' ? null : ui.view;
  const chainS = START_UNIX + clock.virt / 1000;
  const clockS = matchClockAt(chainS, session.eventsChain, session.eventsClock);
  const players = m.inspect().players;
  const me = view?.player.kind === 'entered' ? view.player : null;
  const out = me?.out ?? false;
  const linePicks = kop?.me?.linePicks;
  const boostCards = out && ui.kind === 'live' && view ? view.rounds.map(c => kopCard(c, linePicks?.get(c.k) ?? 0)) : null;
  const cards = boostCards ?? view?.rounds ?? [];
  const boostAnswerable = !!boostCards?.some(c => c.canPick);
  const focus = ui.kind === 'live' ? ui.focus : null;

  paceInput.current = () => pace({kind: ui.kind, focus, boostAnswerable, holding: performance.now() < holdUntil.current, paused, speed});

  // The director: advance the MODEL clock every animation frame at the current pace.
  useEffect(() => {
    let raf = 0, last = performance.now();
    const loop = (t: number) => {
      const dt = Math.min(100, t - last), rate = paceInput.current();
      last = t;
      // Paused or settled: no clock, no re-render (a click still re-renders through the stores).
      if (rate > 0) {
        clock.virt += dt * rate;
        m.advance();
        setFrame(f => (f + 1) % 1_000_000);
      }
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  }, [m, clock]);

  // Moments: answers, goals, the knock-out, whistles. Each holds the clock briefly and flashes once.
  const applied = view ? view.history.filter((h): h is AppliedRow => h.kind === 'round_applied') : [];
  const score = view?.reveal?.score ?? [0, 0];
  const teams = view?.teams ?? ['Home', 'Away'];
  const seen = useRef({applied: 0, goals: 0, out: false, half: false, ended: false, lives: 1, flashId: 0, x: null as bigint | null});
  const half = view?.history.some(h => h.kind === 'halftime') ?? false;
  const ended = ui.kind === 'ended' || ui.kind.startsWith('final');
  const lives = me?.lives ?? 1;
  useEffect(() => {
    const s = seen.current, t = performance.now();
    const hold = (ms: number) => { holdUntil.current = Math.max(holdUntil.current, t + ms); };
    const show = (f: Omit<Flash, 'id'>) => {
      s.flashId += 1;
      const next = {...f, id: s.flashId};
      setFlashes(q => [...q, next]);
    };
    const goals = score[0] + score[1];
    if (applied.length > s.applied) {
      reveal.current = {rows: applied.slice(s.applied), until: t + HOLD_MS.answer + 600, from: s.x};
      hold(HOLD_MS.answer);
    }
    if (goals > s.goals) {
      show({tone: 'goal', title: 'Goal!', sub: `${teams[0]} ${score[0]}–${score[1]} ${teams[1]}`});
      hold(HOLD_MS.goal);
    }
    if (out && !s.out) {
      show({tone: 'out', title: 'Knocked out', sub: 'Keep calling for a boost next game'});
      hold(HOLD_MS.out);
    } else if (lives > s.lives && !out) {
      show({tone: 'life', title: '+1 life', sub: 'A brave right call in the second half'});
    }
    if (half && !s.half) {
      show({tone: 'whistle', title: 'Half time', sub: `${teams[0]} ${score[0]}–${score[1]} ${teams[1]}`});
      hold(HOLD_MS.whistle);
    }
    if (ended && !s.ended) {
      show({tone: 'whistle', title: 'Full time', sub: `${teams[0]} ${score[0]}–${score[1]} ${teams[1]}`});
      hold(HOLD_MS.whistle);
    }
    Object.assign(s, {applied: applied.length, goals, out, half, ended, lives, x: x100});
  });
  // One flash at a time, in order: a goal and a knock-out in the same frame both show.
  useEffect(() => {
    if (!flash) return;
    const id = setTimeout(() => setFlashes(q => (q[0]?.id === flash.id ? q.slice(1) : q)), 1900);
    return () => clearTimeout(id);
  }, [flash]);

  // Autoplay claims the prize on its own so a recording runs to the payout.
  const claimable = ui.kind === 'final_claim' && !ui.pending;
  useEffect(() => {
    if (!autoplay || !claimable) return;
    const id = setTimeout(() => void m.actions.claim(), 1600);
    return () => clearTimeout(id);
  }, [autoplay, claimable, m]);

  const pot = view?.pot ?? 0n;
  const aliveTickets = view?.aliveTickets ?? 0;
  // On what the player paid: the ticket (seat + piggy-bank share), not the seat alone.
  const ticketMicro = kop ? BigInt(kop.ticketMicro) : view?.entryAmount ?? SEAT_MICRO;
  const x100 = multiplierX100(pot, aliveTickets, ticketMicro);
  const shareMicro = me && !out && aliveTickets > 0 ? (pot * BigInt(me.tickets)) / BigInt(aliveTickets) : null;
  const revealing = performance.now() < reveal.current.until ? reveal.current.rows : [];
  const pick = (k: number, o: number) => {
    if (boostCards) m.kop?.linePick(k, o);
    else void m.actions.pick(k, o as 1 | 2 | 3);
  };
  const threads = useMemo(() => journal.births.map(b => ({
    k: b.k, from: session.eventsClock[b.cause_seq - 1] ?? 0, to: session.eventsClock[b.answer_seq - 1] ?? FULL_S,
  })), [journal, session.eventsClock]);
  const goals = revealedGoals(journal, view?.reveal?.seq ?? 0);

  return <>
    <TopBar>
      <button type="button" className="arena-tool" onClick={() => setPaused(p => !p)}>{paused ? <><Icon d={PLAY}/>Resume</> : <><Icon d={PAUSE}/>Pause</>}</button>
      <button type="button" className="arena-tool" onClick={() => setSpeed(s => (s === 1 ? 2 : 1))} aria-label={`Speed ${speed}x`}>{speed}x</button>
      <button type="button" className="arena-tool" onClick={onRestart}><Icon d={RESTART}/>Restart</button>
      <a className="arena-tool arena-tool-link" href={`?model&table&seed=${seed}`}>Full table</a>
    </TopBar>
    <main className="arena-stage" id="main-content">
      <section className="arena-match" aria-label="Match">
        <div className="arena-score">
          <span className="arena-team arena-team-a">{teams[0]}</span>
          <span className="arena-goals" key={`${score[0]}-${score[1]}`}>{score[0]}<i>–</i>{score[1]}</span>
          <span className="arena-team arena-team-b">{teams[1]}</span>
        </div>
        <p className="arena-minute">{ui.kind === 'live' || ended ? (ended ? 'FT' : half && clockS <= 2700 ? 'HT' : minuteText(clockS)) : 'Pre-match'}</p>
        <Timeline clockS={ui.kind === 'live' || ended ? clockS : 0} goals={goals} threads={threads} applied={applied} rounds={view?.rounds ?? []} chainLive={ui.kind === 'live'}/>
      </section>

      <section className="arena-ring-wrap" aria-label="Players">
        <Ring players={players} me={MODEL_PLAYER}/>
        <div className="arena-core">
          <span className="arena-core-label">{me && !out ? 'Your multiplier' : 'Multiplier'}</span>
          <span className="arena-x" key={String(x100)}>{formatX(x100)}</span>
          <span className="arena-core-label">Jackpot</span>
          <span className="arena-pot">{dollars(pot)}</span>
          <span className="arena-alive"><b>{view?.alive ?? 0}</b> / {view?.players ?? 0} alive</span>
        </div>
      </section>

      <section className="arena-side" aria-label="Your game">
        <You me={me} lives={lives} shareMicro={shareMicro} kop={kop} out={out} x100={x100}/>
        <div className="arena-cards">
          {revealing.map(row => <ResultCard key={`r${row.k}`} row={row} points={kop?.me?.roundPoints.get(row.k) ?? 0} jump={reveal.current.from !== x100 ? [reveal.current.from, x100] : null}/>)}
          {cards.filter(c => c.state !== 'window_closed').map(c => <QuestionCard key={`q${c.k}`} card={c} boost={!!boostCards} onPick={pick}/>)}
          {cards.filter(c => c.state === 'window_closed').map(c => <WaitingRow key={`w${c.k}`} card={c} boost={!!boostCards}/>)}
          {ui.kind === 'live' && cards.length === 0 && revealing.length === 0
            ? <p className="arena-idle">{ui.focus === 'halftime' ? 'Half time' : 'Next question at the next goal…'}</p>
            : null}
          {ui.kind !== 'live' && !ended ? <Lobby ui={ui} speed={speed}/> : null}
        </div>
      </section>

      {flash ? <div className="arena-flash" data-tone={flash.tone} key={flash.id} aria-hidden="true"><b>{flash.title}</b><span>{flash.sub}</span></div> : null}
      <p className="ui-visually-hidden" role="status">{flash ? `${flash.title}. ${flash.sub}` : ''}</p>
      {ended ? <Finale ui={ui} x100={x100} kop={kop} onClaim={() => void m.actions.claim()} onRestart={onRestart}/> : null}
    </main>
  </>;
}

function Lobby({ui, speed}: Readonly<{ui: UiState; speed: number}>) {
  if (ui.kind === 'loading' || !ui.view) return null;
  const v = ui.view;
  // The arena runs the lobby at PACE.lobby: count down in wall seconds.
  const left = Math.max(0, Math.ceil(v.joinRemainingMs / 1000 / (PACE.lobby * speed)));
  return <div className="arena-lobby">
    <span className="arena-lobby-k">Kickoff in</span>
    <span className="arena-lobby-n">{left}</span>
    <span className="arena-lobby-k">{v.players} players · {v.tickets} tickets in</span>
  </div>;
}

function You({me, lives, shareMicro, kop, out, x100}: Readonly<{me: {tickets: number; maxLives: 1 | 2} | null; lives: number; shareMicro: bigint | null; kop: KopState | null; out: boolean; x100: bigint | null}>) {
  if (!me) return null;
  if (out) {
    return <div className="arena-you" data-out="yes">
      <span className="arena-you-k">Boost mode · {kop?.me?.points.toFixed(1) ?? '0.0'} pts</span>
      <span className="arena-you-v arena-boost">+{dollars(kop?.me?.boostMicro ?? 0)}</span>
      <span className="arena-you-s">{battleCopy.kop.boostNow} · pays only through a win</span>
    </div>;
  }
  return <div className="arena-you">
    <span className="arena-you-k">You · {Array.from({length: me.maxLives}, (_, i) => <i key={i} className="arena-heart" data-on={i < lives ? 'yes' : 'no'}>♥</i>)}</span>
    <span className="arena-you-v">{shareMicro === null ? '—' : dollars(shareMicro)}</span>
    <span className="arena-you-s">your share if it ended now · {formatX(x100)}</span>
  </div>;
}

const TONES = ['a', 'b', 'c'];
function tone(card: Pick<RoundCard, 'outcomes'>, i: number): string {
  if (card.outcomes === 2) return i === 0 ? 'yes' : 'no';
  return i === 2 ? 'd' : TONES[i]!;
}

function QuestionCard({card, boost, onPick}: Readonly<{card: RoundCard; boost: boolean; onPick: (k: number, o: number) => void}>) {
  const total = 15_000;
  const left = Math.max(0, Math.min(1, card.remainingMs / total));
  const locked = card.myPick > 0;
  return <article className="arena-q" data-boost={boost ? 'yes' : 'no'} data-state={card.state} data-locked={locked ? 'yes' : 'no'}>
    <header>
      <span className="arena-q-tag">{boost ? 'For boost' : card.cause ?? 'Live'}</span>
    </header>
    <h2>{card.title.replace(/\?$/, '')}?</h2>
    <div className="arena-q-timer"><i style={{transform: `scaleX(${left})`}}/></div>
    <div className="arena-q-opts" data-n={card.outcomes}>
      {card.labels.map((label, i) => {
        const o = i + 1;
        return <button key={o} type="button" data-tone={tone(card, i)} data-mine={card.myPick === o ? 'yes' : 'no'}
          disabled={!card.canPick} onClick={() => onPick(card.k, o)} data-action-key={`round:${card.k}`}>
          {label}{card.myPick === o ? <small>Locked</small> : null}
        </button>;
      })}
    </div>
    {!locked && !card.canPick && card.blocked === 'closing' && !boost ? <p className="arena-q-note">Too late · no pick follows the majority</p> : null}
    {!locked && card.canPick && !boost ? <p className="arena-q-note">No pick = you go with the majority</p> : null}
  </article>;
}

function WaitingRow({card, boost}: Readonly<{card: RoundCard; boost: boolean}>) {
  const mine = card.myPick > 0 ? card.labels[card.myPick - 1] : boost ? 'no answer' : 'majority';
  return <div className="arena-wait"><span>{card.title}</span><b>{mine}</b><i>waiting…</i></div>;
}

/** `points`: the piggy-bank points an out player's answer to this round scored (0 when none). */
function ResultCard({row, points, jump}: Readonly<{row: AppliedRow; points: number; jump: readonly [bigint | null, bigint | null] | null}>) {
  const total = row.tally.reduce((a, b) => a + b, 0) || 1;
  const verdict = row.winner === 0 ? 'void' : row.wasOut ? (points > 0 ? 'boost' : 'watch') : row.myEffective === null ? 'watch' : row.myEffective === row.winner ? 'right' : 'wrong';
  return <article className="arena-q arena-r" data-verdict={verdict}>
    <header>
      <span className="arena-r-title">{row.title.replace(/\?$/, '')}?</span>
      {row.knockedOut ? <span className="arena-r-out">−{row.knockedOut} out</span> : null}
    </header>
    <div className="arena-q-opts" data-n={row.labels.length}>
      {row.labels.map((label, i) => {
        const o = i + 1, share = Math.round((100 * (row.tally[i] ?? 0)) / total);
        return <div key={o} className="arena-r-opt" data-tone={tone({outcomes: row.labels.length}, i)} data-win={row.winner === o ? 'yes' : 'no'} data-mine={row.myEffective === o ? 'yes' : 'no'}>
          <i style={{transform: `scaleX(${share / 100})`}}/>
          <span>{label}</span><b>{share}%</b>
        </div>;
      })}
    </div>
    <div className="arena-r-foot">
      <p className="arena-r-stamp">{verdict === 'right' ? 'Right call' : verdict === 'wrong' ? 'Wrong call' : verdict === 'void' ? 'Round void' : verdict === 'boost' ? 'Right call' : row.answer ?? 'Answered'}</p>
      {verdict === 'boost' ? <p className="arena-r-jump arena-r-pts">+{points.toFixed(1)} pts</p>
        : jump && verdict === 'right' ? <p className="arena-r-jump">{formatX(jump[0])} <i>→</i> <b>{formatX(jump[1])}</b></p> : null}
    </div>
  </article>;
}

/** Goals the score counts as of the revealed event (journal-view reveal()): no pending or overturned VAR goal. */
function revealedGoals(journal: JournalView, seq: number): readonly {clock: number; team: number}[] {
  const seen = journal.journal.events.slice(0, seq);
  const decided = new Map(seen.flatMap(e => (e.kind === 'var_end' ? [[e.ref, e.decision] as const] : [])));
  const checked = new Set(seen.flatMap(e => (e.kind === 'var_start' ? [e.ref] : [])));
  return seen.flatMap(e => e.kind === 'goal' && (!checked.has(e.seq) || decided.get(e.seq) === 'stands') ? [{clock: e.clock_s, team: e.team}] : []);
}

type Thread = Readonly<{k: number; from: number; to: number}>;

function Timeline({clockS, goals, threads, applied, rounds, chainLive}: Readonly<{clockS: number; goals: readonly {clock: number; team: number}[]; threads: readonly Thread[]; applied: readonly AppliedRow[]; rounds: readonly RoundCard[]; chainLive: boolean}>) {
  // Drawn at the element's own pixel width, so labels and dots keep their shape on a phone.
  const ref = useRef<SVGSVGElement | null>(null);
  const [W, setW] = useState(1000);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(([entry]) => entry && setW(Math.max(200, Math.round(entry.contentRect.width) - 24)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const x = (c: number) => (Math.max(0, Math.min(FULL_S, c)) / FULL_S) * W;
  const open = new Set(rounds.map(r => r.k));
  const done = new Map(applied.map(r => [r.k, r]));
  const lanes: number[] = [];
  const placed = threads.map(t => {
    let lane = lanes.findIndex(end => end <= t.from);
    if (lane < 0) { lane = lanes.length; lanes.push(t.to); } else lanes[lane] = t.to;
    return {...t, lane};
  });
  return <svg ref={ref} className="arena-tl" viewBox={`-12 0 ${W + 24} 92`} role="img" aria-label={`Match clock ${minuteText(clockS)}`}>
    <line className="arena-tl-track" x1={0} x2={W} y1={22} y2={22}/>
    <line className="arena-tl-done" x1={0} x2={x(clockS)} y1={22} y2={22}/>
    <line className="arena-tl-ht" x1={W / 2} x2={W / 2} y1={10} y2={34}/>
    {placed.map(t => {
      const row = done.get(t.k), live = open.has(t.k);
      if (!row && !live) return null;
      // An open round runs to now: the journal's answer time shows only once the round is answered.
      const end = row ? x(t.to) : Math.max(x(t.from) + 6, x(clockS));
      const verdict = row ? (row.winner === 0 ? 'void' : row.wasOut || row.myEffective === null ? 'watch' : row.myEffective === row.winner ? 'right' : 'wrong') : 'live';
      const y = 44 + t.lane * 12;
      return <g key={t.k} className="arena-tl-thread" data-verdict={verdict}>
        <path d={`M${x(t.from)} 22 L${x(t.from) + 6} ${y} L${end} ${y}`}/>
        {row ? <circle cx={end} cy={y} r={4}/> : null}
      </g>;
    })}
    {goals.map(g => <g key={g.clock} className="arena-tl-goal" data-team={g.team}>
      <circle cx={x(g.clock)} cy={22} r={6}/>
      <text x={x(g.clock)} y={8}>{minuteText(g.clock)}</text>
    </g>)}
    <text className="arena-tl-mark" x={0} y={50}>KO</text>
    <text className="arena-tl-mark" x={W / 2} y={50}>HT</text>
    <text className="arena-tl-mark" x={W} y={50}>FT</text>
    <circle className="arena-tl-head" data-live={chainLive ? 'yes' : 'no'} cx={x(clockS)} cy={22} r={8}/>
  </svg>;
}

type RingPlayer = Readonly<{address: string; tickets: number; lives: number}>;

function Ring({players, me}: Readonly<{players: readonly RingPlayer[]; me: string}>) {
  const others = players.filter(p => p.address !== me);
  const mine = players.find(p => p.address === me) ?? null;
  const seats = mine ? [mine, ...others] : others;
  const n = Math.max(seats.length, 1);
  return <svg className="arena-ring" viewBox="-200 -200 400 400" aria-hidden="true">
    <circle className="arena-ring-line" r={158}/>
    <circle className="arena-ring-line arena-ring-inner" r={112}/>
    {seats.map((p, i) => {
      const a = -Math.PI / 2 + (2 * Math.PI * i) / Math.max(n, 12);
      const isMe = p.address === me, alive = p.lives > 0;
      return <g key={p.address} className="arena-seat" data-me={isMe ? 'yes' : 'no'} data-alive={alive ? 'yes' : 'no'}
        style={{transform: `translate(${(158 * Math.cos(a)).toFixed(1)}px, ${(158 * Math.sin(a)).toFixed(1)}px)`}}>
        <circle className="arena-seat-dot" r={7 + 2 * p.tickets}/>
        {p.lives > 1 ? <circle className="arena-seat-life" r={12 + 2 * p.tickets}/> : null}
        {isMe ? <text className="arena-seat-me" y={-20 - 2 * p.tickets}>YOU</text> : null}
      </g>;
    })}
  </svg>;
}

/** Scattered confetti: fixed pseudo-random columns, delays and fall times. */
const CONFETTI = Array.from({length: 36}, (_, i) => ({
  left: `${(i * 37) % 100}%`, animationDelay: `${-((i * 53) % 29) / 10}s`, animationDuration: `${2.2 + ((i * 17) % 10) / 6}s`,
} as React.CSSProperties));

function Finale({ui, x100, kop, onClaim, onRestart}: Readonly<{ui: UiState; x100: bigint | null; kop: KopState | null; onClaim: () => void; onRestart: () => void}>) {
  if (ui.kind === 'ended') return <div className="arena-final" data-kind="ended"><b>Full time</b><span>Settling the jackpot…</span></div>;
  if (ui.kind === 'final_claim' || ui.kind === 'final_claimed') {
    const paid = ui.kind === 'final_claimed';
    return <div className="arena-final" data-kind="win" role="dialog" aria-modal="true" aria-label="You survived">
      <div className="arena-confetti" aria-hidden="true">{CONFETTI.map((style, i) => <i key={i} style={style}/>)}</div>
      <span className="arena-final-k">You survived</span>
      <b className="arena-final-x">{formatX(x100)}</b>
      <span className="arena-final-v">{dollars(ui.prize)}</span>
      {kop?.me && kop.me.boostMicro > 0 ? <p className="arena-final-boost">{battleCopy.kop.boostFinal} <b>+{dollars(kop.me.boostMicro)}</b></p> : null}
      {paid
        ? <p className="arena-paid">{battleCopy.payout.claimedModel.replace(/\.$/, '')}</p>
        : <button type="button" className="arena-play arena-claim" onClick={onClaim} disabled={ui.kind === 'final_claim' && ui.pending} data-action-key="claim" autoFocus><span>Claim {dollars(ui.prize)}</span></button>}
      {paid ? <button type="button" className="arena-again" onClick={onRestart} autoFocus key="again-paid"><Icon d={RESTART}/>Play again</button>
        : <button type="button" className="arena-again" onClick={onRestart}><Icon d={RESTART}/>Play again</button>}
      <p className="arena-final-fine">Simulation · test USDC</p>
    </div>;
  }
  if (ui.kind === 'final_out' || ui.kind === 'final_watch') {
    const v = ui.view;
    return <div className="arena-final" data-kind="out" role="dialog" aria-modal="true" aria-label="Full time">
      <span className="arena-final-k">{v.alive} survivor{v.alive === 1 ? '' : 's'} split</span>
      <b className="arena-final-x">{dollars(v.pot)}</b>
      <span className="arena-final-v">{dollars(ui.prize)} per ticket · {formatX(x100)}</span>
      {kop?.me ? <p className="arena-final-boost">{battleCopy.kop.boostFinal} <b>+{dollars(kop.me.boostMicro)}</b></p> : null}
      {kop?.me ? <p className="arena-final-fine">Pays only through a win</p> : null}
      <button type="button" className="arena-play" onClick={onRestart} autoFocus><span><Icon d={RESTART}/>Play again</span></button>
      <p className="arena-final-fine">Simulation · test USDC</p>
    </div>;
  }
  return null;
}
