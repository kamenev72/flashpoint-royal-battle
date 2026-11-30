/** The CLI's commands as typed rules (FP-065 step 4c): each command's role, state subject and key
 * files, the offline identity checks of its signers, its admission input, the specs of the
 * single-shot commands, the dispatch, and the exit code of every outcome word. `tools/battle/
 * battle.mjs` only reads files, binds the ports and prints.
 *
 * Outcome words and exit codes (0: the command's goal holds on chain):
 * - check: `ok` 0;
 * - create: `created` (this run's create, or one first seen landing) 0, `exists` 0;
 * - run: `done` 0 with births parity and no unexplained round, `cancelled` 0 (any cancel reason;
 *   `cancel_reason` says which), else 1;
 * - join: `joined` 0; top-up, pick, claim, refund: `confirmed` 0; all five: `already` 0;
 * - init-config: `initialized` 0, `already` 0; set-config: `set` 0, `already` 0;
 *   cancel: `cancelled` 0, `already` 0; withdraw-fee: `withdrawn` 0, `already` 0;
 * - every command: `refused` 1, `stopped` 1 (a signal or the wall bound; every command but `run`
 *   reports `in_flight`, whether an attempt can still land: rerun it then; also when it stopped
 *   before its state opened, read from the state file, false when there is none; a stopped `run`,
 *   or one whose state file it cannot read, says none and is always rerun); an early refusal
 *   (before any RPC call, one stderr line) 1. */
