/** One player command on one battle (join, top-up, pick, claim, refund), safe to run again after a
 * kill or a lost response: what is done is read from the chain (the Entry), what is in flight from
 * the durable state, and a packet that can still land is resent, never rebuilt. A top-up names the
 * target number of tickets, not a delta: a run again after an UNKNOWN top-up re-reads
 * `Entry.tickets` and buys only what is missing (step 2c review), and waits while a top-up to
 * another target can still land (it landed, or is proven gone), so two top-ups never add up. A
 * join or pick run again with other arguments while the earlier attempt can still land is refused
 * ('state'): its bytes are not resent under this command, and nothing new is signed. A pick of a
 * round not opened yet, on a battle live or still joining, waits for the open (bounded by the run's
 * wall bound, signing and persisting nothing), so it is never sent early nor refused for the
 * timing alone; a closed window is still refused. */
import { address, type Address } from '@solana/kit';
import { findAssociatedTokenPda, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import type { JournalRecord } from '../../../journal.js';
import { reconcileOperation } from '../../../reconcile.js';
import type { SignOnlyWallet } from '../../../wallet.js';
import type { AdmittedBattleChain } from '../admission.js';
import { BATTLE_STATE } from '../driver.js';
import { getBattleDecoder, getEntryDecoder, type Battle, type Entry } from '../generated/accounts/index.js';
import { findEntryPda } from '../generated/pdas/index.js';
import { prepareAddTickets, prepareClaimPrize, prepareJoin, prepareRefund, prepareSubmitPick } from '../operations.js';
import type { BattleOperationContext } from '../packet.js';
import type { PreparedOperation } from '../../../transaction.js';
import { attemptArgs } from './attempt.js';
import { readChain, type BattleChainPort } from './chain.js';
import { RunnerRefusal, type RunnerRefusalCategory } from './refusal.js';
import { act, expireIfGone, newSendContext, type PacketCounters, type ProgressEvent } from './send.js';
import { landedOk, opKey, packetFields, terminal, type RunnerState } from './state.js';

export type PlayerCommand =
  | Readonly<{ op: 'join'; tickets: number }>
  | Readonly<{ op: 'top-up'; to: number }>
  | Readonly<{ op: 'pick'; round: number; outcome: number }>
  | Readonly<{ op: 'claim' }>
  | Readonly<{ op: 'refund' }>;

export type PlayerRunInput = Readonly<{
  chain: BattleChainPort; wallet: SignOnlyWallet; state: RunnerState; battle: string;
  admitted: AdmittedBattleChain; reviewFingerprint: string;
}>;
export type PlayerRunOptions = Readonly<{
  cuPrice: bigint; sleep: (ms: number) => Promise<void>; clockMs: () => number;
  progress?: (e: ProgressEvent) => void; shouldStop?: () => boolean;
  /** Give up waiting after this long (default PLAYER_TIMEOUT_MS); the state keeps what is in flight. */
  timeoutMs?: number;
  /** Reconcile an attempt in flight at most this often (default every loop). */
  reconcileEveryMs?: number;
}>;
/** A player run's default bound: above the blockhash expiry horizon (150 blocks, about 75 s on a
 * cluster), so one run can prove a dropped packet gone and rebuild it. */
export const PLAYER_TIMEOUT_MS = 120_000;
/** How long a player waits for a battle no node shows yet (above a cluster's finalized lag of about
 * 13 s) before it refuses 'chain'. */
export const BATTLE_VISIBLE_WAIT_MS = 30_000;
export type PlayerReport = Readonly<{
  /** 'joined' / 'confirmed': this run sent the attempt that did it (it failed neither on chain nor
   * by an error status before finalized, and was not proven gone), or first saw land one with this
   * command's arguments (a killed earlier run's); 'already': the state held a landed attempt when
   * the run started, the work was done by another command's arguments, or by no attempt of this
   * state. Exit 0 for all three. */
  outcome: 'joined' | 'confirmed' | 'already' | 'refused' | 'stopped';
  command: PlayerCommand['op'];
  refusal: Readonly<{ category: RunnerRefusalCategory; detail: string }> | null;
  /** The program error of a refused simulation (nothing was signed). */
  code: number | null;
  /** The entry's tickets after the command, when it exists. */
  tickets: number | null;
  /** An attempt of this command's key can still land (and has not landed): rerun the command. */
  in_flight: boolean;
  packets: PacketCounters;
  signatures: readonly Readonly<{ id: string; signature: string; state: string; expired: boolean }>[];
}>;


function keyOf(c: PlayerCommand): string {
  // A top-up's key carries its target: a later top-up to more tickets is another operation.
  return c.op === 'top-up' ? `topup-${c.to}` : c.op === 'pick' ? `pick-${c.round}` : c.op;
}

/** What the chain shows decides: done (and how), or the packet to build. */
type Decision = Readonly<
  | { done: true; ok: boolean; detail?: string }
  | { done: false; build: (ctx: BattleOperationContext) => Promise<PreparedOperation> }
  | { done: false; wait: string }>;

function decide(c: PlayerCommand, battle: string, battleRow: Parameters<typeof prepareJoin>[1], b: Battle, entry: Entry | null, token: Parameters<typeof prepareJoin>[2] | null): Decision {
  switch (c.op) {
    case 'join':
      if (entry) return { done: true, ok: true };
      if (!token) return { done: true, ok: false, detail: 'no token account' };
      return { done: false, build: ctx => prepareJoin(ctx, battleRow, token, c.tickets) };
    case 'top-up':
      if (!entry) return { done: true, ok: false, detail: 'no entry' };
      if (entry.tickets >= c.to) return { done: true, ok: true };
      if (!token) return { done: true, ok: false, detail: 'no token account' };
      return { done: false, build: ctx => prepareAddTickets(ctx, battleRow, token, c.to - entry.tickets) };
    case 'pick': {
      if (!entry) return { done: true, ok: false, detail: 'no entry' };
      const picked = entry.picks[c.round] ?? 0;
      if (picked !== 0) return picked === c.outcome ? { done: true, ok: true } : { done: true, ok: false, detail: 'picked another outcome' };
      // A battle still joining (the keeper's start not landed) or live whose round has not opened
      // yet: wait for the open (bounded by the run's wall bound), never send early. A closed
      // window is the program's to refuse, as before.
      if ((b.state === BATTLE_STATE.joining || b.state === BATTLE_STATE.live) && c.round >= b.roundsLen) return { done: false, wait: 'round not open' };
      return { done: false, build: ctx => prepareSubmitPick(ctx, battle, c.round, c.outcome) };
    }
    case 'claim':
      if (!entry) return { done: true, ok: false, detail: 'no entry' };
      if (entry.claimed) return { done: true, ok: true };
      if (b.state !== BATTLE_STATE.final) return { done: true, ok: false, detail: 'not final' };
      return { done: false, build: ctx => prepareClaimPrize(ctx, battle) };
    case 'refund':
      if (!entry) return { done: true, ok: false, detail: 'no entry' };
      if (entry.refunded) return { done: true, ok: true };
      if (b.state !== BATTLE_STATE.cancelled) return { done: true, ok: false, detail: 'not cancelled' };
      return { done: false, build: ctx => prepareRefund(ctx, battle) };
  }
}

export async function runPlayer(input: PlayerRunInput, command: PlayerCommand, options: PlayerRunOptions): Promise<PlayerReport> {
  const { chain, state, admitted, battle } = input;
  const { sleep, clockMs } = options;
  const key = keyOf(command);
  const b0 = state.binding;
  if (b0.role !== 'player' || b0.battle !== battle || b0.signer !== input.wallet.address || b0.program !== admitted.programAddress
    || b0.genesis !== admitted.genesisHash || b0.journal_sha256 !== null || b0.births_sha256 !== null) {
    throw new RunnerRefusal('state', 'the state belongs to another run');
  }
  const player = address(input.wallet.address);
  const [entryAddress] = await findEntryPda({ battle: address(battle), player }, { programAddress: admitted.programAddress });
  const [ata] = await findAssociatedTokenPda({ owner: player, mint: admitted.mintAddress, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  const ctx = newSendContext({
    chain, state, wallet: input.wallet, admitted, reviewFingerprint: input.reviewFingerprint, cuPrice: options.cuPrice,
    clockMs, sleep, ...(options.progress ? { progress: options.progress } : {}),
  });
  const counters = ctx.counters;
  const deadline = clockMs() + (options.timeoutMs ?? PLAYER_TIMEOUT_MS);
  let outcome: PlayerReport['outcome'] = 'stopped';
  let refusal: PlayerReport['refusal'] = null;
  let code: number | null = null;
  let tickets: number | null = null;
  let head: Readonly<{ slot: bigint; blockHeight: bigint }> | null = null;
  const reconciledAt = new Map<string, number>();
  /** Track every attempt in flight, and expire the ones proven gone (as the keeper settles). */
  const reconcileAll = async (force = false) => {
    for (const r of state.records) {
      if (r.packet === null || terminal(r) || state.expired.has(r.id)) continue;
      if (!force && clockMs() - (reconciledAt.get(r.id) ?? -Infinity) < (options.reconcileEveryMs ?? 0)) continue;
      reconciledAt.set(r.id, clockMs());
      try {
        await reconcileOperation(state.journal, chain.operations, r.id);
        const now = state.records.find(x => x.id === r.id)!;
        if (head && !terminal(now)) await expireIfGone(ctx, now, head);
      } catch (e) { if (state.broken) throw e; /* else tracking only */ }
    }
  };
  /** A top-up to another target that can still land and has not been seen landing. */
  const otherTopUp = () => command.op === 'top-up' && state.records.some(r => r.packet !== null && opKey(r.id).startsWith('topup-')
    && opKey(r.id) !== key && !terminal(r) && !state.expired.has(r.id) && !landedOk(r));
  // Landed before this run ('already'), or sent or first seen landing in it ('joined' / 'confirmed'),
  // with this command's arguments.
  const landedBefore = new Set(state.records.filter(r => opKey(r.id) === key && landedOk(r)).map(r => r.id));
  const sameArgs = (r: JournalRecord) => {
    if (command.op !== 'join' && command.op !== 'pick') return true;
    const a = attemptArgs(r, admitted.programAddress);
    return command.op === 'join' ? a?.op === 'join' && a.tickets === command.tickets : a?.op === 'pick' && a.outcome === command.outcome;
  };
  // Sent in this run, not proven gone, and not failed: neither on chain nor by an error status
  // before finalized.
  const ours = () => state.records.some(r => opKey(r.id) === key && r.packet !== null && sameArgs(r)
    && ((landedOk(r) && !landedBefore.has(r.id))
      || (ctx.countedSent.has(r.id) && !state.expired.has(r.id) && r.state !== 'failed' && (r.status === null || r.status.error === null))));
  let unseenSince: number | null = null;
  try {
    for (;;) {
      if (options.shouldStop?.() || clockMs() > deadline) { outcome = 'stopped'; break; }
      await reconcileAll();
      const read = await readChain(chain, [battle, entryAddress, ata], state.cursor.readSlot, { sleep, shouldStop: () => options.shouldStop?.() === true || clockMs() > deadline });
      head = { slot: read.finalizedSlot, blockHeight: read.height };
      state.observe(read.slot);
      if (otherTopUp()) {
        options.progress?.({ event: 'waiting', op: key, reason: 'another top-up in flight' });
        await sleep(400);
        continue;
      }
      const [bRow, eRow, tRow] = read.accounts;
      if (!bRow) {
        // A node that has not seen the battle yet (right after create): a stale read, as the keeper,
        // for a bounded time; a battle no node shows is refused.
        unseenSince ??= clockMs();
        if (clockMs() - unseenSince > BATTLE_VISIBLE_WAIT_MS) throw new RunnerRefusal('chain', 'battle account');
        options.progress?.({ event: 'waiting', op: key, reason: 'battle not visible' });
        await sleep(400);
        continue;
      }
      unseenSince = null;
      if (bRow.owner !== admitted.programAddress) throw new RunnerRefusal('chain', 'battle account');
      let b: Battle, entry: Entry | null = null;
      try {
        b = getBattleDecoder().decode(bRow.data);
        if (eRow) {
          if (eRow.owner !== admitted.programAddress) throw new Error('entry owner');
          entry = getEntryDecoder().decode(eRow.data);
        }
      } catch { throw new RunnerRefusal('chain', 'battle or entry bytes'); }
      tickets = entry ? entry.tickets : null;
      const d = decide(command, battle, bRow, b, entry, tRow ?? null);
      if ('wait' in d) {
        options.progress?.({ event: 'waiting', op: key, reason: d.wait });
        await sleep(400);
        continue;
      }
      if (d.done) {
        if (!d.ok) { outcome = 'refused'; refusal = { category: 'chain', detail: d.detail ?? command.op }; break; }
        await reconcileAll(true);
        outcome = ours() ? (command.op === 'join' ? 'joined' : 'confirmed') : 'already';
        break;
      }
      if (command.op === 'join' || command.op === 'pick') {
        // An earlier join or pick of this key with other arguments that can still land: never resend
        // its bytes under this command, and never sign a second one. Once its blockhash is past the
        // finalized height, `act` proves it gone and builds this command's packet instead.
        const live = state.live(key);
        if (live && read.height <= packetFields(live).lastValidBlockHeight && !sameArgs(live)) {
          throw new RunnerRefusal('state', command.op === 'join' ? 'another join in flight with other tickets' : 'another pick in flight with another outcome');
        }
      }
      const res = await act(ctx, key, read, d.build, []);
      if (res.outcome === 'refused') { outcome = 'refused'; code = res.code; refusal = { category: 'program-refused', detail: `${key} code ${res.code ?? 'unknown'}` }; break; }
      await sleep(res.outcome === 'landed' ? 100 : 400);
    }
  } catch (e) {
    if (!(e instanceof RunnerRefusal)) throw e;
    if (e.category === 'stopped') outcome = 'stopped';
    else {
      outcome = 'refused';
      refusal = { category: e.category, detail: e.detail };
    }
  }
  await state.save();
  const pending = state.live(key);
  return Object.freeze({
    outcome, command: command.op, refusal, code, tickets, in_flight: pending !== undefined && !landedOk(pending), packets: counters,
    signatures: Object.freeze(state.records.filter(r => r.packet !== null).map(r => Object.freeze({ id: r.id, signature: packetFields(r).signature, state: r.state, expired: state.expired.has(r.id) }))),
  });
}

/** The ATA a player's payouts go to and its join/top-up pays from. */
export async function playerTokenAccount(player: string, mint: Address): Promise<Address> {
  const [ata] = await findAssociatedTokenPda({ owner: address(player), mint, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  return ata;
}
