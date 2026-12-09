// The MODEL arena (FP-066 step 8, `/battle/?model`): Royal Battle as a short, self-playing scene on the
// MODEL source. One Play button joins one ticket; the scripted FP039 match then plays to full time on
// the arena's own clock (pace.ts): a question pops up at each match event, the crowd ring loses the
// players who called it wrong, the multiplier grows for those left, a knocked-out player keeps
// answering for a boost on the next game (model/kop.ts), and survivors split the jackpot. Everything
// on screen is read from the MODEL source and derive() (model/screen-state.ts), as on the full screen
// (`?model&table`); nothing here moves money or decides a result.
import {memo, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore} from 'react';
import {journalSha256, parseJournal, ROUND_KIND, schedule} from '@flashpoint/client/battle/journal';
import {MODEL_JOURNAL} from '../journals';
import {createJournalView, type JournalView} from '../model/journal-view';
import {derive, eliminationsStore, type AppliedRow, type EliminationsStore, type RoundCard, type UiState} from '../model/screen-state';
import {REASON} from '../model/rules';
import {createModelBattle, MODEL_PLAYER, type KopState, type ModelBattle, type ModelOptions} from '../source/model-source';
import {battleCopy} from '../copy';
import {kopCard} from '../ui/battle-screen';
import {canAfford, dollars, formatX, HOLD_MS, matchClockAt, minuteText, multiplierX100, pace, PACE} from './pace';
import {RulesBlock, RulesTour} from './rules';
import {teamColors} from './teams';
import {pastBattles, platformHistory, platformRows, roiText, type LiveBattle, type Period, type PlayerHistory, type Totals} from './platform';
import './arena.css';

/**
 * The battle seat of the MODEL ticket with the piggy bank (battle-app.tsx KOP_SEAT_MICRO): what a $10 ticket puts
 * into the jackpot; the other $1 goes to the boost fund (the piggy bank, model/kop.ts). Positions, the multiplier
 * and PnL count what the player paid, the whole ticket (operator 2026-12-09); until the first answer the page
 * shows positions only, so the boost-fund dollar never reads as a loss at kickoff.
 */
const SEAT_MICRO = 9_000_000n;
const START_UNIX = 1_800_000_000;
const LOBBY_S = 12;
/** Players in the arena, you included: small players, mid-size and whales (model-source crowdTickets). */
export const CROWD = 1000;
const FULL_S = 5400;

export type Session = Readonly<{
  m: ModelBattle;
  journal: JournalView;
  eliminations: EliminationsStore;
  clock: {virt: number};
  eventsChain: readonly number[];
  eventsClock: readonly number[];
}>;

type Flash = Readonly<{id: number; tone: 'goal' | 'out' | 'whistle'; title: string; sub: string}>;

/** The arena's MODEL battle: the crowd, the $9 seat of a $10 ticket, the boost fund, the clock it runs on. */
export function sessionOptions(sha: string, seed: number, tickets: number, clock: {virt: number}): ModelOptions {
  return {
    journalText: MODEL_JOURNAL.text, journalSha256: sha, seed, kop: true, entryAmount: SEAT_MICRO,
    joinLeadS: LOBBY_S, startUnix: START_UNIX, now: () => clock.virt, timers: null, latencyMs: 0, playerTickets: tickets,
    players: CROWD - 1, crowd: 'whales',
    // One life for the whole match: the operator removed the second-half bonus life (2026-12-09).
    bonusLife: false,
  };
}

export function createSession(sha: string, seed: number, tickets = 1): Session {
  const parsed = parseJournal(MODEL_JOURNAL.text);
  if (!parsed.ok) throw new Error(`Journal refused: ${parsed.error.message}`);
  const clock = {virt: 0};
  const m = createModelBattle(sessionOptions(sha, seed, tickets, clock));
  const journal = createJournalView(parsed.journal, sha, {window_s: 15, delta_s: 55});
  const offsets = schedule(parsed.journal, 0);
  return Object.freeze({
    m, journal, clock, eliminations: eliminationsStore(m.source),
    eventsChain: offsets.map(o => m.kickoffUnix + o),
    eventsClock: parsed.journal.events.map(e => e.clock_s),
  });
}

/** The simulated wallet's starting balance, micro test USDC. */
const WALLET_START_MICRO = 25_000_000_000n;
const TICKET_MICRO = 10_000_000n;

type Step = 'start' | 'wallet' | 'ticket' | 'confirm';
export type Wallet = Readonly<{balanceMicro: bigint}>;

export function ArenaApp({seed, autoplay}: Readonly<{seed: number; autoplay: boolean}>) {
  const [sha, setSha] = useState<string | null>(null);
  /** Runs started: each Approve (or autoplay) is a new session; 0 shows the entry screens. */
  const [run, setRun] = useState(autoplay ? 1 : 0);
  const [playing, setPlaying] = useState(autoplay);
  const [step, setStep] = useState<Step>('start');
  const [tickets, setTickets] = useState(1);
  // Autoplay joins with one ticket at once: its wallet starts with that ticket already paid.
  const [wallet, setWallet] = useState<Wallet | null>(autoplay ? {balanceMicro: WALLET_START_MICRO - TICKET_MICRO} : null);
  /** The position of the run, fixed at Confirm: editing the amount afterwards never changes it. */
  const [runTickets, setRunTickets] = useState(1);
  const runTicketsAt = useRef(1);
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
      s = createSession(sha, seed, runTicketsAt.current);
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
  // Approve in the simulated wallet: the ticket price leaves the balance and the run starts.
  const approve = useCallback((count: number) => {
    runTicketsAt.current = count;
    setRunTickets(count);
    setWallet(w => (w ? {balanceMicro: w.balanceMicro - TICKET_MICRO * BigInt(count)} : w));
    setRun(r => r + 1);
    setPlaying(true);
  }, []);
  const again = useCallback(() => {
    setPlaying(false);
    setStep('ticket');
  }, []);
  const paid = useCallback((prize: bigint) => setWallet(w => (w ? {balanceMicro: w.balanceMicro + prize} : w)), []);
  /** The rules walkthrough: before the first Play of the page ('entry', ends in the wallet) or from the Rules button. */
  const [tour, setTour] = useState<'entry' | 'view' | null>(null);
  const toured = useRef(false);
  const now = useRef({tour, wallet});
  now.current = {tour, wallet};
  const play = () => {
    if (!toured.current) { setTour('entry'); return; }
    setStep(wallet ? 'ticket' : 'wallet');
  };
  const tourDone = useCallback(() => {
    if (now.current.tour === 'entry') setStep(now.current.wallet ? 'ticket' : 'wallet');
    toured.current = true;
    setTour(null);
  }, []);
  const rules = useCallback(() => setTour('view'), []);
  const tourClose = useCallback(() => {
    toured.current = true;
    setTour(null);
  }, []);

  return <div className="arena" data-started={playing ? 'yes' : 'no'}>
    {error ? <p className="arena-error" role="alert">{error}</p> : null}
    {!playing
      ? <EntryScreen ready={sha !== null} step={step} setStep={setStep} tickets={tickets} setTickets={setTickets}
          wallet={wallet} connect={() => setWallet({balanceMicro: WALLET_START_MICRO})} onApprove={approve} onPlay={play} onRules={rules}/>
      : live?.run === run ? <ArenaRun key={run} session={live.session} seed={seed} tickets={runTickets} wallet={wallet} onPaid={paid} onRestart={again} autoplay={autoplay}
          rulesOpen={tour !== null} onRules={rules}/> : null}
    {tour ? <RulesTour onDone={tourDone} onClose={tourClose} doneLabel={tour === 'entry' ? 'Play' : 'Close'}/> : null}
  </div>;
}

const PLAY = 'M7 4.5v15l12.5-7.5z';
const PAUSE = 'M6 4.5h4.5v15H6zM13.5 4.5H18v15h-4.5z';
const RESTART = 'M12 5a7 7 0 1 1-6.6 4.7l1.9.6A5 5 0 1 0 12 7v3L7.5 6 12 2z';
const WALLET = 'M4 7a3 3 0 0 1 3-3h10v3h2a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H7a3 3 0 0 1-3-3zm12 6.5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 0 0-3 0z';
function Icon({d}: Readonly<{d: string}>) {
  return <svg className="arena-icon" viewBox="0 0 24 24" aria-hidden="true"><path d={d}/></svg>;
}

