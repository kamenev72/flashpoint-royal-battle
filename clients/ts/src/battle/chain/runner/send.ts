/** One program call through the SDK's operation path, with at most one packet per op key that can
 * still land: reserve, sign, persist (read back), send the persisted bytes. A key whose attempt
 * landed is done and never built again. A live attempt is resent byte for byte while its blockhash
 * is valid; only a history search, from a node at or past the finalized slot of the decision, that
 * finds no status after the blockhash expired lets a new attempt be built. A packet the program
 * would refuse is caught by simulation before anything is signed. RPC failures are waits (nothing
 * is lost: what was signed is persisted and resent), bounded per run. */
import type { JournalRecord } from '../../../journal.js';
import { broadcastOperation, persistSignedOperation } from '../../../sender.js';
import type { PreparedOperation } from '../../../transaction.js';
import { signReviewedOperation, type SignOnlyWallet } from '../../../wallet.js';
import type { AdmittedBattleChain } from '../admission.js';
import type { BattleOperationContext } from '../packet.js';
import { instructionErrorName, programErrorCode, RpcFailure, transactionErrorName, type BattleChainPort, type ChainRead } from './chain.js';
import { RunnerRefusal } from './refusal.js';
import { landedOk, opKey, packetFields, type RunnerState } from './state.js';

/** One `--progress` line: what happened to an op key, or (keeper) `opened`: the first read of
 * this run that shows round `round` pickable (the battle live, the round's window not ended, and
 * the round not closed by that read's step), the players' cue to pick. */
export type ProgressEvent =
  | Readonly<{
    event: 'sent' | 'resent' | 'expired' | 'landed' | 'duplicate' | 'refused' | 'waiting';
    op: string; attempt?: number; late_s?: string; code?: number | null; reason?: string;
  }>
  | Readonly<{ event: 'opened'; round: number; op?: undefined; attempt?: undefined; late_s?: undefined; code?: undefined; reason?: undefined }>;
export type PacketCounters = { sent: number; resent: number; landed: number; failed: number; expired: number; sim_refused: number; duplicates: number; rpc_waits: number };
export const newCounters = (): PacketCounters => ({ sent: 0, resent: 0, landed: 0, failed: 0, expired: 0, sim_refused: 0, duplicates: 0, rpc_waits: 0 });

export type SendContext = Readonly<{
  chain: BattleChainPort; state: RunnerState; wallet: SignOnlyWallet; admitted: AdmittedBattleChain;
  reviewFingerprint: string; cuPrice: bigint; clockMs: () => number; sleep: (ms: number) => Promise<void>;
  progress?: (e: ProgressEvent) => void; counters: PacketCounters;
  /** Last resend time per attempt id (ms). */
  resent: Map<string, number>;
  /** Program refusals (simulated or on chain) per op key in this run; not durable, so a restart
   * after the cause is fixed tries again. */
  failures: Map<string, number>;
  /** On-chain failures already counted, by attempt id. */
  countedFailed: Set<string>;
  /** Attempts counted as sent in this run. */
  countedSent: Set<string>;
  /** Consecutive RPC failures in this run. */
  waits: { n: number };
}>;
/** Per-run send state. On-chain failures already in the state when the run starts belong to an
 * earlier run: they do not count again (a restart after the cause is fixed tries again). */
export const newSendState = (state?: RunnerState) => ({
  resent: new Map<string, number>(), failures: new Map<string, number>(),
  countedFailed: new Set<string>(state ? state.records.filter(r => r.state === 'failed').map(r => r.id) : []),
  countedSent: new Set<string>(), waits: { n: 0 },
});

export type SendContextInput = Readonly<{
  chain: BattleChainPort; state: RunnerState; wallet: SignOnlyWallet; admitted: AdmittedBattleChain;
  reviewFingerprint: string; cuPrice: bigint; clockMs: () => number; sleep: (ms: number) => Promise<void>;
  progress?: (e: ProgressEvent) => void;
}>;
/** The one way to build a SendContext (keeper, player and the CLI's create): fresh counters, the
 * per-run send state seeded from the durable state, and the clock and sleep `act` needs. A caller
 * in plain JavaScript cannot leave one out: a missing function is refused here, not on the first
 * simulation retry. */
