/** A model chain for the keeper runner tests: it decodes the runner's real packets with the
 * generated decoders and applies them to a Battle under the program's keeper-call rules
 * (programs/battle/src/logic.rs), on virtual time. Slots advance with the clock; a packet lands at
 * the next slot unless dropped or expired (block height past its blockhash's last valid height);
 * statuses keep their history; finalized lags the tip. Picks are not modelled: a counted round
 * shows as NobodyPicked, which the parity check treats like any non-void reason. Block height
 * skips every eighth slot. Nodes can lag the tip per method (`lag`), RPC calls can fail
 * (`rpcDown`), and statuses, receipts and sends always come from the tip. Packets: `op` names the
 * first Battle call (open, close, resolve, halftime, end, start, finalize, join, topup, pick,
 * claim, refund). Players (`addPlayer`) have an Entry once joined and a token account of the
 * battle mint; their calls follow programs/battle/src/logic.rs (join, add_tickets, submit_pick,
 * claim_prize, refund), with lives not replayed (an entry stays alive). The admin's calls
 * (init_config, set_config, withdraw_fee) and cancel follow programs/battle/src/lib.rs and logic.rs
 * on a model Config (`setConfig`); `setRow` serves static rows (a synthetic Program and ProgramData,
 * a mint) with their executable flag. */