import { address, type Address } from '@solana/kit';
import { findAssociatedTokenPda, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { owned, tokenAccount, type WireAccount } from '../../../accounts.js';
import type { JournalRecord } from '../../../journal.js';
import { hashBytes } from '../../../transaction.js';
import { prepareInitConfig, prepareSetConfig, prepareWithdrawFee } from '../admin.js';
import type { AdmittedBattleChain } from '../admission.js';
import { BATTLE_STATE, MATCH_TIMEOUT_SECS, START_TIMEOUT_SECS } from '../driver.js';
import { getBattleDecoder, getConfigDecoder, type Battle } from '../generated/accounts/index.js';
import {
  FLASHPOINT_BATTLE_ERROR__CANNOT_CANCEL, FLASHPOINT_BATTLE_ERROR__FEE_ALREADY_WITHDRAWN, FLASHPOINT_BATTLE_ERROR__NOT_ADMIN,
} from '../generated/errors/index.js';
import { findConfigPda, findVaultPda } from '../generated/pdas/index.js';
import { FLASHPOINT_BATTLE_PROGRAM_ADDRESS } from '../generated/programs/index.js';
import { findBattlePda, prepareCancel, prepareCreateBattle, type CreateBattleParams } from '../keeper.js';
import type { BattleDeployment, ProgramExpectation } from '../program.js';
import type { CliArgs, Command } from './args.js';
import { attemptArgs, sameCreateArgs } from './attempt.js';
import type { BattleChainPort, ChainRead } from './chain.js';
import type { CommandAdmissionInput } from './admit.js';
import { keeperRunSucceeded, runKeeper } from './keeper.js';
import type { BattleMatch } from './match.js';
import { runPlayer, type PlayerCommand } from './player.js';
import { RunnerRefusal } from './refusal.js';
import { runSingle, type SingleSpec } from './single.js';
import { landedOk, opKey, RunnerState, type StateBinding, type StateRole } from './state.js';
import type { BattleWallet } from './wallet.js';

const SYSTEM_PROGRAM = '11111111111111111111111111111111';
/** System `AccountAlreadyInUse` inside Anchor's `init`: the Config was created meanwhile. */
const CONFIG_IN_USE = 0;

/** The closed set of details an early `keypair` refusal prints (`battle refused: keypair: <detail>`):
 * the key file unreadable or not plain (`key file`) or not a 64-byte JSON array (`key shape`), a
 * public half not the private key's (`pair`, `length`), the same key twice (`duplicate`), or a flag
 * that does not match a key; `key` stands for anything else. */
export const KEYPAIR_DETAILS: readonly string[] = Object.freeze([
  'key file', 'key shape', 'length', 'pair', 'duplicate', 'admin', 'upgrade authority', 'upgrade authority key', 'new admin key', 'co-signer',
  'keeper is the upgrade authority', 'key',
]);
/** The early `error` refusal's one detail: the runtime has no `JSON.rawJSON`, which the lossless
 * transport needs (`battle refused: error: lossless JSON`). */
export const ERROR_DETAILS: readonly string[] = Object.freeze(['lossless JSON']);
export function losslessJsonAvailable(): boolean {
  return typeof (JSON as unknown as { rawJSON?: unknown }).rawJSON === 'function';
}

/** The words that exit 0, per command (`run` follows `keeperRunSucceeded`). */
export const SUCCESS_WORDS: Readonly<Record<Exclude<Command, 'run'>, readonly string[]>> = Object.freeze({
  check: ['ok'], create: ['created', 'exists'],
  join: ['joined', 'confirmed', 'already'], 'top-up': ['joined', 'confirmed', 'already'], pick: ['joined', 'confirmed', 'already'],
  claim: ['joined', 'confirmed', 'already'], refund: ['joined', 'confirmed', 'already'],
  'init-config': ['initialized', 'already'], 'set-config': ['set', 'already'], cancel: ['cancelled', 'already'], 'withdraw-fee': ['withdrawn', 'already'],
});

export function exitCode(command: Command, report: Readonly<{ outcome: string; parity?: unknown }>): 0 | 1 {
  if (command === 'run') return keeperRunSucceeded(report as Parameters<typeof keeperRunSucceeded>[0]) ? 0 : 1;
  return SUCCESS_WORDS[command].includes(report.outcome) ? 0 : 1;
}

/** The state role of a chain command. */
export function commandRole(command: Exclude<Command, 'check'>): StateRole {
  switch (command) {
    case 'create': case 'run': return 'keeper';
    case 'cancel': return 'cancel';
    case 'withdraw-fee': return 'fee';
    case 'init-config': case 'set-config': return 'config';
    default: return 'player';
  }
}

/** The state's subject: the Config PDA for the Config commands, else the Battle PDA. */
export async function commandSubject(args: CliArgs): Promise<string> {
  if (args.command === 'init-config' || args.command === 'set-config') return (await findConfigPda())[0];
  if (args.battleId === undefined) throw new RunnerRefusal('arguments', 'battle-id');
  return (await findBattlePda(args.battleId))[0];
}

/** The subject as the JSON line names it. */
export function subjectField(command: Command, subject: string): Readonly<Record<string, string>> {
  return command === 'init-config' || command === 'set-config' ? { config: subject } : { battle: subject };
}

/** The key files the command reads, payer first, then the co-signer. */
export function keyFilePaths(args: CliArgs): readonly string[] {
  const out = [args.keypair!];
  if (args.command === 'init-config') out.push(args.upgradeAuthorityKeypair!);
  if (args.command === 'set-config' && args.newAdminKeypair !== undefined) out.push(args.newAdminKeypair);
  return Object.freeze(out);
}

/** The offline identity checks of the keys against the flags (refused before any RPC call). */
export function checkCommandKeys(args: CliArgs, wallet: Pick<BattleWallet, 'address' | 'cosigners'>): void {
  const keypair = (detail: string): never => { throw new RunnerRefusal('keypair', detail); };
  switch (args.command) {
    case 'init-config': {
      // The admin pays and becomes the Config admin (decision D2); the upgrade authority co-signs
      // and is another key (decision 2a: walletFromKeyBytes refuses a duplicate).
      if (wallet.cosigners.length !== 1) keypair('upgrade authority key');
      if (args.admin !== wallet.address) keypair('admin');
      if (args.upgradeAuthority === null || (args.upgradeAuthority !== undefined && args.upgradeAuthority !== wallet.cosigners[0])) keypair('upgrade authority');
      // Nor the keeper: the keeper's key lives where `run` runs (review 4c-2 #7).
      if (args.keeper === wallet.cosigners[0]) keypair('keeper is the upgrade authority');
      return;
    }
    case 'set-config': {
      // The admin after the call signs too: its key iff it is not the payer's.
      const other = args.newAdmin !== wallet.address;
      if (other !== (args.newAdminKeypair !== undefined) || wallet.cosigners.length !== (other ? 1 : 0)) keypair('new admin key');
      if (other && wallet.cosigners[0] !== args.newAdmin) keypair('new admin key');
      return;
    }
    case 'cancel': {
      // The keeper cancels with a match reason; anyone else only once the battle timed out.
      const keeper = wallet.address === args.keeper;
      if (keeper ? args.reason === 4 : args.reason !== 4) throw new RunnerRefusal('arguments', 'reason');
      return;
    }
    default:
      if (wallet.cosigners.length !== 0) keypair('co-signer');
  }
}

/** The program admission a command asks for: always on devnet, whenever `--upgrade-authority` is
 * given (`none` included: it is a pin, not a missing flag), and for init-config (its co-signer's
 * address when no flag pins it); null otherwise (loopback only). */
export function programExpectation(args: CliArgs, wallet: Pick<BattleWallet, 'cosigners'>): ProgramExpectation | null {
  if (args.upgradeAuthority !== undefined) return Object.freeze({ upgradeAuthority: args.upgradeAuthority });
  if (args.command === 'init-config') {
    const ua = wallet.cosigners[0];
    if (ua === undefined) throw new RunnerRefusal('keypair', 'upgrade authority key');
    return Object.freeze({ upgradeAuthority: ua });
  }
  if (args.endpoint?.kind === 'devnet') throw new RunnerRefusal('arguments', 'upgrade-authority');
  return null;
}

/** What `admitForCommand` checks for this command. */
export function admissionInput(args: CliArgs, wallet: Pick<BattleWallet, 'address' | 'cosigners'>): CommandAdmissionInput {
  if (!args.endpoint || !args.mint) throw new RunnerRefusal('arguments', 'endpoint');
  const keeper = args.command === 'create' || args.command === 'run' ? wallet.address
    : args.command === 'set-config' || args.command === 'withdraw-fee' ? null
    : args.keeper!;
  return Object.freeze({
    genesisHash: args.endpoint.genesis, mint: args.mint, keeper, program: programExpectation(args, wallet),
    ...(args.command === 'init-config' ? { init: Object.freeze({ admin: wallet.address, keeper: args.keeper! }) } : {}),
  });
}

/** The review fingerprint every packet of a state carries (byte for byte the CLI's since 3b-3). */
export function reviewFingerprintOf(binding: StateBinding): Promise<string> {
  return hashBytes(new TextEncoder().encode(JSON.stringify([`fp065-battle-${binding.role}-v1`, binding.battle, binding.journal_sha256, binding.births_sha256])));
}

/** Public facts of the admitted deployment, as the JSON line carries them (4d evidence). */
export function deploymentReport(d: BattleDeployment): Readonly<Record<string, unknown>> {
  return Object.freeze({
    program_data: d.programData, elf_sha256: d.elfSha256, elf_bytes: d.elfBytes, program_data_bytes: d.programDataBytes,
    deploy_slot: d.deploySlot.toString(), upgrade_authority: d.upgradeAuthority,
  });
}

/** set-config's op key: one more than the highest generation with a landed attempt (a landed key is
 * done for ever, so A to B to A needs three keys). */
export function setConfigKey(state: RunnerState): string {
  let g = 0;
  for (const r of state.records) {
    const m = /^setcfg-(\d+)$/.exec(opKey(r.id));
    if (m && landedOk(r)) g = Math.max(g, Number(m[1]));
  }
  return `setcfg-${g + 1}`;
}

function playerCommand(args: CliArgs): PlayerCommand {
  switch (args.command) {
    case 'join': return { op: 'join', tickets: args.tickets! };
    case 'top-up': return { op: 'top-up', to: args.to! };
    case 'pick': return { op: 'pick', round: args.round!, outcome: args.outcome! };
    case 'claim': return { op: 'claim' };
    case 'refund': return { op: 'refund' };
    default: throw new RunnerRefusal('arguments', 'command');
  }
}

/** The op key a command acts on now, for the second-signal line (`run`: none). */
export function commandKey(args: CliArgs, state: RunnerState): string | null {
  switch (args.command) {
    case 'create': return 'create';
    case 'init-config': return 'init';
    case 'set-config': return setConfigKey(state);
    case 'cancel': return 'cancel';
    case 'withdraw-fee': return 'withdraw';
    case 'join': case 'claim': case 'refund': return args.command;
    case 'top-up': return `topup-${args.to}`;
    case 'pick': return `pick-${args.round}`;
    default: return null;
  }
}
export function commandInFlight(args: CliArgs, state: RunnerState): boolean | undefined {
  const key = commandKey(args, state);
  if (key === null) return undefined;
  try { const r = state.live(key); return r !== undefined && !landedOk(r); } catch { return undefined; }
}

/** The state binding of a chain command. Admission pins the program (the Battle program id) and
 * the genesis (the endpoint's) to exactly these, so the binding is known before admission. */
export function commandBinding(args: CliArgs, subject: string, signer: string, match: Pick<BattleMatch, 'journalSha256' | 'birthsSha256'> | null): StateBinding {
  if (args.command === 'check' || !args.endpoint) throw new RunnerRefusal('arguments', 'endpoint');
  return Object.freeze({
    role: commandRole(args.command), program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: args.endpoint.genesis, battle: subject, signer,
    journal_sha256: match ? match.journalSha256 : null, births_sha256: match ? match.birthsSha256 : null,
  });
}

/** `in_flight` of a `stopped` line printed before this run opened its state (a stop during
 * admission, a second signal): from the state file's `text` as the lock found it (nobody writes it
 * before this run opens it). No state file (`null`): false, nothing was ever signed under it. A
 * state this command would refuse to open (another cluster, program or journal; a damaged file):
 * undefined, so the line has no `in_flight` and a rerun refuses with `state: <detail>`. `run`:
 * undefined, as always. */
export function inFlightAtLock(args: CliArgs, binding: StateBinding, text: string | null): boolean | undefined {
  if (args.command === 'run') return undefined;
  if (text === null) return false;
  let state: RunnerState;
  try { state = RunnerState.readOnly(text, binding); } catch { return undefined; }
  return commandInFlight(args, state);
}

// ----- the single-shot specs -----

const isSystemEmpty = (row: WireAccount | null) => row !== null && row.owner === SYSTEM_PROGRAM && row.data.length === 0 && row.executable !== true;
function battleOf(row: WireAccount | null, program: Address): { battle: Battle } | { refuse: string } | null {
  if (row === null) return null;
  if (row.owner !== program || row.executable) return { refuse: 'battle account owner' };
  try { return { battle: getBattleDecoder().decode(row.data) }; } catch { return { refuse: 'battle bytes' }; }
}
const ok = (f: () => unknown) => { try { f(); return true; } catch { return false; } };
const sameBytes = (a: ArrayLike<number>, b: ArrayLike<number>) => a.length === b.length && Array.from(a).every((x, i) => x === b[i]);

export type CreateSpecInput = Readonly<{ battle: string; params: CreateBattleParams; match: BattleMatch; admitted: AdmittedBattleChain }>;
/** create: the battle this command would make, or a refusal for another one at the id. */
export function createSpec(i: CreateSpecInput): SingleSpec {
  const program = i.admitted.programAddress, p = i.params;
  return Object.freeze({
    command: 'create', role: 'keeper', subject: i.battle,
    journal: { journal_sha256: i.match.journalSha256, births_sha256: i.match.birthsSha256 },
    key: () => 'create', owns: (k: string) => k === 'create', addresses: [i.battle],
    decide: (read: ChainRead) => {
      // A System-owned empty account at the PDA (lamports sent to it) is no battle: the program's
      // init still creates it. Any other owner is refused before its bytes are read.
      const row = read.accounts[0] ?? null;
      const got = isSystemEmpty(row) ? null : battleOf(row, program);
      if (got === null) return { build: ctx => prepareCreateBattle(ctx, p) };
      if ('refuse' in got) return got;
      const b = got.battle;
      const same = sameBytes(b.matchId, p.matchId) && sameBytes(b.rulesHash, p.rulesHash)
        && b.entryAmount === p.entryAmount && b.minPlayers === p.minPlayers && b.joinDeadline === p.joinDeadline
        && b.windowSecs === p.windowSecs && b.deltaSecs === p.deltaSecs;
      return same ? { done: true } : { refuse: 'another battle at this id' };
    },
    sameArgs: (r: JournalRecord) => sameCreateArgs(r, program, p),
    otherInFlight: 'another create in flight with other parameters', reversible: false,
    benign: [], words: { ours: 'created', already: 'exists' },
    fields: { battle: i.battle, battle_id: p.battleId },
  });
}

export type InitConfigSpecInput = Readonly<{ admitted: AdmittedBattleChain; deployment: BattleDeployment; upgradeAuthority: string }>;
/** init-config: done once Config holds exactly the admitted values (admin = the payer, keeper,
 * treasury = the admin's ATA, mint) and its canonical bump; another Config is refused. */
export async function initConfigSpec(i: InitConfigSpecInput): Promise<SingleSpec> {
  const c = i.admitted, program = c.programAddress;
  const [config, bump] = await findConfigPda({ programAddress: program });
  if (config !== c.configAddress) throw new RunnerRefusal('admission', 'config address');
  return Object.freeze({
    command: 'init-config', role: 'config', subject: config, journal: null,
    key: () => 'init', owns: (k: string) => k === 'init', addresses: [config, c.treasury],
    decide: (read: ChainRead) => {
      const [cfgRow, treasuryRow] = read.accounts;
      const row = cfgRow ?? null;
      if (row !== null && !isSystemEmpty(row)) {
        if (!ok(() => owned(row, config, program))) return { refuse: 'config owner' };
        let v;
        try { v = getConfigDecoder().decode(row.data); } catch { return { refuse: 'another config' }; }
        const same = v.admin === c.admin && v.keeper === c.keeper && v.treasury === c.treasury && v.mint === c.mintAddress && v.bump === bump;
        return same ? { done: true } : { refuse: 'another config' };
      }
      if (!treasuryRow || !ok(() => tokenAccount(treasuryRow, c.treasury, c.mintAddress, c.admin))) return { refuse: 'treasury' };
      return { build: ctx => prepareInitConfig(ctx, { upgradeAuthority: i.upgradeAuthority, programData: i.deployment.programData }) };
    },
    sameArgs: (r: JournalRecord) => {
      const a = attemptArgs(r, program);
      return a?.op === 'init-config' && a.admin === c.admin && a.keeper === c.keeper && a.mint === c.mintAddress && a.treasury === c.treasury;
    },
    otherInFlight: 'another init-config in flight with other arguments', reversible: false,
    benign: [CONFIG_IN_USE], words: { ours: 'initialized', already: 'already' },
    fields: { config, admin: c.admin, keeper: c.keeper, treasury: c.treasury, mint: c.mintAddress },
  });
}

export type SetConfigSpecInput = Readonly<{
  admitted: AdmittedBattleChain; payer: string; target: Readonly<{ admin: string; keeper: string }>; deployment: BattleDeployment | null;
}>;
/** set-config: hand admin, keeper and treasury (the new admin's ATA) over. Config is decoded from
 * every read: "done" before the admin check (a rerun after the hand-over says `already`), and the
 * admin compared with the one the chain shows now, not the one seen at admission. */
export async function setConfigSpec(i: SetConfigSpecInput): Promise<SingleSpec> {
  const c = i.admitted, program = c.programAddress, payer = address(i.payer);
  const admin = address(i.target.admin), keeper = address(i.target.keeper);
  const [treasury] = await findAssociatedTokenPda({ owner: admin, mint: c.mintAddress, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  const target = Object.freeze({ admin, keeper, treasury });
  return Object.freeze({
    command: 'set-config', role: 'config', subject: c.configAddress, journal: null,
    key: setConfigKey, owns: (k: string) => /^setcfg-\d+$/.test(k), addresses: [c.configAddress, treasury],
    decide: (read: ChainRead) => {
      const [cfgRow, treasuryRow] = read.accounts;
      if (!cfgRow || !ok(() => owned(cfgRow, c.configAddress, program))) return { refuse: 'config account' };
      let v;
      try { v = getConfigDecoder().decode(cfgRow.data); } catch { return { refuse: 'config account' }; }
      if (v.admin === target.admin && v.keeper === target.keeper && v.treasury === target.treasury) return { done: true };
      if (v.admin !== payer) return { refuse: 'not the admin' };
      if (!treasuryRow || !ok(() => tokenAccount(treasuryRow, treasury, c.mintAddress, admin))) return { refuse: 'treasury' };
      // Decision 2a: the admin and the upgrade authority are different keys.
      if (i.deployment !== null && i.deployment.upgradeAuthority === admin) return { refuse: 'new admin is the upgrade authority' };
      if (i.deployment !== null && i.deployment.upgradeAuthority === keeper) return { refuse: 'keeper is the upgrade authority' };
      const now = { ...c, admin: v.admin, keeper: v.keeper, treasury: v.treasury };
      return { build: ctx => prepareSetConfig({ ...ctx, chain: now }, target) };
    },
    sameArgs: (r: JournalRecord) => {
      const a = attemptArgs(r, program);
      return a?.op === 'set-config' && a.admin === admin && a.keeper === keeper && a.treasury === treasury;
    },
    // set_config has no compare-and-swap: another target landing later undoes this one.
    otherInFlight: 'another set-config in flight with other arguments', reversible: true,
    // NotAdmin: a hand-over landed in a bank newer than the read (a genuine non-admin is refused above).
    benign: [FLASHPOINT_BATTLE_ERROR__NOT_ADMIN], words: { ours: 'set', already: 'already' },
    fields: { config: c.configAddress, admin, keeper, treasury },
  });
}

export type CancelSpecInput = Readonly<{ admitted: AdmittedBattleChain; battle: string; payer: string; reason: 1 | 2 | 4 }>;
/** cancel: the keeper's match reasons, or anyone's timeout once it passed; a battle past full time
 * cannot be cancelled. Config is read with the battle each time: the keeper is the one the chain
 * shows now (a rotation after admission is seen), not the one admitted. */
export function cancelSpec(i: CancelSpecInput): SingleSpec {
  const c = i.admitted, program = c.programAddress, reason = i.reason, payer = address(i.payer);
  return Object.freeze({
    command: 'cancel', role: 'cancel', subject: i.battle, journal: null,
    key: () => 'cancel', owns: (k: string) => k === 'cancel', addresses: [i.battle, c.configAddress],
    decide: (read: ChainRead) => {
      const got = battleOf(read.accounts[0] ?? null, program);
      if (got === null) return { wait: 'battle account' };
      if ('refuse' in got) return got;
      const b = got.battle;
      if (b.state === BATTLE_STATE.cancelled) return { done: true, fields: { cancel_reason: b.cancelReason } };
      if (b.state !== BATTLE_STATE.joining && b.state !== BATTLE_STATE.live) return { refuse: 'past full time' };
      const cfgRow = read.accounts[1] ?? null;
      if (!cfgRow || !ok(() => owned(cfgRow, c.configAddress, program))) return { refuse: 'config account' };
      let keeper: Address;
      try { keeper = getConfigDecoder().decode(cfgRow.data).keeper; } catch { return { refuse: 'config account' }; }
      if (reason !== 4 && keeper !== payer) return { refuse: 'not the keeper' };
      if (reason === 4) {
        if (keeper === payer) return { refuse: 'the keeper cancels with a match reason' };
        const at = b.state === BATTLE_STATE.joining ? b.joinDeadline + BigInt(START_TIMEOUT_SECS) : b.startedAt + BigInt(MATCH_TIMEOUT_SECS);
        if (read.now < at) return { refuse: `not timed out: ${at - read.now} s left` };
      }
      const now = { ...c, keeper };
      return { build: ctx => prepareCancel({ ...ctx, chain: now }, i.battle, reason) };
    },
    sameArgs: (r: JournalRecord) => { const a = attemptArgs(r, program); return a?.op === 'cancel' && a.reason === reason; },
    otherInFlight: 'another cancel in flight with another reason', reversible: false,
    // CannotCancel: cancelled (or ended) meanwhile; the re-read decides.
    benign: [FLASHPOINT_BATTLE_ERROR__CANNOT_CANCEL], words: { ours: 'cancelled', already: 'already' },
    fields: { battle: i.battle, cancel_reason: null },
  });
}

export type WithdrawFeeSpecInput = Readonly<{ admitted: AdmittedBattleChain; battle: string; payer: string }>;
/** withdraw-fee: fees and dust of a finalized battle to the Config treasury, once. "Done" is read
 * before the admin check; the vault must be the battle's, the treasury the admin's own account of
 * the mint, initialized and not frozen. */
export async function withdrawFeeSpec(i: WithdrawFeeSpecInput): Promise<SingleSpec> {
  const c = i.admitted, program = c.programAddress, battle = address(i.battle);
  const [vault] = await findVaultPda({ battle }, { programAddress: program });
  return Object.freeze({
    command: 'withdraw-fee', role: 'fee', subject: battle, journal: null,
    key: () => 'withdraw', owns: (k: string) => k === 'withdraw', addresses: [battle, vault, c.treasury],
    decide: (read: ChainRead) => {
      const [bRow, vRow, tRow] = read.accounts;
      const got = battleOf(bRow ?? null, program);
      if (got === null) return { wait: 'battle account' };
      if ('refuse' in got) return got;
      const b = got.battle;
      if (b.feeWithdrawn !== 0) return { done: true, fields: { amount: b.feeTotal + b.dust } };
      if (b.state === BATTLE_STATE.cancelled) return { refuse: 'cancelled: no fee' };
      if (b.state !== BATTLE_STATE.final) return { refuse: 'not final' };
      if (c.admin !== i.payer) return { refuse: 'not the admin' };
      if (b.vault !== vault || !vRow || !ok(() => tokenAccount(vRow, vault, c.mintAddress, battle))) return { refuse: 'vault' };
      if (!tRow || !ok(() => tokenAccount(tRow, c.treasury, c.mintAddress, c.admin))) return { refuse: 'treasury' };
      return { build: ctx => prepareWithdrawFee(ctx, battle, vault) };
    },
    sameArgs: () => true,
    otherInFlight: 'another withdraw-fee in flight', reversible: false,
    benign: [FLASHPOINT_BATTLE_ERROR__FEE_ALREADY_WITHDRAWN], words: { ours: 'withdrawn', already: 'already' },
    fields: { battle, amount: null, treasury: c.treasury },
  });
}

// ----- the dispatch -----

export type CommandRunInput = Readonly<{
  args: CliArgs; chain: BattleChainPort; wallet: BattleWallet; state: RunnerState; subject: string;
  admitted: AdmittedBattleChain; deployment: BattleDeployment | null; match: BattleMatch | null; reviewFingerprint: string;
}>;
export type CommandRunOptions = Readonly<{
  sleep: (ms: number) => Promise<void>; clockMs: () => number; deadlineAt: number;
  shouldStop?: () => boolean; progress?: (e: import('./send.js').ProgressEvent) => void; reconcileEveryMs?: number;
}>;

/** Run one chain command to its JSON report. */
export async function runCommand(input: CommandRunInput, options: CommandRunOptions): Promise<Readonly<Record<string, unknown>> & Readonly<{ outcome: string }>> {
  const { args, chain, wallet, state, admitted, subject } = input;
  const common = {
    cuPrice: args.cuPrice, sleep: options.sleep, clockMs: options.clockMs,
    ...(options.shouldStop ? { shouldStop: options.shouldStop } : {}), ...(options.progress ? { progress: options.progress } : {}),
    ...(options.reconcileEveryMs !== undefined ? { reconcileEveryMs: options.reconcileEveryMs } : {}),
  };
  const run = { chain, wallet, state, admitted, reviewFingerprint: input.reviewFingerprint };
  const single = { ...common, deadlineAt: options.deadlineAt };
  switch (args.command) {
    case 'check': throw new RunnerRefusal('arguments', 'command');
    case 'run':
      if (input.match === null) throw new RunnerRefusal('journal', '');
      return runKeeper({ ...run, match: input.match, battle: subject }, { ...common, ...(args.maxWallS ? { maxWallMs: args.maxWallS * 1000 } : {}) });
    case 'create': {
      if (input.match === null) throw new RunnerRefusal('journal', '');
      const m = input.match;
      const params: CreateBattleParams = {
        battleId: args.battleId!, matchId: Uint8Array.from(m.binding.matchId), rulesHash: Uint8Array.from(args.rulesHash!), entryAmount: args.entryAmount!,
        minPlayers: args.minPlayers!, joinDeadline: args.joinDeadline!, windowSecs: m.binding.windowSecs, deltaSecs: m.binding.deltaSecs,
      };
      return runSingle(run, createSpec({ battle: subject, params, match: m, admitted }), single);
    }
    case 'init-config':
      if (input.deployment === null) throw new RunnerRefusal('admission', 'program pin required for init-config');
      return runSingle(run, await initConfigSpec({ admitted, deployment: input.deployment, upgradeAuthority: wallet.cosigners[0]! }), single);
    case 'set-config':
      return runSingle(run, await setConfigSpec({ admitted, payer: wallet.address, target: { admin: args.newAdmin!, keeper: args.newKeeper! }, deployment: input.deployment }), single);
    case 'cancel':
      return runSingle(run, cancelSpec({ admitted, battle: subject, payer: wallet.address, reason: args.reason! }), single);
    case 'withdraw-fee':
      return runSingle(run, await withdrawFeeSpec({ admitted, battle: subject, payer: wallet.address }), single);
    default: {
      const report = await runPlayer({ ...run, battle: subject }, playerCommand(args), { ...common, timeoutMs: Math.max(1, options.deadlineAt - options.clockMs()) });
      return Object.freeze({ ...report, battle: subject });
    }
  }
}
