/** One single-shot command (create, init-config, set-config, cancel, withdraw-fee), safe to run
 * again after a kill or a lost response: what is done is read from the chain each loop, what is in
 * flight from the durable state, and a packet that can still land is resent, never rebuilt
 * (`act`). Modelled on `runPlayer`: the deadline is checked at every step and in every read retry;
 * a rerun with other arguments while the earlier attempt can still land is refused (`state`) and
 * signs nothing; a duplicate the program refuses harmlessly is re-read, at most 10 times, then the
 * run stops `stalled`. A `reversible` command (set-config: no compare-and-swap) is not done while
 * such an attempt with other arguments can still land, even when the chain shows this run's target
 * at the read: that attempt would undo it. The outcome is `words.ours` when this run sent an
 * attempt with these arguments that did not fail and was not proven gone, or first saw one land (a
 * killed earlier run's); `words.already` when the chain was done by no attempt of this run. */
import type { JournalRecord } from '../../../journal.js';
import { reconcileOperation } from '../../../reconcile.js';
import type { PreparedOperation } from '../../../transaction.js';
import type { SignOnlyWallet } from '../../../wallet.js';
import type { AdmittedBattleChain } from '../admission.js';
import type { BattleOperationContext } from '../packet.js';
import { readChain, type BattleChainPort, type ChainRead } from './chain.js';
import { BATTLE_VISIBLE_WAIT_MS } from './player.js';
import { RunnerRefusal, type RunnerRefusalCategory } from './refusal.js';
import { act, expireIfGone, newSendContext, type PacketCounters, type ProgressEvent } from './send.js';
import { landedOk, opKey, packetFields, terminal, type RunnerState, type StateBinding } from './state.js';

export type SingleCommand = 'create' | 'init-config' | 'set-config' | 'cancel' | 'withdraw-fee';
/** What the chain shows decides: done (with the fields to report), a refusal (category `chain`),
 * a bounded wait (an account a node does not show yet), or the packet to build. */
export type SingleDecision =
  | Readonly<{ done: true; fields?: Readonly<Record<string, unknown>> }>
  | Readonly<{ refuse: string }>
  | Readonly<{ wait: string }>
  | Readonly<{ build: (ctx: BattleOperationContext) => Promise<PreparedOperation> }>;
export type SingleSpec = Readonly<{
  command: SingleCommand;
  role: StateBinding['role'];
  /** The state binding's subject (`battle`): the Battle PDA, or the Config PDA. */
  subject: string;
  /** create: the keeper state's journal and births digests; else null. */
  journal: Readonly<{ journal_sha256: string; births_sha256: string }> | null;
  /** The op key to act on now (set-config: the next generation). */
  key: (state: RunnerState) => string;
  /** Whether an op key is this command's (set-config: every generation). */
  owns: (key: string) => boolean;
  addresses: readonly string[];
  decide: (read: ChainRead) => SingleDecision;
  sameArgs: (r: JournalRecord) => boolean;
  /** The refusal detail of a rerun with other arguments while the earlier attempt can still land. */
  otherInFlight: string;
  /** An attempt with other arguments landing after `done` would undo it (set-config). */
  reversible: boolean;
  benign: readonly number[];
  words: Readonly<{ ours: string; already: string }>;
  /** Reported on every line. */
  fields: Readonly<Record<string, unknown>>;
}>;
export type SingleRunInput = Readonly<{
  chain: BattleChainPort; wallet: SignOnlyWallet; state: RunnerState; admitted: AdmittedBattleChain; reviewFingerprint: string;
}>;
export type SingleRunOptions = Readonly<{
  cuPrice: bigint; sleep: (ms: number) => Promise<void>; clockMs: () => number;
  /** The run stops `stopped` once `clockMs()` passes this (set by the CLI before admission). */
  deadlineAt: number;
  shouldStop?: () => boolean; progress?: (e: ProgressEvent) => void;
  /** Reconcile an attempt in flight at most this often (default every loop). */
  reconcileEveryMs?: number;
}>;
export type SingleReport = Readonly<{
  outcome: string; command: SingleCommand;
  refusal: Readonly<{ category: RunnerRefusalCategory; detail: string }> | null;
  /** The program error of a refused simulation (nothing was signed) or of an on-chain failure. */
  code: number | null;
  /** An attempt of the command's current key can still land (the state keeps it for a rerun). */
  in_flight: boolean;
  packets: PacketCounters;
  signatures: readonly Readonly<{ id: string; signature: string; state: string; expired: boolean }>[];
}> & Readonly<Record<string, unknown>>;

/** More harmless duplicates than this, with the chain still not done: `stalled`. */
const MAX_DUPLICATES = 10;

/** Whether the command's current op key has an attempt that can still land (and has not landed). */
export function singleInFlight(state: RunnerState, spec: Pick<SingleSpec, 'key'>): boolean {
  try { const r = state.live(spec.key(state)); return r !== undefined && !landedOk(r); } catch { return false; }
}