import { ASSOCIATED_TOKEN_PROGRAM_ADDRESS, AccountState, findAssociatedTokenPda, getTokenCodec, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { address, getBase58Decoder, getCompiledTransactionMessageDecoder, getTransactionDecoder, none, type Address } from '@solana/kit';
import {
  CANCEL_DISCRIMINATOR, CREATE_BATTLE_DISCRIMINATOR, findConfigPda, getCreateBattleInstructionDataDecoder, FLASHPOINT_BATTLE_ERROR__CANNOT_CANCEL, FLASHPOINT_BATTLE_ERROR__FEE_ALREADY_WITHDRAWN,
  FLASHPOINT_BATTLE_ERROR__INVALID_CANCEL_REASON, FLASHPOINT_BATTLE_ERROR__INVALID_MINT, FLASHPOINT_BATTLE_ERROR__INVALID_TREASURY,
  FLASHPOINT_BATTLE_ERROR__INVALID_VAULT, FLASHPOINT_BATTLE_ERROR__NEW_ADMIN_SIGNATURE_REQUIRED, FLASHPOINT_BATTLE_ERROR__NOT_ADMIN,
  FLASHPOINT_BATTLE_ERROR__WRONG_UPGRADE_AUTHORITY, getCancelInstructionDataDecoder, getConfigEncoder, getInitConfigInstructionDataDecoder,
  getSetConfigInstructionDataDecoder, INIT_CONFIG_DISCRIMINATOR, MATCH_TIMEOUT_SECS, SET_CONFIG_DISCRIMINATOR, START_TIMEOUT_SECS,
  WITHDRAW_FEE_DISCRIMINATOR,
} from '../src/battle/chain/index.js';
import {
  ADD_TICKETS_DISCRIMINATOR, BATTLE_STATE, CLAIM_PRIZE_DISCRIMINATOR, CLOSE_WINDOW_DISCRIMINATOR, END_MATCH_DISCRIMINATOR, FINALIZE_DISCRIMINATOR,
  findEntryPda, FLASHPOINT_BATTLE_ERROR__ALREADY_CLAIMED, FLASHPOINT_BATTLE_ERROR__ALREADY_PICKED, FLASHPOINT_BATTLE_ERROR__ALREADY_REFUNDED,
  FLASHPOINT_BATTLE_ERROR__INVALID_TICKETS, FLASHPOINT_BATTLE_ERROR__JOIN_CLOSED, FLASHPOINT_BATTLE_ERROR__NOT_CANCELLED,
  FLASHPOINT_BATTLE_ERROR__NOT_FINAL, FLASHPOINT_BATTLE_ERROR__NOT_OWN_WALLET, FLASHPOINT_BATTLE_ERROR__PLAYER_OUT,
  getAddTicketsInstructionDataDecoder, getEntryEncoder, getJoinInstructionDataDecoder, getSubmitPickInstructionDataDecoder,
  JOIN_DISCRIMINATOR, REFUND_DISCRIMINATOR, SUBMIT_PICK_DISCRIMINATOR, type Entry,
  FLASHPOINT_BATTLE_ERROR__EVENT_TIME_OUT_OF_ORDER, FLASHPOINT_BATTLE_ERROR__FIRST_HALF_ROUND_OPEN,
  FLASHPOINT_BATTLE_ERROR__INVALID_OUTCOME, FLASHPOINT_BATTLE_ERROR__INVALID_OUTCOMES, FLASHPOINT_BATTLE_ERROR__JOIN_STILL_OPEN,
  FLASHPOINT_BATTLE_ERROR__NOT_ENDED, FLASHPOINT_BATTLE_ERROR__NOT_JOINING, FLASHPOINT_BATTLE_ERROR__NOT_KEEPER, FLASHPOINT_BATTLE_ERROR__NOT_LIVE,
  FLASHPOINT_BATTLE_ERROR__ROUND_NOT_OPEN, FLASHPOINT_BATTLE_ERROR__ROUNDS_STILL_OPEN, FLASHPOINT_BATTLE_ERROR__TOO_MANY_OPEN_ROUNDS,
  FLASHPOINT_BATTLE_ERROR__TOO_MANY_ROUNDS, FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED, FLASHPOINT_BATTLE_ERROR__WINDOW_OPEN,
  FLASHPOINT_BATTLE_ERROR__WRONG_HALF, FLASHPOINT_BATTLE_PROGRAM_ADDRESS, getBattleDecoder, getBattleEncoder,
  getCloseWindowInstructionDataDecoder, getOpenRoundInstructionDataDecoder, getResolveRoundInstructionDataDecoder,
  HALFTIME_DISCRIMINATOR, OPEN_ROUND_DISCRIMINATOR, RESOLVE_ROUND_DISCRIMINATOR, ROUND_REASON, ROUND_STATUS, START_BATTLE_DISCRIMINATOR,
  type Battle,
} from '../src/battle/chain/index.js';
import { RpcFailure, type BattleChainPort } from '../src/battle/chain/runner/index.js';
import { decodeBase64, encodeBase64, type JournalStatus } from '../src/index.js';

export const SLOT_MS = 400, BLOCKHASH_BLOCKS = 150n, MAX_OPEN = 4;
const TOO_FEW_PLAYERS = 3, FREE_SLOT = 0xff;

/** A deliberate process death in a test (thrown from a store or a send). */
export class Crash extends Error {}

type Landed = { slot: bigint; err: unknown; wireBase64: string };
type Row = { owner: Address; data: Uint8Array; executable?: boolean };
/** A classic token account of the battle mint (or `mint`), Initialized unless `state` says otherwise. */
type Token = { owner: string; amount: bigint; mint?: Address; state?: AccountState };
export type ModelConfig = { admin: Address; keeper: Address; treasury: Address; mint: Address; bump: number };
/** A player's accounts: the Entry PDA and the associated token account of the battle mint. */
type PlayerKeys = { entry: string; token: string };
/** System program "account already in use"; Token program "insufficient funds"; Anchor-style
 * "account not initialized". */
const ALREADY_IN_USE = 0, INSUFFICIENT_FUNDS = 1, ACCOUNT_FROZEN = 17, NOT_INITIALIZED = 3012;
/** Block height at a slot: every eighth slot is skipped. */
export const heightAt = (slot: bigint): bigint => slot - slot / 8n;
/** Keeper calls: accounts (config, keeper, battle). Start and finalize: (battle). */
const KEEPER_CALLS = ['open', 'close', 'resolve', 'halftime', 'end'];
type Pending = { wireBase64: string; signature: string; sendSlot: bigint; lvbh: bigint; op: string; landAt: bigint };

const same = (a: ArrayLike<number>, b: ArrayLike<number>) => a.length === b.length && Array.from(a).every((x, i) => x === b[i]);
const fail = (code: number) => ({ InstructionError: [2, { Custom: code }] });

export type ModelOptions = Readonly<{
  battle: Address; kickoffUnix: bigint; startMs?: number; matchId: Uint8Array; windowSecs: bigint; deltaSecs: bigint;
  players?: number; minPlayers?: number; golden: Battle;
  /** Slots finalized lags the tip (a real cluster: about 32). */
  finalizedLag?: bigint;
}>;

/** The model cluster's genesis hash (32 bytes of 7, base58). */
export const MODEL_GENESIS = getBase58Decoder().decode(new Uint8Array(32).fill(7));

export class ModelChain {
  ms: number;
  readonly startUnix: bigint;
  battle: Battle;
  readonly address: Address;
  private readonly landed = new Map<string, Landed>();
  private pending: Pending[] = [];
  private readonly lvbhByBlockhash = new Map<string, bigint>();
  private readonly finalizedLag: bigint;
  /** The next packets (by signature) that are accepted but never land, resends included. */
  dropNext = 0;
  private readonly dropped = new Set<string>();
  private readonly droppedWire = new Map<string, string>();
  /** Sends that land but whose response is lost (the sender sees an error). */
  loseResponseNext = 0;
  /** Called after a send is queued (a test arranges a crash here); `lastSent` names its first Battle call. */
  afterSend: (() => void) | null = null;
  lastSent = '';
  /** minContextSlot of every account read, in order. */
  readonly readFloors: bigint[] = [];
  /** A load-balanced RPC: read i is served by a node `readLags[i % n]` slots behind the tip, but
   * never below the requested minContextSlot (empty: always the tip). */
  readLags: readonly number[] = [];
  private readCount = 0;
  /** Every account's bytes after each slot that changed one, for lagging reads. */
  private readonly snapshots: { slot: bigint; accounts: Map<string, Row> }[] = [];
  /** Entries by address, token accounts by address, and each registered player's two. */
  entries = new Map<string, Entry>();
  tokens = new Map<string, Token>();
  readonly players = new Map<string, PlayerKeys>();
  /** Slots each RPC method's node lags the tip (a node behind a requested minContextSlot is never
   * chosen: the pool has one at it). Statuses, receipts and sends come from the tip. */
  lag = { head: 0, read: 0, blockhash: 0, simulate: 0 };
  /** RPC calls that fail before answering (count down per call). */
  rpcDown = { blockhash: 0, simulate: 0, genesis: 0, status: 0 };
  /** The fee payer has no SOL: simulation fails InsufficientFundsForFee. */
  noFunds = false;
  /** Simulation answers this transaction error `times` times (then runs normally). */
  simFail: { error: unknown; times: number } | null = null;
  /** A node behind minContextSlot errors instead of a pool node at it answering. */
  strictMin = false;
  /** The next status lookups come from a node behind the finalized slot (it has none). */
  statusBehind = 0;
  /** Dropped packets: a node on a dead fork answers `processed` for them this many times. */
  forkProcessed = 0;
  /** Dropped packets: a lying status node says they finalized (status and receipt). */
  fakeFinalized = false;
  /** The first packet whose first Battle call is `op` is accepted but never lands (resends too). */
  dropOp: string | null = null;
  /** The first packet whose first Battle call is `op` lands only `slots` slots after it is sent
   * (a resend of it lands as usual). */
  delayOp: { op: string; slots: bigint } | null = null;
  /** Status nodes at the tip without the history: every status and receipt lookup answers none. */
  forgetStatus = false;
  /** The next account reads come from a node that has not seen the battle yet. */
  hideBattle = 0;
  /** Packets whose first Battle call is `op` fail on chain this many times (simulation passes). */
  chainFail: { op: string; times: number } | null = null;
  /** Another cluster answers the sender's genesis check. */
  genesisOverride: string | null = null;
  /** The Config keeper: keeper calls need it as a signer. */
  keeper: string | null = null;
  /** Every send: its signature, first Battle call and the finalized height then. */
  readonly sends: { signature: string; op: string; finalizedHeight: bigint }[] = [];
  private readonly issuedAt = new Map<string, bigint>();
  /** Every packet that landed without error, by op (decoded discriminator). */
  readonly applied: string[] = [];
  /** The Config (null: none at its PDA) and the upgrade authority init_config wants as a signer. */
  config: ModelConfig | null = null;
  configAddress: Address | null = null;
  configBump = 255;
  upgradeAuthority: string | null = null;
  /** Static rows (a synthetic Program and ProgramData, a mint, any account a test serves). */
  readonly rows = new Map<string, Row>();
  /** False: no account at the battle PDA yet (create_battle makes it, under the Config keeper). */
  battleExists = true;
  /** Called when a packet lands (its first Battle call and error); a test changes the chain here. */
  onLand: ((op: string, err: unknown) => void) | null = null;

  constructor(o: ModelOptions) {
    this.ms = o.startMs ?? 0;
    this.finalizedLag = o.finalizedLag ?? 32n;
    this.startUnix = o.kickoffUnix - 30n;
    this.address = o.battle;
    const rounds = o.golden.rounds.map(r => ({ ...r, status: 0, kind: 0, team: 0, outcomes: 0, crossesHalf: 0, causeSeq: 0, openTs: 0n, windowEnd: 0n, eventTs: 0n, reason: 0, winner: 0, majority: 0, openHalf: 0, bonus: 0, slot: 0 }));
    this.battle = {
      ...o.golden, state: BATTLE_STATE.joining, phase: 0, roundsLen: 0, stepsLen: 0, openCount: 0, joinDeadline: o.kickoffUnix,
      lastEventTs: 0n, lastRoundPlusOne: 0, matchId: Uint8Array.from(o.matchId), windowSecs: o.windowSecs, deltaSecs: o.deltaSecs,
      players: o.players ?? 3, minPlayers: o.minPlayers ?? 2, alive: o.players ?? 3, aliveWallets: o.players ?? 3, tickets: o.players ?? 3,
      cancelReason: 0, startedAt: 0n, endedAt: 0n, slots: Uint8Array.from([FREE_SLOT, FREE_SLOT, FREE_SLOT, FREE_SLOT]), rounds,
    } as Battle;
  }

  get slot(): bigint { return BigInt(Math.floor(this.ms / SLOT_MS)); }
  get unix(): bigint { return this.startUnix + BigInt(Math.floor(this.ms / 1000)); }
  get finalizedSlot(): bigint { const s = this.slot - this.finalizedLag; return s > 0n ? s : 0n; }

  /** Advance virtual time; packets land at the slot after the one they were sent in. */
  async sleep(ms: number): Promise<void> {
    const target = this.ms + Math.max(1, Math.ceil(ms));
    while (this.ms < target) {
      const nextSlotMs = (Math.floor(this.ms / SLOT_MS) + 1) * SLOT_MS;
      this.ms = Math.min(target, nextSlotMs);
      this.land();
    }
  }

  /** Register a player with `amount` base units in its token account of the battle mint. */
  async addPlayer(player: string, amount: bigint): Promise<PlayerKeys> {
    const [entry] = await findEntryPda({ battle: this.address, player: address(player) });
    const [token] = await findAssociatedTokenPda({ owner: address(player), mint: this.battle.mint, tokenProgram: TOKEN_PROGRAM_ADDRESS });
    const keys = { entry, token };
    this.players.set(player, keys);
    this.tokens.set(token, { owner: player, amount });
    this.snapshot();
    return keys;
  }

  /** The Config PDA (and bump) of the model; `config` null: no account there. */
  async setConfig(c: ModelConfig | null): Promise<void> {
    const [pda, bump] = await findConfigPda();
    this.configAddress = pda; this.configBump = bump;
    this.config = c === null ? null : { ...c };
    this.snapshot();
  }
  /** Record the current accounts as of this slot (after a test changed `battle` or `tokens`), for
   * reads that lag the tip. */
  touch(): void {
    this.snapshot();
  }
  /** Serve a static row (null removes it). */
  setRow(key: string, row: Row | null): void {
    if (row === null) this.rows.delete(key); else this.rows.set(key, row);
    this.snapshot();
  }

  /** Every account as the tip holds it. */
  private accountsNow(): Map<string, Row> {
    const rows = new Map<string, Row>(this.rows);
    if (this.battleExists) rows.set(this.address, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: this.accountBytes() });
    if (this.config && this.configAddress) rows.set(this.configAddress, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getConfigEncoder().encode(this.config)) });
    for (const [k, e] of this.entries) rows.set(k, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getEntryEncoder().encode(e)) });
    for (const [k, t] of this.tokens) {
      rows.set(k, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getTokenCodec().encode({
        mint: t.mint ?? this.battle.mint, owner: address(t.owner), amount: t.amount, delegate: none(), state: t.state ?? AccountState.Initialized,
        isNative: none(), delegatedAmount: 0n, closeAuthority: none(),
      })) });
    }
    return rows;
  }
  private snapshot(): void {
    const last = this.snapshots[this.snapshots.length - 1];
    const accounts = this.accountsNow();
    if (last && last.slot === this.slot) last.accounts = accounts;
    else this.snapshots.push({ slot: this.slot, accounts });
  }
  private accountsAt(slot: bigint): Map<string, Row> {
    let found = this.snapshots[0]!.accounts;
    for (const s of this.snapshots) if (s.slot <= slot) found = s.accounts;
    return found;
  }

  private land(): void {
    if (this.snapshots.length === 0) this.snapshot();
    const keep: Pending[] = [];
    for (const p of this.pending) {
      if (p.landAt > this.slot) { keep.push(p); continue; }
      if (heightAt(this.slot) > p.lvbh || this.landed.has(p.signature)) continue; // expired or a duplicate
      const forced = this.chainFail && this.chainFail.times > 0 && p.op === this.chainFail.op;
      if (forced) this.chainFail!.times -= 1;
      const err = forced ? fail(FLASHPOINT_BATTLE_ERROR__NOT_LIVE) : this.execute(decodeBase64(p.wireBase64), true);
      this.landed.set(p.signature, { slot: this.slot, err, wireBase64: p.wireBase64 });
      this.onLand?.(p.op, err);
      if (err === null || this.onLand) this.snapshot();
    }
    this.pending = keep;
  }

  /** Run the packet's Battle instructions in order on a copy; commit only if all succeed. */
  private execute(wire: Uint8Array, commit: boolean): unknown {
    const tx = getTransactionDecoder().decode(wire);
    const m = getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
    if (m.version !== 'legacy') throw new Error('model: Battle packets are legacy messages');
    const b: Battle = { ...this.battle, rounds: this.battle.rounds.map(r => ({ ...r })), slots: Uint8Array.from(this.battle.slots) } as Battle;
    const entries = new Map([...this.entries].map(([k, e]) => [k, { ...e, picks: Uint8Array.from(e.picks) }]));
    const tokens = new Map([...this.tokens].map(([k, t]) => [k, { ...t }]));
    let config: ModelConfig | null = this.config ? { ...this.config } : null;
    let battleExists = this.battleExists;
    const ops: string[] = [];
    const now = this.unix;
    for (const ix of m.instructions) {
      const program = m.staticAccounts[ix.programAddressIndex];
      const data = Uint8Array.from(ix.data ?? []), d = data.subarray(0, 8);
      const accounts = (ix.accountIndices ?? []).map(i => ({ key: m.staticAccounts[i]!, signer: i < m.header.numSignerAccounts }));
      if (program === ASSOCIATED_TOKEN_PROGRAM_ADDRESS) {
        // Create idempotent (payer, ata, owner, mint, ...): a new empty account of the owner.
        const ata = accounts[1]!.key;
        if (!tokens.has(ata)) tokens.set(ata, { owner: accounts[2]!.key, amount: 0n });
        continue;
      }
      if (program !== FLASHPOINT_BATTLE_PROGRAM_ADDRESS) continue;
      const signed = (i: number) => accounts[i]?.signer === true;
      const configCall = [INIT_CONFIG_DISCRIMINATOR, SET_CONFIG_DISCRIMINATOR, CANCEL_DISCRIMINATOR, WITHDRAW_FEE_DISCRIMINATOR, CREATE_BATTLE_DISCRIMINATOR].some(x => same(d, x));
      if (configCall) {
        // Every one of them reads Config at account 0, its PDA.
        if (accounts[0]?.key !== this.configAddress) return fail(NOT_INITIALIZED);
        let code: number | null = null;
        if (same(d, CREATE_BATTLE_DISCRIMINATOR)) {
          // (config, keeper, battle, vault, mint, ...): Anchor's init over the battle PDA.
          ops.push('create');
          const a = getCreateBattleInstructionDataDecoder().decode(data);
          if (!config) code = NOT_INITIALIZED;
          else if (!signed(1) || accounts[1]!.key !== config.keeper) code = FLASHPOINT_BATTLE_ERROR__NOT_KEEPER;
          else if (accounts[2]?.key !== this.address) code = NOT_INITIALIZED;
          else if (battleExists) code = ALREADY_IN_USE;
          else {
            Object.assign(b, {
              battleId: a.battleId, matchId: Uint8Array.from(a.matchId), rulesHash: Uint8Array.from(a.rulesHash), entryAmount: a.entryAmount,
              minPlayers: a.minPlayers, joinDeadline: a.joinDeadline, windowSecs: a.windowSecs, deltaSecs: a.deltaSecs, state: BATTLE_STATE.joining,
            });
            battleExists = true;
          }
        } else if (same(d, INIT_CONFIG_DISCRIMINATOR)) {
          // (config, payer, upgrade authority, program data, mint, treasury, system): Anchor's init
          // over an existing account fails in the System program with AccountAlreadyInUse (0).
          ops.push('init');
          const a = getInitConfigInstructionDataDecoder().decode(data);
          const treasury = tokens.get(accounts[5]?.key ?? '');
          if (config) code = ALREADY_IN_USE;
          else if (!signed(1) || !signed(2) || accounts[2]!.key !== this.upgradeAuthority) code = FLASHPOINT_BATTLE_ERROR__WRONG_UPGRADE_AUTHORITY;
          else if (!treasury || (treasury.mint ?? this.battle.mint) !== accounts[4]!.key) code = FLASHPOINT_BATTLE_ERROR__INVALID_MINT;
          else config = { admin: a.admin, keeper: a.keeper, treasury: accounts[5]!.key, mint: accounts[4]!.key, bump: this.configBump };
        } else if (same(d, SET_CONFIG_DISCRIMINATOR)) {
          // (config, admin, new admin, treasury)
          ops.push('setcfg');
          const a = getSetConfigInstructionDataDecoder().decode(data);
          const treasury = tokens.get(accounts[3]?.key ?? '');
          if (!config) code = NOT_INITIALIZED;
          else if (!signed(1) || accounts[1]!.key !== config.admin) code = FLASHPOINT_BATTLE_ERROR__NOT_ADMIN;
          else if (!signed(2) || accounts[2]!.key !== a.admin) code = FLASHPOINT_BATTLE_ERROR__NEW_ADMIN_SIGNATURE_REQUIRED;
          else if (!treasury || (treasury.mint ?? this.battle.mint) !== config.mint) code = FLASHPOINT_BATTLE_ERROR__INVALID_MINT;
          else config = { ...config, admin: a.admin, keeper: a.keeper, treasury: accounts[3]!.key };
        } else if (same(d, CANCEL_DISCRIMINATOR)) {
          // (config, signer, battle): logic.rs cancel.
          ops.push('cancel');
          if (!config) code = NOT_INITIALIZED;
          else if (accounts[2]?.key !== this.address || !battleExists) code = NOT_INITIALIZED;
          else if (!signed(1)) code = FLASHPOINT_BATTLE_ERROR__NOT_KEEPER;
          else code = cancel(b, accounts[1]!.key === config.keeper, getCancelInstructionDataDecoder().decode(data).reason, now);
        } else {
          // (config, admin, battle, vault, mint, treasury, token program): logic.rs take_fee, then the transfer.
          ops.push('withdraw');
          const vault = tokens.get(accounts[3]?.key ?? ''), treasury = tokens.get(accounts[5]?.key ?? '');
          if (!config) code = NOT_INITIALIZED;
          else if (!signed(1) || accounts[1]!.key !== config.admin) code = FLASHPOINT_BATTLE_ERROR__NOT_ADMIN;
          else if (accounts[2]?.key !== this.address || !battleExists) code = NOT_INITIALIZED;
          else if (accounts[3]!.key !== b.vault || !vault) code = FLASHPOINT_BATTLE_ERROR__INVALID_VAULT;
          else if (accounts[5]!.key !== config.treasury || !treasury) code = FLASHPOINT_BATTLE_ERROR__INVALID_TREASURY;
          else if (b.state !== BATTLE_STATE.final) code = FLASHPOINT_BATTLE_ERROR__NOT_FINAL;
          else if (b.feeWithdrawn !== 0) code = FLASHPOINT_BATTLE_ERROR__FEE_ALREADY_WITHDRAWN;
          else if (treasury.state !== undefined && treasury.state !== AccountState.Initialized) code = ACCOUNT_FROZEN;
          else {
            const amount = b.feeTotal + b.dust;
            if (vault.amount < amount) code = INSUFFICIENT_FUNDS;
            else { b.feeWithdrawn = 1; vault.amount -= amount; treasury.amount += amount; }
          }
        }
        if (code !== null) return fail(code);
        continue;
      }
      if (!battleExists) return fail(NOT_INITIALIZED);
      const op = firstOp([{ program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data }]);
      const keeperCall = KEEPER_CALLS.includes(op) || same(d, HALFTIME_DISCRIMINATOR) || same(d, END_MATCH_DISCRIMINATOR);
      // The program's account checks the runner depends on: its battle, and the Config keeper signing.
      const battleAt = keeperCall ? 2 : 0;
      if (accounts[battleAt]?.key !== this.address) return fail(FLASHPOINT_BATTLE_ERROR__NOT_KEEPER);
      if (keeperCall && this.keeper !== null && (accounts[1]?.key !== this.keeper || !accounts[1].signer)) return fail(FLASHPOINT_BATTLE_ERROR__NOT_KEEPER);
      let code: number | null;
      if (same(d, START_BATTLE_DISCRIMINATOR)) { ops.push('start'); code = start(b, now); }
      else if (same(d, OPEN_ROUND_DISCRIMINATOR)) { ops.push('open'); code = open(b, getOpenRoundInstructionDataDecoder().decode(data), now); }
      else if (same(d, CLOSE_WINDOW_DISCRIMINATOR)) { ops.push('close'); code = close(b, getCloseWindowInstructionDataDecoder().decode(data).round, now); }
      else if (same(d, RESOLVE_ROUND_DISCRIMINATOR)) { ops.push('resolve'); code = resolve(b, getResolveRoundInstructionDataDecoder().decode(data), now); }
      else if (same(d, HALFTIME_DISCRIMINATOR)) { ops.push('halftime'); code = halftime(b); }
      else if (same(d, END_MATCH_DISCRIMINATOR)) { ops.push('end'); code = end(b, now); }
      else if (same(d, FINALIZE_DISCRIMINATOR)) { ops.push('finalize'); code = b.state === BATTLE_STATE.ended ? (b.state = BATTLE_STATE.final, null) : FLASHPOINT_BATTLE_ERROR__NOT_ENDED; }
      else {
        // A player call: (battle, entry, player, player token, ...); the player signs, the entry is
        // its PDA and the token account its own.
        const keys = this.players.get(accounts[2]?.key ?? '');
        if (!keys || !accounts[2]!.signer || accounts[1]?.key !== keys.entry) return fail(NOT_INITIALIZED);
        const p: PlayerCall = { b, entry: entries.get(keys.entry) ?? null, token: tokens.get(accounts[3]?.key ?? '') ?? null, now };
        if (p.token && p.token.owner !== accounts[2]!.key) return fail(FLASHPOINT_BATTLE_ERROR__NOT_OWN_WALLET);
        if (same(d, JOIN_DISCRIMINATOR)) { ops.push('join'); code = join(p, getJoinInstructionDataDecoder().decode(data).tickets, entries, keys, accounts[2]!.key, this.address); }
        else if (same(d, ADD_TICKETS_DISCRIMINATOR)) { ops.push('topup'); code = addTickets(p, getAddTicketsInstructionDataDecoder().decode(data).tickets); }
        else if (same(d, SUBMIT_PICK_DISCRIMINATOR)) { ops.push('pick'); const a = getSubmitPickInstructionDataDecoder().decode(data); code = submitPick(p, a.round, a.outcome); }
        else if (same(d, CLAIM_PRIZE_DISCRIMINATOR)) { ops.push('claim'); code = payout(p, 'claim'); }
        else if (same(d, REFUND_DISCRIMINATOR)) { ops.push('refund'); code = payout(p, 'refund'); }
        else throw new Error('model: unexpected instruction');
      }
      if (code !== null) return fail(code);
    }
    if (commit) { this.battle = b; this.entries = entries; this.tokens = tokens; this.config = config; this.battleExists = battleExists; this.applied.push(...ops); }
    return null;
  }

  accountBytes(): Uint8Array {
    return new Uint8Array(getBattleEncoder().encode(this.battle));
  }

  /** The port the runner drives. */
  port(): BattleChainPort {
    const self = this;
    const genesis = MODEL_GENESIS;
    const status = (sig: string): { slot: bigint; err: unknown } | null => {
      const l = self.landed.get(sig);
      return l ? { slot: l.slot, err: l.err } : null;
    };
    return {
      operations: Object.freeze({
        async getGenesisHash() {
          if (self.rpcDown.genesis > 0) { self.rpcDown.genesis -= 1; throw new RpcFailure('model: rpc down'); }
          return self.genesisOverride ?? genesis;
        },
        async sendTransaction(wire: Uint8Array) {
          const tx = getTransactionDecoder().decode(wire);
          const m = getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
          if (m.version !== 'legacy') throw new Error('model: Battle packets are legacy messages');
          const sig = getBase58Decoder().decode(tx.signatures[m.staticAccounts[0]!]!);
          const wireBase64 = encodeBase64(wire);
          self.lastSent = firstOp(m.instructions.map(i => ({ program: m.staticAccounts[i.programAddressIndex], data: Uint8Array.from(i.data ?? []) })));
          const lvbh = self.lvbhByBlockhash.get(m.lifetimeToken) ?? -1n;
          if (self.dropNext > 0 && !self.dropped.has(sig)) { self.dropNext -= 1; self.dropped.add(sig); }
          if (self.dropOp !== null && self.dropOp === self.lastSent) { self.dropOp = null; self.dropped.add(sig); }
          let landAt = self.slot + 1n;
          if (self.delayOp !== null && self.delayOp.op === self.lastSent) { landAt = self.slot + self.delayOp.slots; self.delayOp = null; }
          if (!self.dropped.has(sig)) self.pending.push({ wireBase64, signature: sig, sendSlot: self.slot, lvbh, op: self.lastSent, landAt });
          else self.droppedWire.set(sig, wireBase64);
          self.sends.push({ signature: sig, op: self.lastSent, finalizedHeight: heightAt(self.finalizedSlot) });
          self.afterSend?.();
          if (self.loseResponseNext > 0) { self.loseResponseNext -= 1; throw new Error('model: lost response'); }
          return sig;
        },
        async getSignatureStatus(sig: string): Promise<JournalStatus | null> {
          if (self.forgetStatus) return null;
          if (self.fakeFinalized && self.droppedWire.has(sig)) return { commitment: 'finalized', slot: String(self.finalizedSlot), error: null };
          const l = self.landed.get(sig);
          if (!l) return null;
          const commitment = l.slot <= self.finalizedSlot ? 'finalized' : 'confirmed';
          return { commitment, slot: String(l.slot), error: l.err === null ? null : JSON.stringify(l.err) };
        },
        async getTransaction(sig: string) {
          if (self.forgetStatus) return null;
          const fake = self.fakeFinalized ? self.droppedWire.get(sig) : undefined;
          const l = fake !== undefined ? { slot: self.finalizedSlot, err: null, wireBase64: fake } : self.landed.get(sig);
          if (!l || l.slot > self.finalizedSlot || l.err !== null) return null;
          const tx = getTransactionDecoder().decode(decodeBase64(l.wireBase64));
          const keys = getCompiledTransactionMessageDecoder().decode(tx.messageBytes).staticAccounts;
          return {
            slot: l.slot, blockTime: null, transaction: [l.wireBase64, 'base64'], version: 'legacy',
            meta: { err: null, fee: 5000n, preBalances: keys.map(() => 0n), postBalances: keys.map(() => 0n), logMessages: [], rewards: [], innerInstructions: [] },
          };
        },
      }),
      genesisHash: async () => genesis,
      async finalizedHead() {
        const node = self.slot - BigInt(self.lag.head) - self.finalizedLag;
        const fs = node > 0n ? node : 0n;
        return { slot: fs, blockHeight: heightAt(fs) };
      },
      async readWithClock(addresses: readonly string[], minContextSlot: bigint) {
        self.readFloors.push(minContextSlot);
        if (minContextSlot > self.slot) throw new RpcFailure('model: minimum context slot not reached');
        if (self.snapshots.length === 0) self.snapshot();
        const extra = self.readLags.length ? self.readLags[self.readCount++ % self.readLags.length]! : 0;
        const lag = BigInt(Math.max(self.lag.read, extra));
        if (self.strictMin && self.slot - lag < minContextSlot) throw new RpcFailure('model: node behind minContextSlot');
        const at = self.slot - lag > minContextSlot ? self.slot - lag : minContextSlot;
        const view = at === self.slot ? self.accountsNow() : self.accountsAt(at);
        const hidden = self.hideBattle > 0;
        if (hidden) self.hideBattle -= 1;
        const accounts = addresses.map(a => {
          const row = view.get(a);
          return row && !(hidden && a === self.address) ? { address: a as Address, owner: row.owner, data: row.data, executable: row.executable === true } : null;
        });
        return { slot: at, accounts, unixTimestamp: self.startUnix + (at * BigInt(SLOT_MS)) / 1000n };
      },
      async latestBlockhash(minContextSlot: bigint) {
        if (self.rpcDown.blockhash > 0) { self.rpcDown.blockhash -= 1; throw new RpcFailure('model: rpc down'); }
        if (minContextSlot > self.slot) throw new RpcFailure('model: minimum context slot not reached');
        const lagged = self.slot - BigInt(self.lag.blockhash);
        if (self.strictMin && lagged < minContextSlot) throw new RpcFailure('model: node behind minContextSlot');
        const node = lagged > minContextSlot ? lagged : minContextSlot;
        const bytes = new Uint8Array(32);
        new DataView(bytes.buffer).setBigUint64(0, node + 1n, true);
        const blockhash = getBase58Decoder().decode(bytes);
        const lvbh = heightAt(node) + BLOCKHASH_BLOCKS;
        self.lvbhByBlockhash.set(blockhash, lvbh);
        self.issuedAt.set(blockhash, node);
        return { blockhash, lastValidBlockHeight: lvbh, contextSlot: node };
      },
      async simulate(wireBase64: string, minContextSlot: bigint) {
        if (self.rpcDown.simulate > 0) { self.rpcDown.simulate -= 1; throw new RpcFailure('model: rpc down'); }
        if (minContextSlot > self.slot) throw new RpcFailure('model: minimum context slot not reached');
        const lagged = self.slot - BigInt(self.lag.simulate);
        if (self.strictMin && lagged < minContextSlot) throw new RpcFailure('model: node behind minContextSlot');
        const node = lagged > minContextSlot ? lagged : minContextSlot;
        if (self.simFail && self.simFail.times > 0) { self.simFail.times -= 1; return { err: self.simFail.error }; }
        const tx = getTransactionDecoder().decode(decodeBase64(wireBase64));
        const m = getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
        const issued = self.issuedAt.get(m.lifetimeToken);
        if (issued === undefined || issued > node) return { err: 'BlockhashNotFound' };
        if (self.noFunds) return { err: 'InsufficientFundsForFee' };
        return { err: self.execute(decodeBase64(wireBase64), false) };
      },
      async signatureStatus(sig: string) {
        if (self.rpcDown.status > 0) { self.rpcDown.status -= 1; throw new RpcFailure('model: rpc down'); }
        if (self.statusBehind > 0) { self.statusBehind -= 1; return { seen: null, contextSlot: self.finalizedSlot > 10n ? self.finalizedSlot - 10n : 0n }; }
        if (self.forkProcessed > 0 && self.dropped.has(sig)) { self.forkProcessed -= 1; return { seen: { slot: self.slot, err: null, commitment: 'processed' as const }, contextSlot: self.slot }; }
        const seen = self.forgetStatus ? null : status(sig);
        return { seen: seen ? { ...seen, commitment: seen.slot <= self.finalizedSlot ? 'finalized' as const : 'confirmed' as const } : null, contextSlot: self.slot };
      },
    };
  }

  /** The slot a packet landed in (with or without error), or null. */
  landedSlot(signature: string): bigint | null {
    return this.landed.get(signature)?.slot ?? null;
  }

  /** The decoded Battle (for assertions). */
  view(): Battle {
    return getBattleDecoder().decode(this.accountBytes());
  }
}

