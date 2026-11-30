/** Durable state of one signer in one role on one subject (a keeper or player on a battle; a cancel
 * or a fee withdrawal of a battle; the admin's Config commands): the sender journal of every packet
 * it signed, plus the read cursor and what the executor needs after a restart. Every journal
 * mutation saves the whole state through the store before it resolves (journal.ts), and a packet
 * is persisted before it is sent (sender.ts), so a killed process loses nothing it sent. */
import {
  commitJournalSigned, reserveJournalAdmission, transitionJournal, validateJournalRecord,
  type JournalIdentity, type JournalPort, type JournalRecord, type JournalState, type JournalStatus,
} from '../../../journal.js';
import type { KeeperPendingOpen } from '../driver.js';
import { RunnerRefusal } from './refusal.js';

export const STATE_SCHEMA = 'fp065.battle-cli-state/v1';
const MAX_RECORDS = 512, MAX_ROUNDS = 24, U64_MAX = 18446744073709551615n;
/** One attempt id per packet: `<op key>-a<n>`. Each attempt is its own journal scope, because a
 * scope admits one non-terminal record and an expired packet stays UNKNOWN for ever. A top-up's key
 * carries its target (`topup-<tickets>`), so a later top-up to more tickets is another key; a
 * set-config's its generation (`setcfg-<g>`: a landed key is done for ever, so each hand-over in
 * turn is the next one). */
const KEY_BODY = '(?:(?:open|close|resolve|pick)-\\d{1,3}|topup-[1-9]\\d{0,9}|setcfg-[1-9]\\d{0,2}|start|finalize|create|halftime|end|join|claim|refund|cancel|withdraw|init)';
const KEY = new RegExp(`^${KEY_BODY}$`);
const ID = new RegExp(`^${KEY_BODY}-a[1-9]\\d{0,5}$`);
export type StateRole = 'keeper' | 'player' | 'cancel' | 'fee' | 'config';
/** The op keys each role's state may hold: a key of another role is refused when built and when read. */
const KEYS_BY_ROLE: Readonly<Record<StateRole, RegExp>> = Object.freeze({
  keeper: /^(?:(?:open|close|resolve)-\d{1,3}|start|finalize|create|halftime|end)$/,
  player: /^(?:pick-\d{1,3}|topup-[1-9]\d{0,9}|join|claim|refund)$/,
  cancel: /^cancel$/,
  fee: /^withdraw$/,
  config: /^(?:init|setcfg-[1-9]\d{0,2})$/,
});
/** Journal progress that means the packet executed (a fork may still undo `processed`). Progress,
 * not state: the SDK turns a later failed lookup into state UNKNOWN but keeps the progress. */
const LANDED = new Set(['confirmed', 'finalized']);

/** Where the state lives (a file for the CLI, memory in tests). `save` resolves after the write is
 * durable. One writer only: the store's owner (the CLI's file lock) keeps a second process away. */
export interface StateStore {
  load(): Promise<string | null>;
  save(text: string): Promise<void>;
}
/** `battle` is the subject: the Battle PDA, or the Config PDA for the Config commands (role `config`). */
export type StateBinding = Readonly<{
  role: StateRole; program: string; genesis: string; battle: string; signer: string;
  journal_sha256: string | null; births_sha256: string | null;
}>;
const BINDING_KEYS = ['role', 'program', 'genesis', 'battle', 'signer', 'journal_sha256', 'births_sha256'] as const;

export function opKey(id: string): string {
  return id.replace(/-a[1-9]\d*$/, '');
}
function attempt(id: string): number {
  return Number(id.slice(id.lastIndexOf('-a') + 2));
}
export function terminal(r: JournalRecord): boolean {
  return r.state === 'finalized' || r.state === 'failed';
}
/** The packet executed without error (confirmed or finalized progress). */
export function landedOk(r: JournalRecord): boolean {
  return r.state !== 'failed' && LANDED.has(r.progress) && r.status !== null && r.status.error === null;
}
/** Rounds the chain must hold once this attempt landed: k + 1 for `open-<k>`. */
function roundsAfter(id: string): number | undefined {
  const m = /^open-(\d+)-a/.exec(id);
  return m ? Number(m[1]) + 1 : undefined;
}
/** The signed packet's public fields a runner reads back. */
export function packetFields(r: JournalRecord): { signature: string; lastValidBlockHeight: bigint } {
  const p = JSON.parse(r.packet!) as { signature: string; lastValidBlockHeight: string };
  return { signature: p.signature, lastValidBlockHeight: BigInt(p.lastValidBlockHeight) };
}