export function newSendContext(input: SendContextInput): SendContext {
  if (typeof input.sleep !== 'function' || typeof input.clockMs !== 'function') throw new RunnerRefusal('arguments', 'send context');
  if (typeof input.cuPrice !== 'bigint') throw new RunnerRefusal('arguments', 'cu-price');
  const { progress, ...rest } = input;
  return { ...rest, counters: newCounters(), ...newSendState(input.state), ...(progress ? { progress } : {}) };
}
export type ActOutcome = 'sent' | 'resent' | 'waiting' | 'landed' | 'duplicate' | 'refused';
/** What `act` did; `code` is the program error of a refused or duplicate simulation; `late` is the
 * lateness passed by the step that made the attempt's first counted transmission (a resend counts
 * none; a deferred first send counts with the lateness of the step that sent it, not the build's). */
export type ActResult = Readonly<{ outcome: ActOutcome; code: number | null; late?: bigint }>;
const done = (outcome: ActOutcome, code: number | null = null, late?: bigint): ActResult =>
  Object.freeze(late === undefined ? { outcome, code } : { outcome, code, late });

/** A resend of the same bytes at most every 2 s; three program refusals of one op key in a run, or
 * 300 RPC waits in a row, stop it. A simulation the node cannot answer yet (behind the blockhash, a
 * blockhash it lacks) is retried with the same packet up to 10 times, 200 ms apart. */
const RESEND_MS = 2000, MAX_FAILURES = 3, MAX_WAITS = 300, SIM_RETRIES = 10, SIM_RETRY_MS = 200;
/** Simulation errors that say the fee payer cannot pay (a wallet without SOL simulates as
 * AccountNotFound): the operator must fund it; nothing else will help. */
const NO_FUNDS = new Set(['InsufficientFundsForFee', 'InsufficientFundsForRent', 'AccountNotFound', 'InvalidAccountForFee']);
/** Simulation errors of a node that is not there yet: retry. */
const NOT_YET = new Set(['BlockhashNotFound', 'AlreadyProcessed']);

function attemptOf(id: string): number {
  return Number(id.slice(id.lastIndexOf('-a') + 2));
}

/** One bounded wait; the run stops `rpc` after 300 in a row. */
function wait(c: SendContext, key: string, reason: string): ActResult {
  c.waits.n += 1;
  c.counters.rpc_waits += 1;
  c.progress?.({ event: 'waiting', op: key, reason });
  if (c.waits.n >= MAX_WAITS) throw new RunnerRefusal('rpc', `${key} ${reason}`);
  return done('waiting');
}

/** An error from a send or a status call: an RPC failure is a wait; a broken state, another
 * cluster or a sender refusal (profile, journal identity or digest) stops the run. */
function rpcWait(c: SendContext, key: string, e: unknown): ActResult {
  if (c.state.broken) throw e;
  if (e instanceof RunnerRefusal) throw e;
  if (e instanceof Error && e.message === 'RPC genesis mismatch') throw new RunnerRefusal('genesis', key);
  if (e instanceof RpcFailure) return wait(c, key, 'rpc');
  throw new RunnerRefusal('state', `${key}: ${(e instanceof Error ? e.message : 'sender').replace(/[^\x20-\x7e]/g, '').slice(0, 120)}`);
}

function refused(c: SendContext, key: string, code: number | null, onChain: boolean, name = ''): number {
  const n = (c.failures.get(key) ?? 0) + 1;
  c.failures.set(key, n);
  if (onChain) c.counters.failed += 1; else c.counters.sim_refused += 1;
  c.progress?.({ event: 'refused', op: key, code, ...(name ? { reason: name } : {}) });
  if (n >= MAX_FAILURES) throw new RunnerRefusal('program-refused', `${key} ${name || 'code'} ${code ?? ''}`.trim());
  return n;
}

/** Expire an attempt that did not execute once its blockhash is past the finalized height of
 * `head` and a status node at or past the finalized slot has no status for it; the read floor rises
 * to that slot first, so no later read can come from before it (as `act` decides for its key). An
 * executed attempt (confirmed or finalized progress) is waited for, never expired. */
export async function expireIfGone(c: SendContext, r: JournalRecord, head: Readonly<{ slot: bigint; blockHeight: bigint }>): Promise<boolean> {
  if (landedOk(r) || head.blockHeight <= packetFields(r).lastValidBlockHeight) return false;
  const lookup = await c.chain.signatureStatus(packetFields(r).signature);
  if (lookup.seen !== null || lookup.contextSlot < head.slot) return false;
  c.state.observe(head.slot);
  await c.state.expire(r.id);
  c.counters.expired += 1;
  c.progress?.({ event: 'expired', op: opKey(r.id), attempt: attemptOf(r.id) });
  return true;
}