function firstOp(ixs: readonly { program: string | undefined; data: Uint8Array }[]): string {
  for (const ix of ixs) {
    if (ix.program !== FLASHPOINT_BATTLE_PROGRAM_ADDRESS) continue;
    const d = ix.data.subarray(0, 8);
    if (same(d, OPEN_ROUND_DISCRIMINATOR)) return 'open';
    if (same(d, CLOSE_WINDOW_DISCRIMINATOR)) return 'close';
    if (same(d, RESOLVE_ROUND_DISCRIMINATOR)) return 'resolve';
    if (same(d, HALFTIME_DISCRIMINATOR)) return 'halftime';
    if (same(d, END_MATCH_DISCRIMINATOR)) return 'end';
    if (same(d, START_BATTLE_DISCRIMINATOR)) return 'start';
    if (same(d, FINALIZE_DISCRIMINATOR)) return 'finalize';
    if (same(d, JOIN_DISCRIMINATOR)) return 'join';
    if (same(d, ADD_TICKETS_DISCRIMINATOR)) return 'topup';
    if (same(d, SUBMIT_PICK_DISCRIMINATOR)) return 'pick';
    if (same(d, CLAIM_PRIZE_DISCRIMINATOR)) return 'claim';
    if (same(d, REFUND_DISCRIMINATOR)) return 'refund';
    if (same(d, INIT_CONFIG_DISCRIMINATOR)) return 'init';
    if (same(d, CREATE_BATTLE_DISCRIMINATOR)) return 'create';
    if (same(d, SET_CONFIG_DISCRIMINATOR)) return 'setcfg';
    if (same(d, CANCEL_DISCRIMINATOR)) return 'cancel';
    if (same(d, WITHDRAW_FEE_DISCRIMINATOR)) return 'withdraw';
    return 'other';
  }
  return '';
}