function refuse(detail: string): never {
  throw new RunnerRefusal('state', detail);
}
/** The binding's own keys, frozen; a role without op keys is refused. */
function bindingOf(binding: StateBinding): StateBinding {
  const b = Object.freeze(Object.fromEntries(BINDING_KEYS.map(k => [k, binding[k]]))) as StateBinding;
  if (!Object.hasOwn(KEYS_BY_ROLE, b.role)) refuse('binding');
  return b;
}
/** The store of a read-only state: nothing to load again, nothing ever written. */
const READ_ONLY: StateStore = Object.freeze({
  load: async () => null,
  save: async () => { throw new RunnerRefusal('state', 'write'); },
});
function exactKeys(v: unknown, keys: readonly string[], what: string): Record<string, unknown> {
  if (v === null || typeof v !== 'object' || Array.isArray(v)) refuse(what);
  const own = Object.keys(v);
  if (own.length !== keys.length || !keys.every(k => own.includes(k))) refuse(what);
  return v as Record<string, unknown>;
}

export class RunnerState {
  readonly binding: StateBinding;
  readonly cursor: { roundsLenSeen: number; readSlot: bigint };
  private readonly store: StateStore;
  private readonly expiredIds: Set<string>;
  private readonly rows: JournalRecord[];
  /** The first failed durable write: the state is then not trusted again in this process. */
  private failure: unknown = null;
  readonly journal: JournalPort;

  private constructor(store: StateStore, binding: StateBinding, cursor: { roundsLenSeen: number; readSlot: bigint }, expired: Set<string>, rows: JournalRecord[]) {
    this.store = store; this.binding = binding; this.cursor = cursor;
    this.expiredIds = expired; this.rows = rows;
    const self = this;
    const index = (id: string) => {
      const i = self.rows.findIndex(r => r.id === id);
      if (i < 0) throw new Error('invalid journal operation');
      return i;
    };
    this.journal = Object.freeze({
      async reserve(identity: JournalIdentity) {
        const res = reserveJournalAdmission(identity, self.rows);
        if (res.created) {
          const r = res.record;
          if (!ID.test(r.id) || r.scope !== r.id || r.payer !== self.binding.signer || r.genesisHash !== self.binding.genesis) throw new Error('invalid journal operation');
          if (self.rows.length >= MAX_RECORDS) throw new RunnerRefusal('state', 'too many records');
          // Durable first: memory changes only after the write resolved.
          await self.save([...self.rows, r]);
          self.rows.push(r);
        }
        return res;
      },
      async get(id: string) {
        return self.rows.find(r => r.id === id) ?? null;
      },
      async list(filter?: { scope?: string; payer?: string }) {
        return self.rows.filter(r => (filter?.scope === undefined || r.scope === filter.scope) && (filter?.payer === undefined || r.payer === filter.payer));
      },
      async commitSigned(id: string, expectedRevision: number, packet: string, packetSha256: string) {
        const i = index(id);
        const next = commitJournalSigned(self.rows[i]!, expectedRevision, packet, packetSha256);
        await self.save(self.rows.map((r, j) => j === i ? next : r));
        self.rows[i] = next;
        return next;
      },
      async transition(id: string, expectedRevision: number, state: JournalState, status?: JournalStatus | null) {
        const i = index(id);
        const next = transitionJournal(self.rows[i]!, expectedRevision, state, status ?? null);
        await self.save(self.rows.map((r, j) => j === i ? next : r));
        self.rows[i] = next;
        self.observeLanded(next);
        return next;
      },
    });
  }

  /** Open the state of `binding`, or start an empty one. A state of another battle, signer,
   * cluster, program, journal or births file is refused, never reused. */
  static async open(store: StateStore, binding: StateBinding): Promise<RunnerState> {
    const b = bindingOf(binding);
    const text = await store.load();
    if (text === null) {
      const fresh = new RunnerState(store, b, { roundsLenSeen: 0, readSlot: 0n }, new Set(), []);
      await fresh.save();
      return fresh;
    }
    return RunnerState.parse(store, b, text);
  }

  /** A state file's text under `binding`, checked as `open` checks it, that can never be saved
   * (every save refuses 'write'): what a run read before it opened its state, without the lock's
   * owner writing anything. */
  static readOnly(text: string, binding: StateBinding): RunnerState {
    return RunnerState.parse(READ_ONLY, bindingOf(binding), text);
  }

  private static parse(store: StateStore, b: StateBinding, text: string): RunnerState {
    let v: unknown;
    try { v = JSON.parse(text); } catch { refuse('json'); }
    const top = exactKeys(v, ['schema', 'binding', 'cursor', 'expired', 'records'], 'shape');
    if (top.schema !== STATE_SCHEMA) refuse('schema');
    const bound = exactKeys(top.binding, BINDING_KEYS, 'binding');
    if (!BINDING_KEYS.every(k => bound[k] === b[k])) refuse('another battle, signer, cluster or journal');
    const cursor = exactKeys(top.cursor, ['rounds_len_seen', 'read_slot'], 'cursor');
    const seen = cursor.rounds_len_seen, slot = cursor.read_slot;
    if (!Number.isSafeInteger(seen) || (seen as number) < 0 || (seen as number) > MAX_ROUNDS) refuse('cursor');
    if (typeof slot !== 'string' || !/^(0|[1-9]\d{0,19})$/.test(slot) || BigInt(slot) > U64_MAX) refuse('cursor');
    if (!Array.isArray(top.expired) || top.expired.length > MAX_RECORDS || !top.expired.every(id => typeof id === 'string' && ID.test(id))) refuse('expired');
    const expired = new Set(top.expired as string[]);
    if (expired.size !== top.expired.length) refuse('expired');
    if (!Array.isArray(top.records) || top.records.length > MAX_RECORDS) refuse('records');
    const rows: JournalRecord[] = [];
    for (const raw of top.records) {
      let r: JournalRecord;
      try { r = validateJournalRecord(raw); } catch { refuse('record'); }
      if (!ID.test(r.id) || !KEYS_BY_ROLE[b.role].test(opKey(r.id)) || r.scope !== r.id || r.payer !== b.signer || r.genesisHash !== b.genesis || rows.some(x => x.id === r.id)) refuse('record');
      rows.push(r);
    }
    const state = new RunnerState(store, b, { roundsLenSeen: seen as number, readSlot: BigInt(slot as string) }, expired, rows);
    for (const r of rows) state.observeLanded(r);
    return state;
  }