/** The Custom code in a journal status error text (errorText of the transaction error, where Kit's
 * bigints became strings), or null. */
export function codeInText(text: string | null): number | null {
  const m = text ? /"Custom":"?(\d{1,10})"?/.exec(text) : null;
  return m ? Number(m[1]) : null;
}
/** The instruction error variant in a journal status error text, or ''. */
function nameInText(text: string | null): string {
  if (!text) return '';
  try { return instructionErrorName(JSON.parse(text)) ?? ''; } catch { return ''; }
}

/** Broadcast the persisted attempt. A new attempt is the send whatever the RPC answers: it is
 * persisted and will be resent, and it may land even with its response lost. Only an accepted
 * broadcast resets the RPC wait count; one not accepted is a wait. */
async function broadcast(c: SendContext, key: string, id: string, created: boolean, late?: bigint): Promise<ActResult> {
  const before = c.state.records.find(r => r.id === id)!;
  let accepted = false;
  try {
    const rec = await broadcastOperation(c.state.journal, c.chain.operations, id);
    // Not accepted: the call moved the record to UNKNOWN. Unchanged: already further (accepted).
    accepted = rec.revision === before.revision || rec.state !== 'UNKNOWN';
  } catch (e) {
    // Nothing went out (the genesis check failed): one wait; the persisted attempt is resent.
    return rpcWait(c, key, e);
  }
  if (accepted) c.waits.n = 0;
  else if (!created) return wait(c, key, 'send not accepted');
  else wait(c, key, 'send not accepted');
  // The send of an attempt is its first transmission in this run: on creation, or the first
  // accepted resend of one never accepted before (its first send failed before going out).
  if (!c.countedSent.has(id) && (created || before.progress === 'signed')) {
    c.countedSent.add(id);
    c.counters.sent += 1;
    // The lateness of the first transmission, as the step that made it passed it (a deferred first
    // send counts from its own moment, not the build's).
    c.progress?.({ event: 'sent', op: key, attempt: attemptOf(id), ...(late !== undefined ? { late_s: late.toString() } : {}) });
    return done('sent', null, late);
  }
  c.counters.resent += 1;
  c.progress?.({ event: 'resent', op: key, attempt: attemptOf(id) });
  return done('resent');
}

/** One step on `key`: resend the attempt that can still land, prove it gone, or simulate, sign,
 * persist and send a new one. `benign` program codes mean "done meanwhile" (`duplicate`: read
 * again). `late` is this step's lateness (planned time to now); it is reported only with the
 * attempt's first counted transmission. A key of another role than the state's is refused before
 * anything else. */