type PlayerCall = { b: Battle; entry: Entry | null; token: Token | null; now: bigint };

/** logic.rs `buy_tickets`, then the payment from the player's token account. */
function buy(p: PlayerCall, tickets: number): number | null {
  if (p.b.state !== BATTLE_STATE.joining) return FLASHPOINT_BATTLE_ERROR__NOT_JOINING;
  if (p.now >= p.b.joinDeadline) return FLASHPOINT_BATTLE_ERROR__JOIN_CLOSED;
  if (tickets === 0) return FLASHPOINT_BATTLE_ERROR__INVALID_TICKETS;
  const price = BigInt(tickets) * p.b.entryAmount;
  if (!p.token || p.token.amount < price) return INSUFFICIENT_FUNDS;
  p.token.amount -= price;
  p.b.tickets += tickets; p.b.alive += tickets; p.b.pot += price;
  return null;
}

function join(p: PlayerCall, tickets: number, entries: Map<string, Entry>, keys: PlayerKeys, player: string, battle: string): number | null {
  if (p.entry) return ALREADY_IN_USE;
  const code = buy(p, tickets);
  if (code !== null) return code;
  p.b.players += 1; p.b.aliveWallets += 1;
  entries.set(keys.entry, {
    discriminator: new Uint8Array(8), battle: address(battle), player: address(player), lives: 1, cursor: 0, claimed: false, refunded: false,
    bump: 255, picks: new Uint8Array(24), tickets,
  } as Entry);
  return null;
}