export async function runSingle(input: SingleRunInput, spec: SingleSpec, options: SingleRunOptions): Promise<SingleReport> {
  const { chain, state, admitted } = input;
  const { sleep, clockMs } = options;
  const b0 = state.binding;
  if (b0.role !== spec.role || b0.battle !== spec.subject || b0.signer !== input.wallet.address || b0.program !== admitted.programAddress
    || b0.genesis !== admitted.genesisHash || b0.journal_sha256 !== (spec.journal?.journal_sha256 ?? null) || b0.births_sha256 !== (spec.journal?.births_sha256 ?? null)) {
    throw new RunnerRefusal('state', 'the state belongs to another run');
  }
  if (typeof options.deadlineAt !== 'number' || !Number.isFinite(options.deadlineAt)) throw new RunnerRefusal('arguments', 'deadline');
  const ctx = newSendContext({
    chain, state, wallet: input.wallet, admitted, reviewFingerprint: input.reviewFingerprint, cuPrice: options.cuPrice,
    clockMs, sleep, ...(options.progress ? { progress: options.progress } : {}),
  });
  const stop = () => options.shouldStop?.() === true || clockMs() > options.deadlineAt;
  const every = options.reconcileEveryMs ?? 0;
  const reconciledAt = new Map<string, number>();
  let head: Readonly<{ slot: bigint; blockHeight: bigint }> | null = null;
  /** Track every attempt in flight, and expire the ones proven gone. */
  const reconcileAll = async (force = false) => {
    for (const r of state.records) {
      if (r.packet === null || terminal(r) || state.expired.has(r.id)) continue;
      if (!force && clockMs() - (reconciledAt.get(r.id) ?? -Infinity) < every) continue;
      reconciledAt.set(r.id, clockMs());
      try {
        await reconcileOperation(state.journal, chain.operations, r.id);
        const now = state.records.find(x => x.id === r.id)!;
        if (head && !terminal(now)) await expireIfGone(ctx, now, head);
      } catch (e) { if (state.broken) throw e; /* else tracking only */ }
    }
  };
  const mine = (r: JournalRecord) => spec.owns(opKey(r.id)) && r.packet !== null && spec.sameArgs(r);
  const landedBefore = new Set(state.records.filter(r => mine(r) && landedOk(r)).map(r => r.id));
  // This run sent it and it did not fail (on chain, or by an error status) and was not proven gone,
  // or this run first saw it land (a killed earlier run's attempt with these arguments).
  const ours = () => state.records.some(r => mine(r)
    && ((landedOk(r) && !landedBefore.has(r.id))
      || (ctx.countedSent.has(r.id) && !state.expired.has(r.id) && r.state !== 'failed' && (r.status === null || r.status.error === null))));
  let outcome = 'stopped';
  let refusal: SingleReport['refusal'] = null;
  let code: number | null = null;
  let fields: Readonly<Record<string, unknown>> = {};
  let duplicates = 0;
  let waitingSince: number | null = null;
  try {
    for (;;) {
      if (stop()) { outcome = 'stopped'; break; }
      await reconcileAll();
      const read = await readChain(chain, spec.addresses, state.cursor.readSlot, { sleep, shouldStop: stop });
      head = { slot: read.finalizedSlot, blockHeight: read.height };
      state.observe(read.slot);
      const d = spec.decide(read);
      if ('wait' in d) {
        // An account no node shows yet (a fresh floor): a stale read, for a bounded time.
        waitingSince ??= clockMs();
        if (clockMs() - waitingSince > BATTLE_VISIBLE_WAIT_MS) throw new RunnerRefusal('chain', d.wait);
        options.progress?.({ event: 'waiting', op: spec.key(state), reason: d.wait });
        await sleep(400);
        continue;
      }
      waitingSince = null;
      if ('refuse' in d) { outcome = 'refused'; refusal = { category: 'chain', detail: d.refuse }; break; }
      if ('done' in d) {
        // As of this read: another target that can still land would undo the done Config.
        const live = spec.reversible ? state.live(spec.key(state)) : undefined;
        if (live && !landedOk(live) && read.height <= packetFields(live).lastValidBlockHeight && !spec.sameArgs(live)) throw new RunnerRefusal('state', spec.otherInFlight);
        await reconcileAll(true);
        outcome = ours() ? spec.words.ours : spec.words.already;
        fields = d.fields ?? {};
        break;
      }
      const key = spec.key(state);
      const live = state.live(key);
      if (live && read.height <= packetFields(live).lastValidBlockHeight && !spec.sameArgs(live)) throw new RunnerRefusal('state', spec.otherInFlight);
      const res = await act(ctx, key, read, d.build, spec.benign);
      if (res.outcome === 'refused') { outcome = 'refused'; code = res.code; refusal = { category: 'program-refused', detail: `${key} code ${res.code ?? 'unknown'}` }; break; }
      if (res.outcome === 'duplicate') {
        duplicates += 1;
        if (duplicates > MAX_DUPLICATES) throw new RunnerRefusal('stalled', 'duplicate without effect');
      }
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
  return Object.freeze({
    ...spec.fields, ...fields,
    outcome, command: spec.command, refusal, code, in_flight: singleInFlight(state, spec), packets: ctx.counters,
    signatures: Object.freeze(state.records.filter(r => r.packet !== null).map(r => Object.freeze({ id: r.id, signature: packetFields(r).signature, state: r.state, expired: state.expired.has(r.id) }))),
  });
}