export async function act(
  c: SendContext, key: string, read: ChainRead,
  build: (ctx: BattleOperationContext) => Promise<PreparedOperation>,
  benign: readonly number[], late?: bigint,
): Promise<ActResult> {
  const { state, chain } = c;
  state.checkKey(key);
  // Attempts of this key that failed on chain (reconcile marks them) count once each.
  for (const r of state.records) {
    if (opKey(r.id) !== key || r.state !== 'failed' || c.countedFailed.has(r.id)) continue;
    c.countedFailed.add(r.id);
    refused(c, key, codeInText(r.status?.error ?? null), true, nameInText(r.status?.error ?? null));
  }
  if (state.landed(key)) {
    // Executed already; the read is behind it (the landed slot raised the floor). Read again.
    return done('landed');
  }
  const live = state.live(key);
  if (live) {
    const { signature, lastValidBlockHeight } = packetFields(live);
    if (read.height <= lastValidBlockHeight) {
      const last = c.resent.get(live.id) ?? -Infinity;
      if (c.clockMs() - last < RESEND_MS) return done('waiting');
      c.resent.set(live.id, c.clockMs());
      return broadcast(c, key, live.id, false, late);
    }
    let lookup;
    try { lookup = await chain.signatureStatus(signature); } catch (e) { return rpcWait(c, key, e); }
    if (lookup.seen && lookup.seen.err === null) {
      // Executed. Only a confirmed or finalized status is trusted (a fork may undo processed).
      if (lookup.seen.commitment === 'processed') return wait(c, key, 'processed only');
      state.observe(lookup.seen.slot, /^open-(\d+)$/.test(key) ? Number(key.slice(5)) + 1 : undefined);
      c.waits.n = 0;
      c.counters.landed += 1;
      c.progress?.({ event: 'landed', op: key, attempt: attemptOf(live.id) });
      return done('landed');
    }
    // A node behind the finalized slot of this decision may simply not have the status yet.
    if (lookup.seen === null && lookup.contextSlot < read.finalizedSlot) return wait(c, key, 'status node behind');
    await state.expire(live.id);
    if (lookup.seen === null) {
      c.counters.expired += 1;
      c.progress?.({ event: 'expired', op: key, attempt: attemptOf(live.id) });
    } else if (!c.countedFailed.has(live.id)) {
      c.countedFailed.add(live.id);
      refused(c, key, programErrorCode(lookup.seen.err), true, instructionErrorName(lookup.seen.err) ?? '');
    }
  }
  if ((c.failures.get(key) ?? 0) >= MAX_FAILURES) throw new RunnerRefusal('program-refused', key);
  let bh;
  try { bh = await chain.latestBlockhash(read.slot); } catch (e) { return rpcWait(c, key, e); }
  let prepared: PreparedOperation;
  try {
    prepared = await build({
      chain: c.admitted, payer: c.wallet.address, reviewFingerprint: c.reviewFingerprint,
      blockhash: bh.blockhash, lastValidBlockHeight: bh.lastValidBlockHeight, computeUnitPriceMicroLamports: c.cuPrice,
    });
  } catch (e) {
    if (e instanceof RunnerRefusal) throw e;
    // A client-side refusal of the packet (operations.ts / keeper.ts): public text only.
    throw new RunnerRefusal('chain', (e instanceof Error ? e.message : 'build').replace(/[^\x20-\x7e]/g, '').slice(0, 160));
  }
  // The simulating node must have the blockhash's bank, not only this read's.
  const minSlot = bh.contextSlot > read.slot ? bh.contextSlot : read.slot;
  let sim: { err: unknown } | null = null;
  let notYet = 'rpc';
  for (let i = 0; i < SIM_RETRIES; i++) {
    if (i > 0) await c.sleep(SIM_RETRY_MS);
    let r;
    try { r = await chain.simulate(prepared.wireBase64, minSlot); } catch (e) {
      if (!(e instanceof RpcFailure)) return rpcWait(c, key, e);
      notYet = 'rpc';
      continue;
    }
    const name = r.err === null || r.err === undefined ? null : transactionErrorName(r.err);
    if (name !== null && NOT_YET.has(name)) { notYet = name; continue; }
    sim = r;
    break;
  }
  if (sim === null) return wait(c, key, `simulate ${notYet}`);
  if (sim.err !== null && sim.err !== undefined) {
    const code = programErrorCode(sim.err);
    if (code !== null && benign.includes(code)) {
      // Already done on chain (a duplicate the program refuses harmlessly): read again.
      c.waits.n = 0;
      c.counters.duplicates += 1;
      c.progress?.({ event: 'duplicate', op: key, code });
      return done('duplicate', code);
    }
    const ix = instructionErrorName(sim.err);
    if (ix !== null) {
      // Any instruction failure is the program's (a Custom code, compute budget, a panic).
      refused(c, key, code, false, ix);
      return done('refused', code);
    }
    const name = transactionErrorName(sim.err) ?? 'error';
    if (NO_FUNDS.has(name)) throw new RunnerRefusal('funds', `${key} ${name}`);
    return wait(c, key, `simulate ${name}`);
  }
  const id = state.nextId(key);
  const identity = { payer: c.wallet.address, genesisHash: c.admitted.genesisHash, reviewFingerprint: c.reviewFingerprint };
  await state.journal.reserve({ id, scope: id, ...identity, messageSha256: prepared.messageSha256 });
  const signed = await signReviewedOperation(c.wallet, prepared, identity);
  await persistSignedOperation(state.journal, id, 0, signed);
  const r = await broadcast(c, key, id, true, late);
  // A first send that did not go out may be resent at once; one that did waits RESEND_MS.
  if (r.outcome === 'sent') c.resent.set(id, c.clockMs());
  return r;
}