function addTickets(p: PlayerCall, tickets: number): number | null {
  if (!p.entry) return NOT_INITIALIZED;
  const code = buy(p, tickets);
  if (code !== null) return code;
  p.entry.tickets += tickets;
  return null;
}

function submitPick(p: PlayerCall, k: number, outcome: number): number | null {
  if (!p.entry) return NOT_INITIALIZED;
  if (p.b.state !== BATTLE_STATE.live) return FLASHPOINT_BATTLE_ERROR__NOT_LIVE;
  const r = p.b.rounds[k];
  if (k >= p.b.roundsLen || !r || r.status !== ROUND_STATUS.open) return FLASHPOINT_BATTLE_ERROR__ROUND_NOT_OPEN;
  if (p.now >= r.windowEnd) return FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED;
  if (outcome === 0 || outcome > r.outcomes) return FLASHPOINT_BATTLE_ERROR__INVALID_OUTCOME;
  if (p.entry.lives === 0) return FLASHPOINT_BATTLE_ERROR__PLAYER_OUT;
  if (p.entry.picks[k] !== 0) return FLASHPOINT_BATTLE_ERROR__ALREADY_PICKED;
  const picks = Uint8Array.from(p.entry.picks); picks[k] = outcome; p.entry.picks = picks;
  return null;
}