function WalletChip({wallet}: Readonly<{wallet: Wallet | null}>) {
  if (!wallet) return null;
  return <span className="arena-wallet" title="Simulated wallet: test USDC, nothing is signed on chain"><i aria-hidden="true"/>Demo wallet · {dollars(wallet.balanceMicro)}</span>;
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

type EntryProps = Readonly<{
  ready: boolean; step: Step; setStep: (s: Step) => void; tickets: number; setTickets: (n: number) => void;
  wallet: Wallet | null; connect: () => void; onApprove: (tickets: number) => void;
  /** Play: the rules walkthrough first time, then the wallet. */
  onPlay: () => void; onRules: () => void;
}>;


/** The demo wallet's address (simulated): an account the way a browser wallet shows it. */
const DEMO_ADDRESS = '7KqmZ3vRfY2hW9cN4tLxPbE6sJd1uGa8oQ5iM3nTf3Aa';
const short = (a: string) => `${a.slice(0, 4)}…${a.slice(-4)}`;

/** A 5x5 mirrored identicon from the address, in DS3 colors. */
function Identicon({seed}: Readonly<{seed: string}>) {
  let h = 2166136261;
  for (const ch of seed) h = Math.imul(h ^ ch.charCodeAt(0), 16777619) >>> 0;
  const cells: React.ReactNode[] = [];
  for (let y = 0; y < 5; y += 1) for (let x = 0; x < 3; x += 1) {
    if (((h >>> (y * 3 + x)) & 1) === 0) continue;
    cells.push(<rect key={`${x}-${y}`} x={x} y={y} width={1} height={1}/>);
    if (x < 2) cells.push(<rect key={`m${x}-${y}`} x={4 - x} y={y} width={1} height={1}/>);
  }
  return <svg className="arena-ident" viewBox="0 0 5 5" aria-hidden="true">{cells}</svg>;
}

type PopupProps = Readonly<{mode: 'connect' | 'confirm'; busy: boolean; cost: bigint; tickets: number; balance: bigint; affordable: boolean; onCancel: () => void; onOk: () => void}>;

/**
 * The demo wallet as a browser-wallet popup (a simulation, no extension and no chain): connect asks to
 * pick the account and then grants the site its permissions; confirm shows the join with its balance
 * change before the player confirms.
 */
function WalletPopup({mode, busy, cost, tickets, balance, affordable, onCancel, onOk}: PopupProps) {
  const [page, setPage] = useState<'account' | 'permissions'>('account');
  const label = mode === 'connect' ? 'Connect a wallet' : 'Approve transaction';
  return <div className="arena-popup-wrap">
    <div className="arena-popup" role="dialog" aria-modal="true" aria-label={label}>
      <header className="arena-popup-top">
        <span className="arena-popup-logo" aria-hidden="true"><Icon d={WALLET}/></span>
        <b>Demo Wallet</b>
        <span className="arena-popup-net"><i aria-hidden="true"/>Solana · simulated</span>
      </header>
      <div className="arena-popup-account">
        <Identicon seed={DEMO_ADDRESS}/>
        <span><b>Account 1</b><small>{short(DEMO_ADDRESS)}</small></span>
        <em>{dollars(balance)}<small>test USDC</small></em>
      </div>
      <div className="arena-popup-origin"><img src="/brand/flashpoint-f-lava.png" alt="" width={18} height={17}/><span>ffflash.trade</span></div>
      {mode === 'connect' && page === 'account' ? <div className="arena-popup-body">
        <h2>Connect with Demo Wallet</h2>
        <p>Select the account to use on this site.</p>
        <label className="arena-popup-pick"><input type="checkbox" checked readOnly/><Identicon seed={DEMO_ADDRESS}/><span><b>Account 1</b><small>{short(DEMO_ADDRESS)} · {dollars(balance)} test USDC</small></span></label>
        <p className="arena-popup-fine">Only connect with sites you trust. This wallet is a simulation: nothing is signed on chain.</p>
      </div> : null}
      {mode === 'connect' && page === 'permissions' ? <div className="arena-popup-body">
        <h2>Connect to ffflash.trade</h2>
        <p>Allow this site to:</p>
        <ul className="arena-popup-perms"><li>See your address, balance and activity</li><li>Ask you to approve transactions</li></ul>
      </div> : null}
      {mode === 'confirm' ? <div className="arena-popup-body">
        <h2>Join Royal Battle</h2>
        <p className="arena-popup-amount">{dollars(-cost)} <small>test USDC</small></p>
        <dl className="arena-popup-rows">
          <div><dt>Tickets</dt><dd>{tickets.toLocaleString('en-US')} × $10</dd></div>
          <div><dt>Into the jackpot</dt><dd>{dollars(SEAT_MICRO * BigInt(tickets))}</dd></div>
          <div><dt>Boost fund</dt><dd>{dollars((TICKET_MICRO - SEAT_MICRO) * BigInt(tickets))}</dd></div>
          <div><dt>Network fee</dt><dd>$0.00 · simulation</dd></div>
          <div><dt>Balance after</dt><dd>{dollars(balance - cost)}</dd></div>
        </dl>
      </div> : null}
      <footer className="arena-popup-actions">
        <button type="button" className="arena-popup-ghost" onClick={mode === 'connect' && page === 'permissions' ? () => setPage('account') : onCancel} disabled={busy}>{mode === 'confirm' ? 'Reject' : page === 'permissions' ? 'Back' : 'Cancel'}</button>
        {mode === 'connect' && page === 'account'
          ? <button type="button" className="arena-popup-primary" onClick={() => setPage('permissions')} autoFocus data-action-key="wallet-next">Next</button>
          : <button type="button" className="arena-popup-primary" onClick={onOk} disabled={busy || !affordable} autoFocus data-action-key={mode === 'connect' ? 'wallet' : 'approve'}>
            {busy ? <><i className="arena-spin" aria-hidden="true"/>{mode === 'connect' ? 'Connecting…' : 'Confirming…'}</> : mode === 'connect' ? 'Connect' : 'Confirm'}
          </button>}
      </footer>
    </div>
  </div>;
}

/** Largest position a demo player can enter (the MODEL source accepts up to 1,000,000 tickets). */
const MAX_TICKETS = 1_000_000;

/** Dollars typed → whole $10 tickets (rounded down), between 0 and what the wallet can pay. */
export function ticketsFor(dollarsTyped: string, balanceMicro: bigint): number {
  if (dollarsTyped.trim().startsWith('-')) return 0;
  const v = Number(dollarsTyped.replace(/[^0-9.]/g, ''));
  if (!Number.isFinite(v) || v <= 0) return 0;
  const byWallet = Number(balanceMicro / TICKET_MICRO);
  return Math.max(0, Math.min(Math.floor(v / 10), byWallet, MAX_TICKETS));
}

/** The amount field of the entry: type dollars or add with the chips; it shows the tickets it buys. */
function AmountInput({tickets, setTickets, balance}: Readonly<{tickets: number; setTickets: (n: number) => void; balance: bigint}>) {
  const [text, setText] = useState(String(tickets * 10));
  const set = (n: number) => { setTickets(Math.max(1, n)); setText(String(Math.max(1, n) * 10)); };
  const max = Math.min(Number(balance / TICKET_MICRO), MAX_TICKETS);
  return <div className="arena-amount">
    <label className="arena-amount-field">
      <span className="arena-amount-cur" aria-hidden="true">$</span>
      <input inputMode="numeric" aria-label="Amount in test USDC" value={text} data-action-key="amount"
        onChange={e => { setText(e.target.value); const n = ticketsFor(e.target.value, balance); setTickets(n); }}
        onBlur={() => setText(String(tickets * 10))}/>
      <span className="arena-amount-unit">test USDC</span>
    </label>
    <div className="arena-amount-chips">
      {[1, 10, 100, 1000].map(n => <button key={n} type="button" onClick={() => set(Math.min(max, tickets + n))} disabled={tickets + n > max}>+{dollars(TICKET_MICRO * BigInt(n)).replace('.00', '')}</button>)}
      <button type="button" onClick={() => set(max)} disabled={max < 1}>Max</button>
    </div>
    <p className="arena-amount-sum"><b>{tickets.toLocaleString('en-US')}</b> {tickets === 1 ? 'ticket' : 'tickets'} · {dollars(TICKET_MICRO * BigInt(tickets))} · balance {dollars(balance)}</p>
  </div>;
}

/** Play → connect the simulated wallet → type the amount → approve the join in the wallet. */
function EntryScreen({ready, step, setStep, tickets, setTickets, wallet, connect, onApprove, onPlay, onRules}: EntryProps) {
  const rulesButton = <button type="button" className="arena-tool" onClick={onRules}>Rules</button>;
  const [busy, setBusy] = useState(false);
  const cost = TICKET_MICRO * BigInt(tickets);
  const balance = wallet?.balanceMicro ?? 0n;
  const affordable = canAfford(balance, tickets, TICKET_MICRO);
  const after = (ms: number, run: () => void) => {
    setBusy(true);
    setTimeout(() => { setBusy(false); run(); }, ms);
  };
  if (step === 'ticket' || step === 'confirm') {
    return <>
      <TopBar>{rulesButton}<WalletChip wallet={wallet}/></TopBar>
      <main className="arena-start arena-entry" id="main-content">
        <p className="arena-entry-k">England v Argentina · Royal Battle</p>
        <h1 className="arena-entry-title">Your position</h1>
        <AmountInput tickets={tickets} setTickets={setTickets} balance={balance}/>
        <p className="arena-entry-note">{balance < TICKET_MICRO ? 'Not enough test USDC.' : tickets < 1 ? 'Enter at least $10: every $10 is a ticket.' : affordable ? 'Every $10 is a ticket: $9 into the jackpot, $1 into the boost fund. More tickets, a bigger share if you survive; one life for the whole position.' : 'Not enough test USDC.'}
          {balance >= WALLET_START_MICRO ? null : <> <button type="button" className="arena-link" onClick={connect}>Top up the demo wallet to {dollars(WALLET_START_MICRO)}</button></>}</p>
        <button type="button" className="arena-play" onClick={() => setStep('confirm')} disabled={!affordable} data-action-key="join">
          <span>Join the battle · {dollars(cost)}</span><small>{tickets.toLocaleString('en-US')} {tickets === 1 ? 'ticket' : 'tickets'} × $10 · test USDC</small>
        </button>
      </main>
      {step === 'confirm' ? <WalletPopup mode="confirm" busy={busy} cost={cost} tickets={tickets} balance={balance} affordable={affordable}
        onCancel={() => setStep('ticket')} onOk={() => { const count = tickets; after(900, () => onApprove(count)); }}/> : null}
    </>;
  }
  return <>
    <TopBar>{rulesButton}</TopBar>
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
      <button type="button" className="arena-play" onClick={onPlay} disabled={!ready} data-action-key="play">
        <span><Icon d={PLAY}/>Play</span><small>$10 ticket · England v Argentina</small>
      </button>
      <p className="arena-fine">Simulation · scripted match · {(CROWD - 1).toLocaleString('en-US')} simulated players and you · test USDC</p>
    </main>
    {step === 'wallet' ? <WalletPopup mode="connect" busy={busy} cost={0n} tickets={0} balance={WALLET_START_MICRO} affordable
      onCancel={() => setStep('start')} onOk={() => after(900, () => { connect(); setStep('ticket'); })}/> : null}
  </>;
}

const useKop = (m: ModelBattle): KopState | null => {
  const store = m.kop;
  return useSyncExternalStore(store ? store.subscribe : NOOP_SUB, store ? store.get : NULL_GET);
};
const NOOP_SUB = () => () => undefined;
const NULL_GET = () => null;

type RunProps = Readonly<{
  session: Session; seed: number; tickets: number; wallet: Wallet | null; onPaid: (prize: bigint) => void; onRestart: () => void; autoplay: boolean;
  /** The rules walkthrough is open: the match waits. */
  rulesOpen: boolean; onRules: () => void;
}>;

function ArenaRun({session, seed, tickets, wallet, onPaid, onRestart, autoplay, rulesOpen, onRules}: RunProps) {
  const {m, journal, eliminations, clock} = session;
  const state = useSyncExternalStore(m.source.subscribe, m.source.getState);
  const ops = useSyncExternalStore(m.actions.subscribe, m.actions.operations);
  const knocked = useSyncExternalStore(eliminations.subscribe, eliminations.get);
  const kop = useKop(m);
  const [, setFrame] = useState(0);
  const [paused, setPaused] = useState(false);
  /** The full-time window: closable, never over the Leaderboard or Profile page; the slot keeps its actions. */
  const [finaleOpen, setFinaleOpen] = useState(true);
  const closeFinale = useCallback(() => setFinaleOpen(false), []);
  /** The page the top bar shows: null is the match; the leaderboard and a profile are pages of their own while the match runs on. */
  const [page, setPage] = useState<Page | null>(null);
  /** The tab of the board under the questions on the match page. */
  const [sideTab, setSideTab] = useState<BoardTab>('board');
  /** The Leaderboard page's period, ranking and search: kept while a player is open, so going back returns to them. */
  const [board, setBoard] = useState<BoardView>({period: 'all', metric: 'profit', query: ''});
  /** The player opened on the Leaderboard page (the Profile page is always you); null shows the leaderboard. */
  const [viewing, setViewing] = useState<string | null>(null);
  const backToBoard = useRef(false);
  const ringShown = useRef(false);
  const ringOut = useRef(new Map<string, number>());
  const showPage = (t: Page | null) => {
    // Back on the match the ring is painted at once: the lobby fill plays only the first time.
    if (t !== null) ringShown.current = true;
    setPage(t);
    window.scrollTo({top: 0});
  };
  // You open on the Profile page; anyone else inside the Leaderboard page, which keeps its tab.
  const openProfile = (address: string) => {
    if (address === MODEL_PLAYER) { setViewing(null); showPage('profile'); return; }
    setViewing(address);
    showPage(page === 'feed' ? 'feed' : 'board');
  };
  /** Questions the player moved past with Next question (no pick: the majority). */
  const [skipped, setSkipped] = useState<ReadonlySet<number>>(new Set());
  /** Start match replay pressed (autoplay starts on its own). */
  const [armed, setArmed] = useState(autoplay);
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
  // The crowd changes only when a round lands or someone joins: read it then, not every frame.
  const crowdKey = view ? `${view.players}/${view.alive}/${view.aliveTickets}/${view.history.length}/${view.rounds.map(r => r.state).join()}` : '';
  const players = useMemo(() => m.inspect().players, [m, crowdKey]);
  const me = view?.player.kind === 'entered' ? view.player : null;
  const out = me?.out ?? false;
  const linePicks = kop?.me?.linePicks;
  const boostCards = out && ui.kind === 'live' && view ? view.rounds.map(c => kopCard(c, linePicks?.get(c.k) ?? 0)) : null;
  const cards = boostCards ?? view?.rounds ?? [];
  const boostAnswerable = !!boostCards?.some(c => c.canPick);
  const focus = ui.kind === 'live' ? ui.focus : null;
  // Two questions on one goal share the window: keep the slower pace until it closes, so the second one
  // keeps its time after the first is answered.
  const pickable = cards.some(c => c.canPick) ? cards.filter(c => c.state === 'round_open').length : 0;
  // The lobby fills, then holds a second before kickoff until Start match replay.
  const lobby = ui.kind === 'not_joined' || ui.kind === 'joining' || ui.kind === 'joined_waiting';
  const ready = lobby && view !== null && view.joinRemainingMs <= 1500;
  const waiting = ready && !armed;

  paceInput.current = () => pace({kind: ui.kind, focus, boostAnswerable, pickable, waiting, autoplay, holding: performance.now() < holdUntil.current, paused: paused || rulesOpen, speed});

  // Autoplay in a frame (the landing's demo): the match stands still while the frame is out of view.
  const onScreen = useRef(true);
  useEffect(() => {
    if (!autoplay || window.parent === window || typeof IntersectionObserver === 'undefined') return;
    const io = new IntersectionObserver(([entry]) => { if (entry) onScreen.current = entry.isIntersecting; });
    io.observe(document.documentElement);
    return () => io.disconnect();
  }, [autoplay]);

  // The director: advance the MODEL clock every animation frame at the current pace.
  useEffect(() => {
    let raf = 0, last = performance.now(), painted = 0;
    const loop = (t: number) => {
      const dt = Math.min(100, t - last), rate = onScreen.current ? paceInput.current() : 0;
      last = t;
      // Paused or settled: no clock, no re-render (a click still re-renders through the stores).
      if (rate > 0) {
        clock.virt += dt * rate;
        m.advance();
        // The clock moves every frame; the scene re-renders at most every 30 ms (about 30 fps).
        if (t - painted >= 30) {
          painted = t;
          setFrame(f => (f + 1) % 1_000_000);
        }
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
  // Each team in its flag colour (teams.ts): the names, the answer buttons and the goals on the timeline.
  const [teamA, teamB] = teamColors(teams);
  const teamStyle = {'--team-a': teamA, '--team-b': teamB} as React.CSSProperties;
  const seen = useRef({applied: 0, goals: 0, out: false, half: false, ended: false, flashId: 0, x: null as bigint | null, scored: false});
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
      // The first answer has no multiplier before it (the page shows none until then).
      reveal.current = {rows: applied.slice(s.applied), until: t + HOLD_MS.answer + 600, from: s.scored ? s.x : null};
      hold(HOLD_MS.answer);
    }
    if (goals > s.goals) {
      show({tone: 'goal', title: 'Goal!', sub: `${teams[0]} ${score[0]}–${score[1]} ${teams[1]}`});
      hold(HOLD_MS.goal);
    }
    if (out && !s.out) {
      show({tone: 'out', title: 'Knocked out', sub: 'Keep calling for a boost next game'});
      hold(HOLD_MS.out);
    }
    if (half && !s.half) {
      show({tone: 'whistle', title: 'Half time', sub: `${teams[0]} ${score[0]}–${score[1]} ${teams[1]}`});
      hold(HOLD_MS.whistle);
    }
    if (ended && !s.ended) {
      show({tone: 'whistle', title: 'Full time', sub: `${teams[0]} ${score[0]}–${score[1]} ${teams[1]}`});
      hold(HOLD_MS.whistle);
    }
    Object.assign(s, {applied: applied.length, goals, out, half, ended, x: x100, scored});
  });
  // Activity: kickoff, the crowd's split and the biggest calls once a window closes, who each answer knocked out.
  const feed = useRef<FeedItem[]>([]);
  const fed = useRef({kickoff: false, closed: new Set<number>(), applied: 0, lives: new Map<string, number>(), nextId: 1});
  useEffect(() => {
    const f = fed.current, add = (tone: FeedItem['tone'], text: string) => { feed.current = [{id: f.nextId++, tone, text}, ...feed.current].slice(0, 60); };
    if (!view) return;
    const big = (list: readonly RingPlayer[]) => [...list].sort((a, b) => b.tickets - a.tickets).slice(0, 3);
    if (ui.kind === 'live' && !f.kickoff) {
      f.kickoff = true;
      add('info', `Kickoff · ${view.players.toLocaleString('en-US')} players · ${dollars(view.pot)} jackpot`);
      add('info', `Biggest positions: ${big(players).map(p => `${handle(p.address, p.tickets)} ${dollars(TICKET_MICRO * BigInt(p.tickets))}`).join(', ')}`);
      for (const p of players) f.lives.set(p.address, p.lives);
    }
    for (const c of view.rounds) {
      if (c.state !== 'window_closed' || f.closed.has(c.k) || !c.tally) continue;
      f.closed.add(c.k);
      const total = c.tally.reduce((a, b) => a + b, 0) || 1;
      add('info', `${titles.current.get(c.k) ?? c.title} ${c.labels.map((l, i) => `${l} ${Math.round((100 * (c.tally![i] ?? 0)) / total)}%`).join(' · ')}`);
      const callers = big(players.filter(p => p.lives > 0 && (p.picks[c.k] ?? 0) > 0 && p.address !== MODEL_PLAYER)).slice(0, 2);
      for (const p of callers) add('call', `${handle(p.address, p.tickets)} ${dollars(TICKET_MICRO * BigInt(p.tickets))} → ${c.labels[(p.picks[c.k] ?? 1) - 1]}`);
    }
    if (applied.length > f.applied) {
      // One line per batch: rounds answered by the same event knock players out together.
      const rows = applied.slice(f.applied);
      const lost = players.filter(p => (f.lives.get(p.address) ?? 0) > 0 && p.lives === 0);
      const lostTickets = lost.reduce((a, p) => a + p.tickets, 0);
      add('answer', `${[...new Set(rows.map(r => r.answer ?? 'Void'))].join(' · ')} · ${lost.length.toLocaleString('en-US')} out · ${dollars(TICKET_MICRO * BigInt(lostTickets))} of positions`);
      for (const p of big(lost.filter(p => p.address !== MODEL_PLAYER)).filter(p => p.tickets >= 100)) add('out', `${handle(p.address, p.tickets)} out · ${dollars(-(TICKET_MICRO * BigInt(p.tickets)))}`);
      const meOut = lost.find(p => p.address === MODEL_PLAYER);
      if (meOut) add('out', `You out · ${dollars(-(TICKET_MICRO * BigInt(meOut.tickets)))}`);
      f.applied = applied.length;
      for (const p of players) f.lives.set(p.address, p.lives);
    }
  });

  // One flash at a time, in order: a goal and a knock-out in the same frame both show.
  useEffect(() => {
    if (!flash) return;
    const id = setTimeout(() => setFlashes(q => (q[0]?.id === flash.id ? q.slice(1) : q)), 1900);
    return () => clearTimeout(id);
  }, [flash]);

  // The claimed prize lands in the simulated wallet once.
  const claimedPrize = ui.kind === 'final_claimed' ? ui.prize : null;
  useEffect(() => {
    if (claimedPrize !== null) onPaid(claimedPrize);
  }, [claimedPrize, onPaid]);

  // Autoplay claims the prize on its own so a recording runs to the payout.
  const claimable = ui.kind === 'final_claim' && !ui.pending;
  useEffect(() => {
    if (!autoplay || !claimable) return;
    const id = setTimeout(() => void m.actions.claim(), 1600);
    return () => clearTimeout(id);
  }, [autoplay, claimable, m]);

  const pot = view?.pot ?? 0n;
  const aliveTickets = view?.aliveTickets ?? 0;
  // On what the player paid: the whole ticket (seat + boost-fund share).
  const ticketMicro = kop ? BigInt(kop.ticketMicro) : TICKET_MICRO;
  // Before kickoff nothing is at stake yet (a battle that never starts refunds every ticket in full): x1.0, PnL zero.
  const started = view?.started ?? false;
  const x100 = started ? multiplierX100(pot, aliveTickets, ticketMicro) : 100n;
  // Until the first question is answered (a counted round) nobody is up or down: positions only, no PnL, no multiplier.
  const scored = applied.some(r => r.reason === REASON.counted);
  // The platform leaderboard: a simulated history of past battles per player (platform.ts), plus this battle live.
  // Drawn only while the Leaderboard or a profile is open, once per crowd size (the crowd is full after the lobby).
  const historyRef = useRef<{n: number; map: ReadonlyMap<string, PlayerHistory>}>({n: -1, map: new Map()});
  if (page !== null && historyRef.current.n !== players.length) historyRef.current = {n: players.length, map: platformHistory(players, MODEL_PLAYER, seed)};
  const history = historyRef.current.map;
  const live = useMemo<LiveBattle>(() => ({
    stakeOf: paidOf, valueOf: scored ? p => positionValue(p, pot, aliveTickets, started) : null, ended, fixture: MATCH,
  }), [scored, pot, aliveTickets, started, ended]);
  // As the leaderboard and the engine split: floor(pot / alive tickets) per ticket.
  // Until the first answer the block shows the position (what was paid), never the $9-a-ticket share at kickoff.
  const shareMicro = me && !scored ? ticketMicro * BigInt(me.tickets) : me && !out && aliveTickets > 0 ? (pot / BigInt(aliveTickets)) * BigInt(me.tickets) : null;
  const revealing = performance.now() < reveal.current.until ? reveal.current.rows : [];
  const pick = (k: number, o: number) => {
    if (boostCards) m.kop?.linePick(k, o);
    else void m.actions.pick(k, o as 1 | 2 | 3);
  };
  const threads = useMemo(() => journal.births.map(b => ({
    k: b.k, from: session.eventsClock[b.cause_seq - 1] ?? 0, to: session.eventsClock[b.answer_seq - 1] ?? FULL_S,
  })), [journal, session.eventsClock]);
  const goals = revealedGoals(journal, view?.reveal?.seq ?? 0);
  // Questions read by half: "before half time" / "before full time", kept per round for its result card.
  const titles = useRef(new Map<number, string>());
  const titleOf = (c: RoundCard) => {
    const known = titles.current.get(c.k);
    if (known) return known;
    const title = arenaTitle(c, view?.half ?? 1, teams);
    titles.current.set(c.k, title);
    return title;
  };
  // Two questions on one goal: one at a time, the one the player can still answer first.
  const open = cards.filter(c => c.state !== 'window_closed');
  // Only a question you can still answer: once both are locked the slot shows your calls, never a locked card again.
  const current = open.find(c => c.canPick && !skipped.has(c.k)) ?? open.find(c => c.canPick) ?? null;
  const later = open.find(c => c !== current && c.canPick) ?? null;

  return <>
    <TopBar>
      <button type="button" className="arena-tool" onClick={() => setPaused(p => !p)}>{paused ? <><Icon d={PLAY}/>Resume</> : <><Icon d={PAUSE}/>Pause</>}</button>
      <button type="button" className="arena-tool" onClick={() => setSpeed(s => (s === 1 ? 2 : 1))} aria-label={`Speed ${speed}x`}>{speed}x</button>
      <button type="button" className="arena-tool" onClick={onRestart}><Icon d={RESTART}/>Restart</button>
      <button type="button" className="arena-tool" onClick={onRules}>Rules</button>
      <nav className="arena-nav" aria-label="Views">
        <button type="button" aria-current={page === null ? 'page' : undefined} data-on={page === null ? 'yes' : 'no'} onClick={() => showPage(null)}>Match</button>
        <button type="button" aria-current={page === 'board' || page === 'feed' ? 'page' : undefined} data-on={page === 'board' || page === 'feed' ? 'yes' : 'no'} onClick={() => { backToBoard.current = false; setViewing(null); showPage('board'); }}>Leaderboard</button>
        <button type="button" aria-current={page === 'profile' ? 'page' : undefined} data-on={page === 'profile' ? 'yes' : 'no'} onClick={() => showPage('profile')}>Profile</button>
      </nav>
      <WalletChip wallet={wallet}/>
    </TopBar>
    {page !== null ? <main className="arena-page" id="main-content" style={teamStyle} data-live-q={current?.canPick || (ui.kind !== 'live' && !ended && ready && !armed) ? 'yes' : 'no'}>
      <div className="arena-live-strip" role="group" aria-label="Match now">
        <span className="arena-strip-score">{teams[0]} <b>{score[0]}–{score[1]}</b> {teams[1]}</span>
        <span>{ui.kind === 'live' || ended ? (ended ? 'FT' : half && clockS <= 2700 ? 'HT' : minuteText(clockS)) : 'Pre-match'}</span>
        <span>Jackpot <b>{dollars(pot)}</b></span>
        <span><b>{(view?.alive ?? 0).toLocaleString('en-US')}</b> / {(view?.players ?? 0).toLocaleString('en-US')} alive</span>
        {scored && !out ? <span>Your × <b>{formatX(x100)}</b></span> : null}
      </div>
      {page === 'profile' || viewing !== null
        ? <PlayerView key={page === 'profile' ? MODEL_PLAYER : viewing} who={page === 'profile' ? MODEL_PLAYER : viewing!} me={MODEL_PLAYER} onOpen={openProfile}
            onBack={page === 'profile' ? null : () => { backToBoard.current = true; setViewing(null); }} players={players} pot={pot} aliveTickets={aliveTickets} started={started} scored={scored}
            x100={x100} history={history} live={live} seed={seed} applied={applied} titles={titles.current} kop={kop}/>
        : <PlatformPage players={players} me={MODEL_PLAYER} history={history} live={live} scored={scored} onOpen={openProfile} view={board} setView={setBoard} focusTitle={backToBoard.current}
            battle={<Board tab={page} setTab={t => setPage(t)} onOpen={openProfile} rows={25} players={players} me={MODEL_PLAYER} pot={pot} aliveTickets={aliveTickets} started={started} scored={scored}
              feed={feed.current}/>}/>}
      {current?.canPick ? <button type="button" className="arena-live-q" onClick={() => showPage(null)}>
        <span>Live question</span><b>{titleOf(current)}</b><em>Answer now ›</em>
      </button> : null}
      {ui.kind !== 'live' && !ended && ready && !armed ? <button type="button" className="arena-live-q" onClick={() => showPage(null)}>
        <span>Lobby full</span><b>Start match replay</b><em>Go ›</em>
      </button> : null}
    </main> : <main className="arena-stage" id="main-content" style={teamStyle}>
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
        <Ring players={players} me={MODEL_PLAYER} grow={lobby && !ringShown.current} outAt={ringOut.current}/>
        {revealing.length > 0 ? <Verdict rows={revealing} titleOf={k => titles.current.get(k)} kop={kop} jump={reveal.current.from !== x100 ? [reveal.current.from, x100] : null}/> : null}
        <div className="arena-core">
          {scored || !me
            ? <><span className="arena-core-label">{me && !out ? 'Your multiplier' : 'Multiplier'}</span>
              <span className="arena-x" key={String(x100)}>{scored ? formatX(x100) : '×—'}</span></>
            : <><span className="arena-core-label">Your position</span>
              <span className="arena-x arena-x-pos">{dollars(ticketMicro * BigInt(me.tickets))}</span></>}
          <span className="arena-core-label">Jackpot</span>
          <span className="arena-pot">{dollars(pot)}</span>
          <span className="arena-alive"><b>{view?.alive ?? 0}</b> / {view?.players ?? 0} alive</span>
        </div>
      </section>

      <section className="arena-side" aria-label="Your game">
        <You me={me} lives={lives} shareMicro={shareMicro} kop={kop} out={out} x100={x100} scored={scored}/>
        {/* One slot of a fixed height: the question to answer, or your locked calls, or the wait. */}
        <div className="arena-slot">
          {ui.kind !== 'live' && !ended ? <Lobby ui={ui} speed={speed} tickets={tickets} ready={ready} armed={armed} onStart={() => setArmed(true)}/>
            : current ? <QuestionCard key={`q${current.k}`} card={current} hint={autoplay ? 0 : journal.births[current.k]?.winner ?? 0} title={titleOf(current)}
                oneMore={!boostCards && open.some(c => c !== current && c.myPick > 0)}
                step={open.length > 1 ? [open.indexOf(current) + 1, open.length] : null} boost={!!boostCards} onPick={pick}
                next={later ? titleOf(later) : null} onNext={later && current.canPick ? () => setSkipped(new Set([current.k])) : null}/>
            : cards.length > 0 ? <Locked cards={cards} titleOf={titleOf} boost={!!boostCards}/>
            : ended ? <FinalPanel ui={ui} kop={kop} onClaim={() => void m.actions.claim()} onRestart={onRestart} onShow={() => setFinaleOpen(true)}/>
            : ui.kind === 'live' ? <p className="arena-idle">{ui.focus === 'halftime' ? 'Half time' : 'Next question at the next goal…'}</p>
            : null}
        </div>
        <Board tab={sideTab} setTab={setSideTab} onOpen={openProfile} rows={8} players={players} me={MODEL_PLAYER} pot={pot} aliveTickets={aliveTickets} started={started} scored={scored}
          feed={feed.current}/>
        <RulesBlock journalSha256={journal.sha256}/>
      </section>

    </main>}
    {/* Fixed overlays outside the page switch: the flash never restarts on a switch; the full-time window shows on the match page only. */}
    {flash ? <div className="arena-flash" data-tone={flash.tone} key={flash.id} aria-hidden="true"><b>{flash.title}</b><span>{flash.sub}</span></div> : null}
    <p className="ui-visually-hidden" role="status">{flash ? `${flash.title}. ${flash.sub}` : ''}</p>
    {ended && finaleOpen && page === null ? <Finale ui={ui} x100={x100} kop={kop} onClaim={() => void m.actions.claim()} onRestart={onRestart} onClose={closeFinale}/> : null}
  </>;
}

type LobbyProps = Readonly<{ui: UiState; speed: number; tickets: number; ready: boolean; armed: boolean; onStart: () => void}>;

function Lobby({ui, speed, tickets, ready, armed, onStart}: LobbyProps) {
  if (ui.kind === 'loading' || !ui.view) return null;
  const v = ui.view;
  if (ready && !armed) {
    return <div className="arena-lobby arena-lobby-ready">
      <span className="arena-lobby-k">You're in · {tickets.toLocaleString('en-US')} {tickets === 1 ? 'ticket' : 'tickets'}</span>
      <span className="arena-lobby-k">{v.players.toLocaleString('en-US')} players · {v.tickets.toLocaleString('en-US')} tickets</span>
      <div className="arena-launch-wrap">
        <span className="arena-launch" aria-hidden="true"><span>Launch the match</span><svg viewBox="0 0 90 28" fill="none" focusable="false"><path d="M83 3C58 0 18 0 8 23M3 14l5 9 11-4"/></svg></span>
        <button type="button" className="arena-play arena-start-replay" onClick={onStart} autoFocus data-action-key="start"><span><Icon d={PLAY}/>Start match replay</span></button>
      </div>
    </div>;
  }
  // The arena runs the lobby at PACE.lobby: count down in wall seconds.
  const left = Math.max(0, Math.ceil(v.joinRemainingMs / 1000 / (PACE.lobby * speed)));
  return <div className="arena-lobby">
    <span className="arena-lobby-k">Kickoff in</span>
    <span className="arena-lobby-n">{left}</span>
    <span className="arena-lobby-k">{v.players.toLocaleString('en-US')} players · {v.tickets.toLocaleString('en-US')} tickets in</span>
  </div>;
}

function You({me, lives, shareMicro, kop, out, x100, scored}: Readonly<{me: {tickets: number; maxLives: 1 | 2} | null; lives: number; shareMicro: bigint | null; kop: KopState | null; out: boolean; x100: bigint | null; scored: boolean}>) {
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
    <span className="arena-you-s">{scored ? `your share if it ended now · ${formatX(x100)}` : `your position · ${me.tickets.toLocaleString('en-US')} ${me.tickets === 1 ? 'ticket' : 'tickets'} × $10`}</span>
  </div>;
}

const TONES = ['a', 'b', 'c'];
function tone(card: Pick<RoundCard, 'outcomes'>, i: number): string {
  if (card.outcomes === 2) return i === 0 ? 'yes' : 'no';
  return i === 2 ? 'd' : TONES[i]!;
}

/** The question as the arena asks it: next goal and equaliser rounds say which half they close with. */
export function arenaTitle(card: Pick<RoundCard, 'kind' | 'team' | 'title'>, half: number, teams: readonly string[]): string {
  const until = half >= 2 ? 'before full time' : 'before half time';
  if (card.kind === ROUND_KIND.next_goal) return `Who scores next ${until}?`;
  if (card.kind === ROUND_KIND.equaliser && (card.team === 1 || card.team === 2)) return `Will ${teams[card.team - 1]} equalise ${until}?`;
  return card.title.replace(/\?$/, '') + '?';
}

/**
 * `hint`: the scripted answer (births[k].winner), marked by a faint dot so a presenter can play the replay right, in
 * boost mode too; 0 for none. `oneMore`: the other question of this goal is answered and this one is not yet: it is
 * its own round, and skipping it plays the majority's answer, which can knock you out.
 */
function QuestionCard({card, hint, title, step, boost, oneMore, onPick, next, onNext}: Readonly<{card: RoundCard; hint: number; title: string; step: readonly [number, number] | null; boost: boolean; oneMore: boolean; onPick: (k: number, o: number) => void; next: string | null; onNext: (() => void) | null}>) {
  const total = 15_000;
  const left = Math.max(0, Math.min(1, card.remainingMs / total));
  const locked = card.myPick > 0;
  return <article className="arena-q" data-boost={boost ? 'yes' : 'no'} data-state={card.state} data-locked={locked ? 'yes' : 'no'}>
    <header>
      <span className="arena-q-tag">{boost ? 'For boost' : card.cause ?? 'Live'}</span>
      {step ? <span className="arena-q-step">Question {step[0]} of {step[1]}</span> : null}
    </header>
    <h2>{title}</h2>
    <div className="arena-q-timer"><i style={{transform: `scaleX(${left})`}}/></div>
    <div className="arena-q-opts" data-n={card.outcomes}>
      {card.labels.map((label, i) => {
        const o = i + 1;
        return <button key={o} type="button" data-tone={tone(card, i)} data-mine={card.myPick === o ? 'yes' : 'no'} data-hint={hint === o ? 'yes' : 'no'}
          disabled={!card.canPick} onClick={() => onPick(card.k, o)} data-action-key={`round:${card.k}`}>
          {label}{card.myPick === o ? <small>Locked</small> : null}
        </button>;
      })}
    </div>
    {!locked && !card.canPick && card.blocked === 'closing' && !boost ? <p className="arena-q-note">Too late · no pick follows the majority</p> : null}
    {!locked && card.canPick && !boost && oneMore ? <p className="arena-q-more" role="status">One more to answer · skip it and you go with the majority: if the majority is wrong, you are out</p> : null}
    {!locked && card.canPick && !boost && !oneMore ? <p className="arena-q-note">{step ? `Answer all ${step[1]}: each is its own round and a wrong one knocks you out · ` : ''}No pick = you go with the majority</p> : null}
    {next ? <div className="arena-q-foot"><span>Up next · {next}</span>{onNext ? <button type="button" className="arena-link arena-q-next" onClick={onNext}>Next question ›</button> : null}</div> : null}
  </article>;
}


/** Your calls while the match decides them: one row per open or closed round, in the question slot. */
function Locked({cards, titleOf, boost}: Readonly<{cards: readonly RoundCard[]; titleOf: (c: RoundCard) => string; boost: boolean}>) {
  return <div className="arena-locked">
    <p className="arena-locked-k">{boost ? 'Your boost answers' : 'Your calls are in'} · waiting for the match</p>
    {cards.map(c => <div key={c.k} className="arena-locked-row"><span>{titleOf(c)}</span>
      <b>{c.myPick > 0 ? c.labels[c.myPick - 1] : boost ? 'no answer' : 'majority'}</b></div>)}
  </div>;
}

/** The answer of the round(s) a goal just decided, over the ring: right or wrong, the knock-outs, the multiplier jump. */
function Verdict({rows, titleOf, kop, jump}: Readonly<{rows: readonly AppliedRow[]; titleOf: (k: number) => string | undefined; kop: KopState | null; jump: readonly [bigint | null, bigint | null] | null}>) {
  const verdicts = rows.map(row => {
    const points = kop?.me?.roundPoints.get(row.k) ?? 0;
    const v = row.winner === 0 ? 'void' : row.wasOut ? (points > 0 ? 'right' : 'watch') : row.myEffective === null ? 'watch' : row.myEffective === row.winner ? 'right' : 'wrong';
    return {row, v};
  });
  const tone = verdicts.some(x => x.v === 'wrong') ? 'wrong' : verdicts.some(x => x.v === 'right') ? 'right' : verdicts.every(x => x.v === 'void') ? 'void' : 'watch';
  const known = rows.every(r => r.knockedOut !== null), out = rows.reduce((a, r) => a + (r.knockedOut ?? 0), 0);
  // No pick plays the majority's answer: say so, or "Right call" reads as if you had answered.
  const skipped = verdicts.filter(({row}) => row.myPick === 0 && !row.wasOut && row.myEffective !== null && row.winner > 0);
  return <div className="arena-verdict" data-tone={tone} role="status">
    <b>{tone === 'right' ? 'Right call' : tone === 'wrong' ? 'Wrong call' : tone === 'void' ? 'Round void' : 'Answered'}</b>
    {verdicts.map(({row, v}) => <span key={row.k} data-v={v}>{titleOf(row.k) ?? row.title} <em>{row.winner > 0 ? row.labels[row.winner - 1] ?? '' : 'void'}</em></span>)}
    {skipped.map(({row, v}) => <span key={`skip${row.k}`} className="arena-verdict-skip">No pick: you went with the majority, {row.labels[row.myEffective! - 1]} · {v === 'right' ? 'it was right, you stay in' : 'it was wrong'}</span>)}
    <span className="arena-verdict-meta">{!known ? 'knock-outs unknown' : out > 0 ? `−${out.toLocaleString('en-US')} out` : 'no one out'}{jump && tone !== 'wrong' ? (jump[0] === null ? ` · your ${formatX(jump[1])}` : ` · ${formatX(jump[0])} → ${formatX(jump[1])}`) : ''}</span>
  </div>;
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
  // Rounded to device pixels: the head moves a fraction of a pixel per render, and an unchanged value is no repaint.
  const dpr = typeof window === 'undefined' ? 1 : Math.min(2, window.devicePixelRatio || 1);
  const x = (c: number) => Math.round(((Math.max(0, Math.min(FULL_S, c)) / FULL_S) * W) * dpr) / dpr;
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
    <line className="arena-tl-glow" x1={0} x2={x(clockS)} y1={22} y2={22}/>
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

type RingPlayer = Readonly<{address: string; tickets: number; lives: number; picks: readonly number[]}>;

const GOLDEN = Math.PI * (3 - Math.sqrt(5));
/** Seat of the i-th of n players on a sunflower spiral inside the ring's annulus (radius 104 to 186). */
function seatAt(i: number, n: number): readonly [number, number] {
  const r = Math.sqrt(104 ** 2 + (186 ** 2 - 104 ** 2) * ((i + 0.5) / Math.max(n, 1))), a = i * GOLDEN;
  return [r * Math.cos(a), r * Math.sin(a)];
}
/** Dot size grows with the position: 1 ticket 1.4, 100 tickets 3.6, 5,000 tickets 5.5. */
const dotR = (tickets: number) => 1.4 + 1.1 * Math.log10(Math.max(1, tickets));

/** A DS3 token's value for the canvas, which cannot read CSS variables itself (the canvas's own color if unset). */
function tokenColor(name: string): string {
  const v = typeof document === 'undefined' ? '' : getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return v || 'currentcolor';
}

/** How fast newcomers appear: each frame draws the share of the waiting dots its time is worth against this many ms (a batch of 90 eases in over about 0.7 s). */
const REVEAL_MS = 300;

/** Newcomer dots to draw in a frame of `dtMs`: the share of the `waiting` ones that time is worth, at least one. */
export function revealCount(waiting: number, dtMs: number): number {
  if (waiting <= 0) return 0;
  return Math.min(waiting, Math.max(1, Math.ceil((waiting * Math.min(REVEAL_MS, Math.max(1, dtMs))) / REVEAL_MS)));
}

/** True when the crowd only gained players, all alive, since the canvas painted `painted`: they go on top. */
export function onlyJoins(painted: Readonly<{n: number; alive: readonly boolean[]}>, crowd: readonly Pick<RingPlayer, 'lives'>[]): boolean {
  return crowd.length > painted.n && crowd.every((p, i) => (i < painted.n ? (p.lives > 0) === painted.alive[i] : p.lives > 0));
}

/**
 * The crowd: every player a dot on a canvas, whales bigger; a knocked-out player flashes and goes dark. Each
 * player keeps a fixed seat (its join order among CROWD seats), so a join only adds a dot. A canvas, not a
 * thousand SVG nodes: a redraw is one pass, cheap enough for every join and knock-out. The model lets the crowd
 * in at whole chain seconds, about 90 at a time; the ring draws the newcomers a few per frame, so it fills
 * smoothly instead of in jumps, and repaints the whole crowd only when a dot changes (a knock-out) or the size
 * does. You sit on top (SVG).
 */
type RingProps = Readonly<{
  players: readonly RingPlayer[]; me: string;
  /** A blank canvas fills in like a join (the lobby, first time on screen) instead of all at once. */
  grow: boolean;
  /** When each player was first drawn out: kept by the run, so coming back to the match never flashes old knock-outs. */
  outAt: Map<string, number>;
}>;

const Ring = memo(function Ring({players, me, grow, outAt}: RingProps) {
  const box = useRef<HTMLDivElement | null>(null);
  const canvas = useRef<HTMLCanvasElement | null>(null);
  /** What the canvas shows: the first `n` crowd dots, each alive or not. */
  const painted = useRef<{n: number; alive: boolean[]}>({n: 0, alive: []});
  const [size, setSize] = useState(0);
  const [tick, setTick] = useState(0);
  const mine = players.find(p => p.address === me) ?? null;
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    setSize(el.clientWidth);
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(([entry]) => entry && setSize(Math.round(entry.contentRect.width)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  // Token colors and the motion preference, read once (a draw can run every 30 ms while the lobby fills).
  const palette = useMemo(() => ({
    text: tokenColor('--ds-text'), whale: tokenColor('--ds-lava-soft'), lava: tokenColor('--ds-lava'),
    dark: tokenColor('--ds-divider'), hit: tokenColor('--ds-negative'),
    still: typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches,
  }), []);
  useEffect(() => {
    if (size === 0) return;
    const c = canvas.current, ctx = c?.getContext('2d');
    if (!c || !ctx) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1), px = Math.round(size * dpr);
    // A new backing store (the first paint, a resize) is blank: paint the whole crowd at once, except while the
    // lobby fills (`grow`), where the first players come in like every later batch.
    const blank = c.width !== px;
    if (blank) { c.width = px; c.height = px; painted.current = {n: 0, alive: []}; }
    const k = px / 432;
    const {text, whale, lava, dark, hit, still} = palette;
    const crowd = players.filter(p => p.address !== me);
    const now = performance.now();
    let flashing = false;
    const dot = (p: RingPlayer, i: number) => {
      const [x, y] = seatAt(i, CROWD - 1), r = dotR(p.tickets);
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      if (p.lives > 0) {
        ctx.globalAlpha = 0.92;
        ctx.fillStyle = p.tickets >= 1000 ? whale : text;
        ctx.fill();
        if (p.tickets >= 1000) { ctx.globalAlpha = 0.55; ctx.strokeStyle = lava; ctx.lineWidth = 2.5; ctx.stroke(); }
      } else {
        const at = outAt.get(p.address) ?? now;
        if (!outAt.has(p.address)) outAt.set(p.address, now);
        const fresh = !still && now - at < 600;
        flashing ||= fresh;
        ctx.globalAlpha = fresh ? 0.95 : 0.45;
        ctx.fillStyle = fresh ? hit : dark;
        ctx.fill();
      }
    };
    if ((!blank || grow) && !still && onlyJoins(painted.current, crowd)) {
      // Newcomers only: draw a share of the waiting dots each frame on top of what is there.
      let raf = 0, last = now;
      const step = (t: number) => {
        const from = painted.current.n, count = revealCount(crowd.length - from, t - last);
        if (count === 0) return;
        last = t;
        ctx.setTransform(k, 0, 0, k, 216 * k, 216 * k);
        for (let i = from; i < from + count; i += 1) {
          dot(crowd[i]!, i);
          painted.current.alive.push(true);
        }
        ctx.globalAlpha = 1;
        painted.current.n = from + count;
        raf = requestAnimationFrame(step);
      };
      raf = requestAnimationFrame(step);
      return () => cancelAnimationFrame(raf);
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, px, px);
    ctx.setTransform(k, 0, 0, k, 216 * k, 216 * k);
    crowd.forEach(dot);
    ctx.globalAlpha = 1;
    painted.current = {n: crowd.length, alive: crowd.map(p => p.lives > 0)};
    // One more pass when the knock-out flash is over.
    if (!flashing) return;
    const id = setTimeout(() => setTick(t => t + 1), 620);
    return () => clearTimeout(id);
  }, [players, me, size, tick, palette, grow, outAt]);
  return <div className="arena-ring" ref={box} aria-hidden="true">
    <canvas ref={canvas}/>
    <svg viewBox="-216 -216 432 432">
      <circle className="arena-ring-line" r={194}/>
      <circle className="arena-ring-line arena-ring-inner" r={98}/>
      {mine ? <g className="arena-seat" data-me="yes" data-alive={mine.lives > 0 ? 'yes' : 'no'} transform="translate(0 -194)">
        <circle className="arena-seat-dot" r={7}/>
        <text className="arena-seat-me" y={-14}>YOU</text>
      </g> : null}
    </svg>
  </div>;
});

/** Scattered confetti: fixed pseudo-random columns, delays and fall times. */
const CONFETTI = Array.from({length: 36}, (_, i) => ({
  left: `${(i * 37) % 100}%`, animationDelay: `${-((i * 53) % 29) / 10}s`, animationDuration: `${2.2 + ((i * 17) % 10) / 6}s`,
} as React.CSSProperties));

/** Full time in the question slot: the split, your result and its actions, after the window is closed. */
function FinalPanel({ui, kop, onClaim, onRestart, onShow}: Readonly<{ui: UiState; kop: KopState | null; onClaim: () => void; onRestart: () => void; onShow: () => void}>) {
  if (ui.kind === 'loading' || !ui.view) return null;
  const v = ui.view;
  const prize = ui.kind === 'final_claim' || ui.kind === 'final_claimed' || ui.kind === 'final_out' || ui.kind === 'final_watch' ? ui.prize : null;
  return <div className="arena-locked arena-final-panel">
    <p className="arena-locked-k">Full time · {v.alive.toLocaleString('en-US')} survivor{v.alive === 1 ? '' : 's'} split {dollars(v.pot)}</p>
    {ui.kind === 'final_claim' ? <button type="button" className="arena-play arena-claim" onClick={onClaim} disabled={ui.pending} data-action-key="claim"><span>Claim {dollars(ui.prize)}</span></button>
      : ui.kind === 'final_claimed' ? <p className="arena-paid">Paid {dollars(ui.prize)}</p>
      : ui.kind === 'ended' ? <p className="arena-locked-k">Settling the jackpot…</p>
      : <div className="arena-locked-row"><span>{prize !== null ? `${dollars(prize)} per surviving ticket` : ''}</span>{kop?.me ? <b>Boost +{dollars(kop.me.boostMicro)}</b> : null}</div>}
    {kop?.me && ui.kind !== 'ended' ? <p className="arena-locked-k">Boost pays only through a win · simulation · test USDC</p> : null}
    <div className="arena-final-actions">
      <button type="button" className="arena-again" onClick={onRestart}><Icon d={RESTART}/>Play again</button>
      {ui.kind !== 'ended' ? <button type="button" className="arena-again" onClick={onShow}>Show result</button> : null}
    </div>
  </div>;
}

function Finale({ui, x100, kop, onClaim, onRestart, onClose}: Readonly<{ui: UiState; x100: bigint | null; kop: KopState | null; onClaim: () => void; onRestart: () => void; onClose: () => void}>) {
  // Escape closes the window too (it sits above the top bar).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    addEventListener('keydown', onKey);
    return () => removeEventListener('keydown', onKey);
  }, [onClose]);
  const close = <button type="button" className="arena-final-close" onClick={onClose} aria-label="Close">×</button>;
  if (ui.kind === 'ended') return <div className="arena-final" data-kind="ended"><b>Full time</b><span>Settling the jackpot…</span></div>;
  if (ui.kind === 'final_claim' || ui.kind === 'final_claimed') {
    const paid = ui.kind === 'final_claimed';
    return <div className="arena-final" data-kind="win" role="dialog" aria-modal="true" aria-label="You survived">
      {close}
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
      {close}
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

type FeedItem = Readonly<{id: number; tone: 'info' | 'call' | 'answer' | 'out'; text: string}>;

const HANDLES = ['tifo', 'ultra', 'curva', 'volley', 'nutmeg', 'panenka', 'rabona', 'offside', 'striker', 'keeper',
  'libero', 'winger', 'regista', 'sweeper', 'false9', 'gegen', 'tiki', 'bicycle', 'golazo', 'hattrick'];
/** A display handle for a simulated player: whales get a whale. prefix. */
export function handle(address: string, tickets: number): string {
  if (address === MODEL_PLAYER) return 'You';
  const n = Number(address.replace(/\D/g, '')) || 0;
  const base = HANDLES[n % HANDLES.length]!;
  return tickets >= 1000 ? `whale.${base}` + (n % 89) : `${base}${n}`;
}

/** What a position cost: $10 a ticket ($9 into the jackpot, $1 into the boost fund). */
const paidOf = (p: Pick<RingPlayer, 'tickets'>): bigint => TICKET_MICRO * BigInt(p.tickets);

/**
 * What a position is worth if the match ended now, as the engine splits: floor(pot / alive tickets) per surviving
 * ticket. Before kickoff nothing is at stake yet: an unstarted battle refunds every ticket in full.
 */
function positionValue(p: Pick<RingPlayer, 'tickets' | 'lives'>, pot: bigint, aliveTickets: number, started: boolean): bigint {
  if (!started) return paidOf(p);
  return p.lives > 0 && aliveTickets > 0 ? (pot / BigInt(aliveTickets)) * BigInt(p.tickets) : 0n;
}

/** PnL if the match ended now, on what the player paid ($10 a ticket); an out position loses all of it. */
export function positionPnl(p: Pick<RingPlayer, 'tickets' | 'lives'>, pot: bigint, aliveTickets: number, started: boolean): bigint {
  return positionValue(p, pot, aliveTickets, started) - paidOf(p);
}

/**
 * The leaderboard order: the alive first, by what their position is worth now (the biggest potential plus once the
 * multiplier is above x1; the biggest positions while every alive ticket is worth less than it cost, from kickoff to
 * the first knock-outs, never the smallest loss first); then the out, by their PnL. Keys are computed once per player.
 */
export function rankPlayers<P extends Pick<RingPlayer, 'tickets' | 'lives'>>(players: readonly P[], pot: bigint, aliveTickets: number, started: boolean): P[] {
  const keyed = players.map(p => {
    const value = positionValue(p, pot, aliveTickets, started);
    return {p, alive: p.lives > 0, key: p.lives > 0 ? value : value - paidOf(p)};
  });
  keyed.sort((a, b) => {
    if (a.alive !== b.alive) return a.alive ? -1 : 1;
    return b.key > a.key ? 1 : b.key < a.key ? -1 : b.p.tickets - a.p.tickets;
  });
  return keyed.map(x => x.p);
}

type BoardTab = 'board' | 'feed';
/** A page of the top bar besides the match: the leaderboard (with the activity) or a player's profile. */
type Page = BoardTab | 'profile';
type BoardProps = Readonly<{
  tab: BoardTab; setTab: (t: BoardTab) => void;
  /** A leaderboard row opens that player (inside the Leaderboard page; you: the Profile page). */
  onOpen: (address: string) => void;
  /** Rows of the leaderboard: a few under the questions, more on its own page. */
  rows: number;
  players: readonly RingPlayer[]; me: string; pot: bigint; aliveTickets: number;
  /** Before kickoff a position is worth its stake. */
  started: boolean;
  /** A question has been answered: PnL shows from then on. */
  scored: boolean;
  feed: readonly FeedItem[];
}>;

/** Leaderboard of this battle by position and the activity feed; a row opens the player (onOpen). */
function Board({tab, setTab, onOpen, rows: rowCount, players, me, pot, aliveTickets, started, scored, feed}: BoardProps) {
  const valueOf = (p: RingPlayer) => positionValue(p, pot, aliveTickets, started);
  const cost = paidOf;
  const sorted = useMemo(() => rankPlayers(players, pot, aliveTickets, started), [players, pot, aliveTickets, started]);
  const mine = players.find(p => p.address === me) ?? null;
  const top = sorted.slice(0, rowCount);
  const rows = mine && !top.includes(mine) ? [...top, mine] : top;
  return <section className="arena-board" aria-label="Leaderboard and activity">
    <div className="arena-tabs" role="tablist">
      {([['board', 'Leaderboard'], ['feed', 'Activity']] as const).map(([id, label]) =>
        <button key={id} type="button" role="tab" aria-selected={tab === id} data-on={tab === id ? 'yes' : 'no'} onClick={() => setTab(id)}>{label}</button>)}
      <span className="arena-tabs-note">Simulated players</span>
    </div>
    {tab === 'board' ? <ol className="arena-lb">
      {rows.map(p => {
        const pnl = valueOf(p) - cost(p), rank = sorted.indexOf(p) + 1;
        return <li key={p.address} data-me={p.address === me ? 'yes' : 'no'} data-alive={p.lives > 0 ? 'yes' : 'no'}>
          <button type="button" onClick={() => onOpen(p.address)}>
            <span className="arena-lb-rank">{rank}</span>
            <span className="arena-lb-name">{handle(p.address, p.tickets)}</span>
            <span className="arena-lb-pos">{dollars(cost(p))}</span>
            <span className="arena-lb-state">{p.lives > 0 ? 'alive' : 'out'}</span>
            <span className="arena-lb-pnl" data-sign={!scored ? 'flat' : pnl > 0n ? 'up' : pnl < 0n ? 'down' : 'flat'}>{!scored ? '—' : `${pnl > 0n ? '+' : ''}${dollars(pnl)}`}</span>
          </button>
        </li>;
      })}
    </ol> : null}
    {tab === 'feed' ? <ul className="arena-feed">
      {feed.length === 0 ? <li data-tone="info">The feed starts at kickoff.</li> : feed.map(item => <li key={item.id} data-tone={item.tone}>{item.text}</li>)}
    </ul> : null}
  </section>;
}

const signed = (v: bigint) => `${v > 0n ? '+' : ''}${dollars(v)}`;
const signOf = (v: bigint) => (v > 0n ? 'up' : v < 0n ? 'down' : 'flat');
/** ROI as the earlier demo's leaderboard writes it (platform.ts roiText). */
const roiX = roiText;
const MATCH = 'England v Argentina';

/** A round avatar with the player's initial, as on the earlier demo's leaderboard. */
function Avatar({name, size}: Readonly<{name: string; size?: 's' | 'xl'}>) {
  const letter = name.replace(/^whale\./, '').charAt(0).toUpperCase() || '?';
  return <span className="arena-av" data-size={size ?? 'm'} aria-hidden="true">{letter}</span>;
}

/** A player's name with the avatar and the simulated id under it (you: "You", the demo wallet). */
function Who({address, tickets, me}: Readonly<{address: string; tickets: number; me: string}>) {
  const name = handle(address, tickets);
  return <span className="arena-who">
    <Avatar name={name}/>
    <span className="arena-who-t"><span className="arena-who-n"><span className="arena-who-name">{name}</span></span>
      <span className="arena-who-id">{address === me ? 'demo wallet' : address}</span></span>
  </span>;
}

/** The Leaderboard page's controls, kept by the run. */
type BoardView = Readonly<{period: Period | 'battle'; metric: 'profit' | 'roi'; query: string}>;

type PlatformProps = Readonly<{
  players: readonly RingPlayer[]; me: string; history: ReadonlyMap<string, PlayerHistory>; live: LiveBattle;
  view: BoardView; setView: (update: (v: BoardView) => BoardView) => void;
  /** Back from a player: the title takes the focus. */
  focusTitle: boolean;
  /** This battle has a counted answer: your own profit shows from then on (you have no past battles). */
  scored: boolean;
  onOpen: (address: string) => void;
  /** This battle's own leaderboard and activity, for the "This battle" period. */
  battle: React.ReactNode;
}>;

const PERIODS = [['week', '7 days'], ['all', 'All time'], ['battle', 'This battle']] as const;
const PLATFORM_ROWS = 50;

/**
 * The Leaderboard page, built as the earlier demo's leaderboard: periods, search, rank by profit or ROI, a podium of
 * the top three, the table with the pinned "You" row, and the biggest single-battle multiples beside it. It ranks the
 * simulated players' simulated past battles plus this battle live; a row opens the player inside this page.
 */
function PlatformPage({players, me, history, live, scored, onOpen, battle, view, setView, focusTitle}: PlatformProps) {
  const {period, metric, query} = view;
  const setPeriod = (p: BoardView['period']) => setView(v => ({...v, period: p}));
  const setMetric = (f: (m: BoardView['metric']) => BoardView['metric']) => setView(v => ({...v, metric: f(v.metric)}));
  const setQuery = (q: string) => setView(v => ({...v, query: q}));
  const ranked = useMemo(() => (period === 'battle' ? [] : platformRows(players, history, period, live, metric)), [players, history, period, live, metric]);
  const rankOf = useMemo(() => new Map(ranked.map((r, i) => [r.address, i + 1])), [ranked]);
  const multiples = useMemo(() => ranked
    .flatMap(r => (r.totals.best === null ? [] : [{address: r.address, tickets: r.tickets, best: r.totals.best}]))
    .sort((a, b) => (b.best.x100 > a.best.x100 ? 1 : b.best.x100 < a.best.x100 ? -1 : 0)).slice(0, 8), [ranked]);
  const needle = query.trim().toLowerCase();
  const rows = useMemo(() => (needle ? ranked.filter(r => handle(r.address, r.tickets).toLowerCase().includes(needle) || r.address.includes(needle)) : ranked).slice(0, PLATFORM_ROWS), [ranked, needle]);
  // Back from a player: the title takes the focus, so the keyboard starts from the page again.
  const title = useRef<HTMLHeadingElement | null>(null);
  useEffect(() => { if (focusTitle) title.current?.focus({preventScroll: true}); }, [focusTitle]);
  const mine = ranked.find(r => r.address === me) ?? null;
  // Before your first counted answer your only battle has no profit to show yet.
  const hide = (r: (typeof ranked)[number]) => !scored && r.address === me;
  const money = (r: (typeof ranked)[number]) => (hide(r) ? '—' : signed(r.totals.profitMicro));
  const podium = needle ? [] : ranked.slice(0, 3);
  return <section className="arena-lbx" aria-label="Leaderboard" data-period={period}>
    <div className="arena-lbx-main">
      <header className="arena-lbx-head">
        <h1 ref={title} tabIndex={-1}>Leaderboard</h1>
        <p className="arena-lbx-sub">Simulated players · past battles are a simulated history · this battle counts live</p>
      </header>
      <div className="arena-lbx-tools">
        <div className="arena-lbx-seg" role="tablist" aria-label="Period">
          {PERIODS.map(([id, label]) => <button key={id} type="button" role="tab" aria-selected={period === id} data-on={period === id ? 'yes' : 'no'} onClick={() => setPeriod(id)}>{label}</button>)}
        </div>
        {period !== 'battle' ? <>
          <label className="arena-lbx-search">
            <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6.5"/><path d="M16 16l4.5 4.5"/></svg>
            <input type="search" placeholder="Search player" aria-label="Find a player" value={query} onChange={e => setQuery(e.target.value)}/>
          </label>
          <button type="button" className="arena-lbx-sort" onClick={() => setMetric(m => (m === 'profit' ? 'roi' : 'profit'))} aria-label={`Ranked by ${metric === 'profit' ? 'profit' : 'ROI'}; rank by ${metric === 'profit' ? 'ROI' : 'profit'}`}>
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4"/></svg>Rank by · {metric === 'profit' ? 'Profit' : 'ROI'}
          </button>
        </> : null}
      </div>
      {period === 'battle' ? battle : <>
        {podium.length === 3 ? <ol className="arena-podium" aria-label="Top three">
          {podium.map((r, i) => <li key={r.address} data-place={i + 1}>
            <button type="button" onClick={() => onOpen(r.address)}>
              <span className="arena-podium-top"><b>#{i + 1}</b><Avatar name={handle(r.address, r.tickets)}/></span>
              <span className="arena-podium-who">{handle(r.address, r.tickets)}</span>
              <span className="arena-podium-val" data-sign={hide(r) ? 'flat' : signOf(r.totals.profitMicro)}>{metric === 'roi' ? (hide(r) ? '—' : roiX(r.totals)) : money(r)}</span>
              <span className="arena-podium-sub">{metric === 'roi' ? money(r) : `ROI ${hide(r) ? '—' : roiX(r.totals)}`} · {r.totals.battles} battles</span>
            </button>
          </li>)}
        </ol> : null}
        <div className="arena-lbx-scroll">
          <table className="arena-lbx-table" data-metric={metric}>
            <caption className="ui-visually-hidden">Platform leaderboard, {period === 'all' ? 'all time' : 'last 7 days'}, by {metric === 'profit' ? 'profit' : 'ROI'}</caption>
            <thead><tr>
              <th scope="col">Rank</th><th scope="col">Player</th>
              <th scope="col" className="arena-lbx-num arena-lbx-pcol" data-on={metric === 'profit' ? 'yes' : 'no'} aria-sort={metric === 'profit' ? 'descending' : undefined}>Profit</th>
              <th scope="col" className="arena-lbx-num arena-lbx-roi" data-on={metric === 'roi' ? 'yes' : 'no'} aria-sort={metric === 'roi' ? 'descending' : undefined}>ROI</th>
              <th scope="col" className="arena-lbx-num arena-lbx-hide">Battles</th>
              <th scope="col" className="arena-lbx-num arena-lbx-hide">Volume</th>
            </tr></thead>
            <tbody>
              {rows.map(r => <tr key={r.address} data-me={r.address === me ? 'yes' : 'no'} onClick={() => onOpen(r.address)}>
                <td className="arena-lbx-rank">{rankOf.get(r.address)}</td>
                <th scope="row"><button type="button" className="arena-lbx-who" onClick={e => { e.stopPropagation(); onOpen(r.address); }}><Who address={r.address} tickets={r.tickets} me={me}/></button></th>
                <td className="arena-lbx-num arena-lbx-profit arena-lbx-pcol" data-sign={hide(r) ? 'flat' : signOf(r.totals.profitMicro)}>{money(r)}</td>
                <td className="arena-lbx-num arena-lbx-roi" data-sign={hide(r) ? 'flat' : signOf(r.totals.profitMicro)}>{hide(r) ? '—' : roiX(r.totals)}</td>
                <td className="arena-lbx-num arena-lbx-hide">{r.totals.battles.toLocaleString('en-US')}</td>
                <td className="arena-lbx-num arena-lbx-hide">{dollars(r.totals.volumeMicro)}</td>
              </tr>)}
            </tbody>
          </table>
          {rows.length === 0 ? <p className="arena-idle">No player matches “{query.trim()}”</p> : null}
          <p className="ui-visually-hidden" role="status">{needle ? (rows.length === 0 ? `No player matches ${query.trim()}` : `${rows.length} players match`) : ''}</p>
        </div>
        {mine ? <button type="button" className="arena-lbx-you" onClick={() => onOpen(me)}>
          <span className="arena-lbx-rank">#{(rankOf.get(me) ?? 0).toLocaleString('en-US')}</span>
          <Who address={me} tickets={mine.tickets} me={me}/>
          <span className="arena-lbx-you-v" data-sign={hide(mine) ? 'flat' : signOf(mine.totals.profitMicro)}>{metric === 'roi' ? (hide(mine) ? '—' : roiX(mine.totals)) : money(mine)}</span>
          <span className="arena-lbx-you-s">of {ranked.length.toLocaleString('en-US')}</span>
        </button> : null}
      </>}
    </div>
    {period !== 'battle' ? <aside className="arena-lbx-side" aria-label="Biggest multiples">
      <div className="arena-lbx-side-h"><h2>Biggest multiples</h2><span>{period === 'all' ? 'All time' : '7 days'}</span></div>
      <p className="arena-lbx-side-rule">Payout ÷ entry · one battle · min. $10 · simulated history</p>
      <ol className="arena-lbx-mults">{multiples.map((m, i) => <li key={m.address} data-me={m.address === me ? 'yes' : 'no'}>
        <button type="button" onClick={() => onOpen(m.address)}>
          <span className="arena-lbx-mult-rank">{i + 1}</span>
          <span className="arena-lbx-mult-body">
            <span className="arena-lbx-mult-who"><Avatar name={handle(m.address, m.tickets)} size="s"/>{handle(m.address, m.tickets)}</span>
            <span className="arena-lbx-mult-match">{m.best.fixture} · Royal Battle</span>
            <span className="arena-lbx-mult-money">{dollars(m.best.stakeMicro)} → <b>{dollars(m.best.payoutMicro)}</b></span>
          </span>
          <b className="arena-lbx-mult-x">{formatX(m.best.x100)}</b>
        </button>
      </li>)}</ol>
    </aside> : null}
  </section>;
}

type PlayerProps = Readonly<{
  /** The player shown: you on the Profile page, anyone opened from the Leaderboard. */
  who: string; me: string; onOpen: (address: string) => void; onBack: (() => void) | null;
  players: readonly RingPlayer[]; pot: bigint; aliveTickets: number; started: boolean;
  /** A question has been answered: PnL, value and the multiplier show from then on. */
  scored: boolean;
  /** The multiplier of every alive ticket now. */
  x100: bigint | null;
  /** The platform history (simulated past battles) and this battle live. */
  history: ReadonlyMap<string, PlayerHistory>; live: LiveBattle; seed: number;
  applied: readonly AppliedRow[]; titles: ReadonlyMap<number, string>; kop: KopState | null;
}>;

const RAIL_ROWS = 12;
const DAY = 86_400;

/** The profit curve of the earlier demo's profile: cumulative profit over the player's battles, oldest first. */
function ProfitCurve({points}: Readonly<{points: readonly bigint[]}>) {
  if (points.length < 3) return <p className="arena-pv-curve-empty">The curve starts after a second battle</p>;
  const W = 600, H = 150;
  const max = points.reduce((a, b) => (b > a ? b : a), 0n), min = points.reduce((a, b) => (b < a ? b : a), 0n);
  const span = max - min || 1n;
  const xy = points.map((v, i) => [(i / (points.length - 1)) * W, H - 6 - Number(((v - min) * 1000n) / span) / 1000 * (H - 12)] as const);
  const line = xy.map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x.toFixed(1)} ${y.toFixed(1)}`).join(' ');
  const zero = H - 6 - Number(((0n - min) * 1000n) / span) / 1000 * (H - 12);
  const end = points[points.length - 1]!;
  return <svg className="arena-pv-curve" data-sign={signOf(end)} viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={`Profit over the battles, now ${signed(end)}`}>
    <path className="arena-pv-curve-zero" d={`M0 ${zero.toFixed(1)} H${W}`}/>
    <path className="arena-pv-curve-area" d={`${line} L${W} ${H} L0 ${H} Z`}/>
    <path className="arena-pv-curve-line" d={line}/>
  </svg>;
}

/**
 * A player, as the earlier demo's profile: the leaderboard on the left, the name, the profit with its curve, the
 * record, and the history of battles (simulated) and this battle's calls. On the Profile page it is you; from the
 * Leaderboard it is the player opened there, with a way back.
 */
function PlayerView({who, me, onOpen, onBack, players, pot, aliveTickets, started, scored, x100, history, live, seed, applied, titles, kop}: PlayerProps) {
  const [period, setPeriod] = useState<Period>('all');
  const [tab, setTab] = useState<'battle' | 'history'>('battle');
  const shown = players.find(p => p.address === who) ?? players.find(p => p.address === me) ?? null;
  const ranked = useMemo(() => platformRows(players, history, 'all', live, 'profit'), [players, history, live]);
  const title = useRef<HTMLHeadingElement | null>(null);
  useEffect(() => title.current?.focus({preventScroll: true}), [shown?.address]);
  const shownAddress = shown?.address ?? '', shownTickets = shown?.tickets ?? 0;
  const past = useMemo(() => (shownAddress && shownAddress !== me ? pastBattles(shownAddress, shownTickets, seed) : []), [shownAddress, shownTickets, me, seed]);
  const inPeriod = useMemo(() => past.filter(b => period === 'all' || b.ageS < 7 * DAY).sort((a, b) => b.ageS - a.ageS), [past, period]);
  if (!shown) return <p className="arena-idle">The profile shows once you join</p>;
  const isMe = shown.address === me;
  const name = handle(shown.address, shown.tickets);
  const row = platformRows([shown], history, period, live, 'profit')[0]!;
  const hideMine = isMe && !scored;
  const value = positionValue(shown, pot, aliveTickets, started), cost = paidOf(shown), pnl = value - cost;
  let run = 0n;
  const curve = [0n, ...inPeriod.map(b => (run += b.payoutMicro - b.stakeMicro)), ...(scored ? [run + pnl] : [])];
  // No pick follows the majority while the player is in. Once out, a pick is refused: your own rows say so
  // (wasOut); for another player who is out, a round without a pick may be after the knock-out, so it says nothing.
  const calls = applied.map(r => {
    const pick = shown.picks[r.k] ?? 0;
    const after = isMe ? r.wasOut : shown.lives === 0 && pick === 0;
    const verdict = r.winner === 0 ? 'void' : pick > 0 ? (pick === r.winner ? 'right' : 'wrong') : after ? (isMe ? 'out' : 'none') : 'skip';
    return {row: r, pick, verdict};
  });
  const meRow = ranked.find(p => p.address === me) ?? null;
  return <div className="arena-pv">
    <aside className="arena-pv-rail" aria-label="Leaderboard">
      <div className="arena-pv-rail-h"><h2>Leaderboard</h2><span>All time · profit</span></div>
      {meRow ? <button type="button" className="arena-pv-you" aria-current={shown.address === me ? 'true' : undefined} onClick={() => onOpen(me)}>
        <Avatar name="You" size="s"/><span className="arena-pv-you-t"><small>Your rank</small>You</span>
        <b>#{(ranked.indexOf(meRow) + 1).toLocaleString('en-US')}</b><em data-sign={scored ? signOf(meRow.totals.profitMicro) : 'flat'}>{scored ? signed(meRow.totals.profitMicro) : '—'}</em>
      </button> : null}
      <ol>{ranked.slice(0, RAIL_ROWS).map((p, i) => <li key={p.address}>
        <button type="button" aria-current={p.address === shown.address ? 'true' : undefined} data-on={p.address === shown.address ? 'yes' : 'no'} onClick={() => onOpen(p.address)}>
          <span className="arena-pv-rail-rank">{i + 1}</span><Avatar name={handle(p.address, p.tickets)} size="s"/>
          <span className="arena-pv-rail-name">{handle(p.address, p.tickets)}</span>
          <em data-sign={p.address === me && !scored ? 'flat' : signOf(p.totals.profitMicro)}>{p.address === me && !scored ? '—' : signed(p.totals.profitMicro)}</em>
        </button>
      </li>)}</ol>
      {onBack ? <button type="button" className="arena-link arena-pv-full" onClick={onBack}>Full leaderboard →</button> : null}
    </aside>
    <section className="arena-pv-main" aria-label={isMe ? 'Your profile' : 'Player'}>
      {onBack ? <button type="button" className="arena-link arena-pv-back" onClick={onBack}>← Leaderboard</button> : null}
      <header className="arena-pv-head">
        <Avatar name={name} size="xl"/>
        <div className="arena-pv-who">
          <h1 ref={title} tabIndex={-1}>{isMe ? 'You' : name}<small>{isMe ? 'Demo wallet · simulation' : 'Simulated player · simulated history'}</small></h1>
          <span>{isMe ? 'demo wallet' : shown.address} · {shown.lives > 0 ? <em data-alive="yes">alive in this battle</em> : <em data-alive="no">out of this battle</em>}</span>
        </div>
      </header>
      <div className="arena-pv-profit">
        <div className="arena-pv-profit-h">
          <span>Profit</span>
          <div className="arena-seg" role="group" aria-label="Period">
            {(['week', 'all'] as const).map(p => <button key={p} type="button" aria-pressed={period === p} data-on={period === p ? 'yes' : 'no'} onClick={() => setPeriod(p)}>{p === 'week' ? '1W' : 'All'}</button>)}
          </div>
        </div>
        <b data-sign={hideMine ? 'flat' : signOf(row.totals.profitMicro)}>{hideMine ? '—' : signed(row.totals.profitMicro)}<small>{period === 'all' ? 'All time' : 'Last 7 days'}{hideMine ? ' · after the first question' : ''}</small></b>
        <ProfitCurve points={curve}/>
      </div>
      <dl className="arena-prof-stats">
        <div><dt>Battles</dt><dd>{row.totals.battles.toLocaleString('en-US')}<small>{row.totals.survived.toLocaleString('en-US')} survived</small></dd></div>
        <div><dt>ROI</dt><dd data-sign={hideMine ? 'flat' : signOf(row.totals.profitMicro)}>{hideMine ? '—' : roiX(row.totals)}<small>payout ÷ staked</small></dd></div>
        <div><dt>Volume</dt><dd>{dollars(row.totals.volumeMicro)}<small>staked</small></dd></div>
        <div><dt>Best multiple</dt><dd>{row.totals.best === null ? '—' : formatX(row.totals.best.x100)}<small>{row.totals.best?.fixture ?? 'one battle'}</small></dd></div>
      </dl>
      <div className="arena-tabs arena-pv-tabs" role="tablist" aria-label="Battles">
        <button type="button" role="tab" aria-selected={tab === 'battle'} data-on={tab === 'battle' ? 'yes' : 'no'} onClick={() => setTab('battle')}>This battle</button>
        <button type="button" role="tab" aria-selected={tab === 'history'} data-on={tab === 'history' ? 'yes' : 'no'} onClick={() => setTab('history')}>History {inPeriod.length}</button>
      </div>
      {tab === 'battle' ? <>
        <dl className="arena-prof-stats">
          <div><dt>Position</dt><dd>{dollars(cost)}<small>{shown.tickets.toLocaleString('en-US')} {shown.tickets === 1 ? 'ticket' : 'tickets'} · {MATCH}</small></dd></div>
          <div><dt>{scored ? 'PnL now' : 'PnL'}</dt><dd data-sign={scored ? signOf(pnl) : 'flat'}>{scored ? signed(pnl) : '—'}<small>{scored ? (shown.lives > 0 ? `value ${dollars(value)} · ${formatX(x100)}` : 'knocked out') : 'after the first question'}</small></dd></div>
          {isMe && kop?.me ? <div><dt>Boost</dt><dd>+{dollars(kop.me.boostMicro)}<small>pays only through a win</small></dd></div> : null}
        </dl>
        <ol className="arena-prof-calls">
          {calls.length > 0 ? <li className="arena-prof-calls-head" aria-hidden="true"><span>Question</span><b>Call</b><i>Answer</i><em>Result</em></li> : null}
          {calls.map(({row: r, pick, verdict}) => <li key={r.k} data-verdict={verdict}>
            <span>{titles.get(r.k) ?? r.title}</span>
            <b>{pick > 0 ? r.labels[pick - 1] : 'no pick'}</b>
            <i>{r.winner > 0 ? r.labels[r.winner - 1] : 'void'}</i>
            <em>{verdict === 'skip' ? 'majority' : verdict === 'none' ? '—' : verdict}</em>
          </li>)}
          {calls.length === 0 ? <li data-verdict="skip"><span>No answered rounds yet</span></li> : null}
        </ol>
      </> : <div className="arena-lbx-scroll">
        {inPeriod.length === 0 ? <p className="arena-idle">{isMe ? 'No past battles: the demo wallet is new' : 'No battles in this period'}</p> : <table className="arena-lbx-table arena-pv-history">
          <caption className="ui-visually-hidden">Past battles, simulated</caption>
          <thead><tr><th scope="col">Battle</th><th scope="col">Result</th><th scope="col" className="arena-lbx-num">Entry</th><th scope="col" className="arena-lbx-num">Payout</th><th scope="col" className="arena-lbx-num">Profit</th></tr></thead>
          <tbody>{[...inPeriod].reverse().map((b, i) => <tr key={i}>
            <th scope="row"><span className="arena-pv-match">{b.fixture}</span> <small>{Math.max(1, Math.round(b.ageS / DAY))} {Math.round(b.ageS / DAY) <= 1 ? 'day' : 'days'} ago</small></th>
            <td><span className="arena-pv-result" data-won={b.payoutMicro > 0n ? 'yes' : 'no'}>{b.payoutMicro > 0n ? `Won ${formatX((b.payoutMicro * 100n) / b.stakeMicro)}` : 'Lost'}</span></td>
            <td className="arena-lbx-num">{dollars(b.stakeMicro)}</td>
            <td className="arena-lbx-num">{dollars(b.payoutMicro)}</td>
            <td className="arena-lbx-num" data-sign={signOf(b.payoutMicro - b.stakeMicro)}>{signed(b.payoutMicro - b.stakeMicro)}</td>
          </tr>)}</tbody>
        </table>}
      </div>}
    </section>
  </div>;
}