  get records(): readonly JournalRecord[] {
    return this.rows;
  }
  get expired(): ReadonlySet<string> {
    return this.expiredIds;
  }

  serialize(rows: readonly JournalRecord[] = this.rows, expired: ReadonlySet<string> = this.expiredIds): string {
    return JSON.stringify({
      schema: STATE_SCHEMA,
      binding: Object.fromEntries(BINDING_KEYS.map(k => [k, this.binding[k]])),
      cursor: { rounds_len_seen: this.cursor.roundsLenSeen, read_slot: this.cursor.readSlot.toString() },
      expired: [...expired],
      records: rows,
    }) + '\n';
  }

  /** Durable write of everything, the cursor included; it precedes every send. A failed write
   * breaks the state: every later save fails with the same error, and callers that swallow RPC
   * errors must not swallow this one (`broken`). */
  async save(rows: readonly JournalRecord[] = this.rows, expired: ReadonlySet<string> = this.expiredIds): Promise<void> {
    if (this.failure !== null) throw this.failure;
    try { await this.store.save(this.serialize(rows, expired)); } catch (e) { this.failure = e; throw e; }
  }

  get broken(): boolean {
    return this.failure !== null;
  }

  /** A landed attempt raises the cursor to its slot (and, for an open, to its rounds), so no later
   * read can come from a node that has not seen it (review 3b-2: a status node ahead of the read
   * node). Kept in memory until the next save. */
  observeLanded(r: JournalRecord): void {
    if (landedOk(r)) this.observe(BigInt(r.status!.slot), roundsAfter(r.id));
  }

  /** Whether an attempt of `key` executed: then the key is done, never built again. */
  landed(key: string): boolean {
    return this.rows.some(r => opKey(r.id) === key && landedOk(r));
  }

  /** Raise the cursor after a read (kept in memory until the next save). */
  observe(slot: bigint, roundsLen?: number): void {
    if (slot > this.cursor.readSlot) this.cursor.readSlot = slot;
    if (roundsLen !== undefined && roundsLen > this.cursor.roundsLenSeen) this.cursor.roundsLenSeen = roundsLen;
  }

  /** The attempt of `key` that can still land: signed (a crash may fall between commit and send),
   * not terminal, not proven expired. The latest attempt only: earlier ones were proven expired. */
  live(key: string): JournalRecord | undefined {
    let best: JournalRecord | undefined;
    for (const r of this.rows) {
      if (opKey(r.id) !== key || r.packet === null || terminal(r) || this.expiredIds.has(r.id)) continue;
      if (!best || attempt(r.id) > attempt(best.id)) best = r;
    }
    return best;
  }

  /** Refuse an op key of no role, or of another role than this state's. */
  checkKey(key: string): void {
    if (!KEY.test(key) || !KEYS_BY_ROLE[this.binding.role].test(key)) throw new RunnerRefusal('state', 'op key');
  }

  nextId(key: string): string {
    this.checkKey(key);
    const n = this.rows.filter(r => opKey(r.id) === key).reduce((m, r) => Math.max(m, attempt(r.id)), 0);
    return `${key}-a${n + 1}`;
  }

  /** The open in flight for the executor (`pendingOpen`), restored from the journal after a restart. */
  pendingOpen(): KeeperPendingOpen | undefined {
    let best: { k: number; n: number; r: JournalRecord } | undefined;
    for (const r of this.rows) {
      const m = /^open-(\d+)-a(\d+)$/.exec(r.id);
      if (!m || r.packet === null || terminal(r) || this.expiredIds.has(r.id)) continue;
      const k = Number(m[1]), n = Number(m[2]);
      if (!best || k > best.k || (k === best.k && n > best.n)) best = { k, n, r };
    }
    return best ? Object.freeze({ k: best.k, lastValidBlockHeight: packetFields(best.r).lastValidBlockHeight }) : undefined;
  }

  /** The attempt's packet can never land (its blockhash expired and no status exists), or it
   * failed on chain: a new attempt of its key may be built. */
  async expire(id: string): Promise<void> {
    await this.save(this.rows, new Set([...this.expiredIds, id]));
    this.expiredIds.add(id);
  }
}