/** claim_prize (final, alive, once: prize per ticket) or refund (cancelled, once: the entries). */
function payout(p: PlayerCall, kind: 'claim' | 'refund'): number | null {
  if (!p.entry) return NOT_INITIALIZED;
  if (!p.token) return NOT_INITIALIZED;
  if (kind === 'claim') {
    if (p.b.state !== BATTLE_STATE.final) return FLASHPOINT_BATTLE_ERROR__NOT_FINAL;
    if (p.entry.lives === 0) return FLASHPOINT_BATTLE_ERROR__PLAYER_OUT;
    if (p.entry.claimed) return FLASHPOINT_BATTLE_ERROR__ALREADY_CLAIMED;
    p.entry.claimed = true; p.b.claimed += p.entry.tickets;
    p.token.amount += p.b.prize * BigInt(p.entry.tickets);
  } else {
    if (p.b.state !== BATTLE_STATE.cancelled) return FLASHPOINT_BATTLE_ERROR__NOT_CANCELLED;
    if (p.entry.refunded) return FLASHPOINT_BATTLE_ERROR__ALREADY_REFUNDED;
    p.entry.refunded = true; p.b.refunded += p.entry.tickets;
    p.token.amount += p.b.entryAmount * BigInt(p.entry.tickets);
  }
  return null;
}

/** logic.rs `cancel`: the keeper with a match reason, anyone once timed out; the fee goes back to the pot. */
function cancel(b: Battle, byKeeper: boolean, reason: number, now: bigint): number | null {
  let timedOut: boolean;
  if (b.state === BATTLE_STATE.joining) timedOut = now >= b.joinDeadline + BigInt(START_TIMEOUT_SECS);
  else if (b.state === BATTLE_STATE.live) timedOut = now >= b.startedAt + BigInt(MATCH_TIMEOUT_SECS);
  else return FLASHPOINT_BATTLE_ERROR__CANNOT_CANCEL;
  let r: number;
  if (byKeeper) {
    if (reason !== 1 && reason !== 2) return FLASHPOINT_BATTLE_ERROR__INVALID_CANCEL_REASON;
    r = reason;
  } else if (timedOut) r = 4;
  else return FLASHPOINT_BATTLE_ERROR__CANNOT_CANCEL;
  b.pot += b.feeTotal; b.feeTotal = 0n; b.state = BATTLE_STATE.cancelled; b.cancelReason = r;
  return null;
}

function start(b: Battle, now: bigint): number | null {
  if (b.state !== BATTLE_STATE.joining) return FLASHPOINT_BATTLE_ERROR__NOT_JOINING;
  if (now < b.joinDeadline) return FLASHPOINT_BATTLE_ERROR__JOIN_STILL_OPEN;
  if (b.players < b.minPlayers) { b.state = BATTLE_STATE.cancelled; b.cancelReason = TOO_FEW_PLAYERS; return null; }
  b.state = BATTLE_STATE.live; b.phase = 1; b.startedAt = now;
  return null;
}

function open(b: Battle, a: { kind: number; team: number; outcomes: number; crossesHalf: boolean; causeSeq: number }, now: bigint): number | null {
  if (b.state !== BATTLE_STATE.live) return FLASHPOINT_BATTLE_ERROR__NOT_LIVE;
  if (a.outcomes < 2 || a.outcomes > 3) return FLASHPOINT_BATTLE_ERROR__INVALID_OUTCOMES;
  const k = b.roundsLen;
  if (k >= 24) return FLASHPOINT_BATTLE_ERROR__TOO_MANY_ROUNDS;
  const slot = Array.from(b.slots).indexOf(FREE_SLOT);
  if (slot < 0 || slot >= MAX_OPEN) return FLASHPOINT_BATTLE_ERROR__TOO_MANY_OPEN_ROUNDS;
  b.rounds[k] = {
    ...b.rounds[k]!, openTs: now, windowEnd: now + b.windowSecs, eventTs: 0n, status: ROUND_STATUS.open,
    kind: a.kind, team: a.team, outcomes: a.outcomes, crossesHalf: a.crossesHalf ? 1 : 0, causeSeq: a.causeSeq, openHalf: b.phase, slot,
  };
  const slots = Uint8Array.from(b.slots); slots[slot] = k; b.slots = slots;
  b.roundsLen = k + 1; b.openCount += 1;
  return null;
}

function close(b: Battle, k: number, now: bigint): number | null {
  if (b.state !== BATTLE_STATE.live) return FLASHPOINT_BATTLE_ERROR__NOT_LIVE;
  const r = b.rounds[k];
  if (k >= b.roundsLen || !r || r.status !== ROUND_STATUS.open) return FLASHPOINT_BATTLE_ERROR__ROUND_NOT_OPEN;
  if (now >= r.windowEnd) return FLASHPOINT_BATTLE_ERROR__WINDOW_CLOSED;
  r.windowEnd = now;
  return null;
}

function resolve(b: Battle, a: { round: number; winner: number; eventTs: bigint; answerHalf: number }, now: bigint): number | null {
  if (b.state !== BATTLE_STATE.live) return FLASHPOINT_BATTLE_ERROR__NOT_LIVE;
  if (a.answerHalf !== b.phase) return FLASHPOINT_BATTLE_ERROR__WRONG_HALF;
  if (a.eventTs > now) return FLASHPOINT_BATTLE_ERROR__EVENT_TIME_OUT_OF_ORDER;
  const r = b.rounds[a.round];
  if (a.round >= b.roundsLen || !r || r.status !== ROUND_STATUS.open) return FLASHPOINT_BATTLE_ERROR__ROUND_NOT_OPEN;
  if (!(a.eventTs > b.lastEventTs || (a.eventTs === b.lastEventTs && a.round + 1 > b.lastRoundPlusOne))) return FLASHPOINT_BATTLE_ERROR__EVENT_TIME_OUT_OF_ORDER;
  if (now < r.windowEnd) return FLASHPOINT_BATTLE_ERROR__WINDOW_OPEN;
  if (a.winner > r.outcomes) return FLASHPOINT_BATTLE_ERROR__INVALID_OUTCOME;
  const isVoid = a.winner === 0 || a.eventTs < r.openTs + b.windowSecs + b.deltaSecs;
  r.status = ROUND_STATUS.applied; r.eventTs = a.eventTs; r.reason = isVoid ? ROUND_REASON.void : ROUND_REASON.nobodyPicked;
  r.winner = isVoid ? 0 : a.winner; r.answerHalf = a.answerHalf;
  const slots = Uint8Array.from(b.slots); slots[r.slot] = FREE_SLOT; b.slots = slots;
  b.openCount -= 1; b.lastEventTs = a.eventTs; b.lastRoundPlusOne = a.round + 1;
  return null;
}

function halftime(b: Battle): number | null {
  if (b.state !== BATTLE_STATE.live) return FLASHPOINT_BATTLE_ERROR__NOT_LIVE;
  if (b.phase !== 1) return FLASHPOINT_BATTLE_ERROR__WRONG_HALF;
  for (const k of Array.from(b.slots)) if (k !== FREE_SLOT && b.rounds[k]!.crossesHalf === 0) return FLASHPOINT_BATTLE_ERROR__FIRST_HALF_ROUND_OPEN;
  b.phase = 2;
  return null;
}

function end(b: Battle, now: bigint): number | null {
  if (b.state !== BATTLE_STATE.live) return FLASHPOINT_BATTLE_ERROR__NOT_LIVE;
  if (b.phase !== 2) return FLASHPOINT_BATTLE_ERROR__WRONG_HALF;
  if (b.openCount !== 0) return FLASHPOINT_BATTLE_ERROR__ROUNDS_STILL_OPEN;
  b.state = BATTLE_STATE.ended; b.endedAt = now;
  return null;
}
