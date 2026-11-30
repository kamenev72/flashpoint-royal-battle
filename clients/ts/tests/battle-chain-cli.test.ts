import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { generateKeyPairSync } from 'node:crypto';
import { chmodSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { createServer as createHttpServer } from 'node:http';
import { createServer, type AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join, sep } from 'node:path';
import { pathToFileURL } from 'node:url';
import { test } from 'node:test';
import { getMintCodec, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { getAddressDecoder, getAddressEncoder, none, type Address } from '@solana/kit';
import {
  BATTLE_ELF, FLASHPOINT_BATTLE_ERROR__INVALID_DEADLINE, FLASHPOINT_BATTLE_PROGRAM_ADDRESS, findBattlePda, findBattleProgramDataPda, findConfigPda, findVaultPda, getBattleDecoder, LOADER_V3,
  getBattleEncoder, getConfigEncoder, BATTLE_STATE, findEntryPda, getEntryDecoder, getEntryEncoder,
} from '../src/battle/chain/index.js';
import {
  admissionInput, BATTLE_DEVNET, checkCommandKeys, CLI_GRAMMAR, commandBinding, exitCode, inFlightAtLock, keyFilePaths, loadMatch, MAINNET_BETA_GENESIS_HASH,
  parseCliArgs, programExpectation, RunnerRefusal, RunnerState, SUCCESS_WORDS,
} from '../src/battle/chain/runner/index.js';
import { repoRoot } from '../tools/codegen.mjs';

const CLI = join(repoRoot(), 'tools/battle/battle.mjs');
const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n));
const LOCAL = join(repoRoot(), 'tools/battle/journals');

function cli(args: string[]) {
  const r = spawnSync(process.execPath, [CLI, ...args], { encoding: 'utf8', timeout: 60_000, env: { PATH: process.env.PATH ?? '' } });
  return { code: r.status, stdout: r.stdout, stderr: r.stderr };
}
/** A scratch dir (0700) with a key file written at run time: source holds no key bytes. */
function scratch() {
  const dir = mkdtempSync(join(tmpdir(), 'fp065-cli-'));
  chmodSync(dir, 0o700);
  const state = join(dir, 'state');
  mkdirSync(state, { mode: 0o700 });
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const priv = privateKey.export({ format: 'der', type: 'pkcs8' }).subarray(-32);
  const pub = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
  const keyFile = join(dir, 'player.json');
  writeFileSync(keyFile, JSON.stringify([...priv, ...pub]), { mode: 0o600 });
  return { dir, state, keyFile, pub: getAddressDecoder().decode(pub) };
}
const playerArgs = (s: ReturnType<typeof scratch>, rpc = 'http://127.0.0.1:1', keyFile = s.keyFile, extra: readonly string[] = []) =>
  ['join', '--rpc', rpc, '--genesis', key(7), '--mint', key(4), '--keeper', key(1), '--keypair', keyFile, '--state', s.state, '--battle-id', '7', '--tickets', '1', ...extra];
/** A closed-port run bounded to 1 s: admission's genesis retries (about 10 s) end 'stopped'. */
const BOUNDED = ['--max-wall-s', '1'] as const;

test('cli_args_refuse_before_any_io', () => {
  const refuses = (argv: string[], detail?: string) => assert.throws(() => parseCliArgs(argv), (e: unknown) => e instanceof RunnerRefusal && e.category === 'arguments' && (detail === undefined || e.detail === detail), argv.join(' '));
  refuses([], 'command');
  refuses(['deploy'], 'command');
  refuses(['check', '--journal', 'j'], 'births');
  refuses(['check', '--journal', 'j', '--births', 'b', '--journal', 'k'], 'journal');
  refuses(['check', '--journal', 'j', '--births', 'b', '--rpc', 'http://127.0.0.1:8899'], 'rpc');
  const base = ['--genesis', key(7), '--mint', key(4), '--keeper', key(1), '--keypair', 'k', '--state', 's', '--battle-id', '7'];
  for (const rpc of ['https://api.devnet.solana.com', 'http://localhost:8899', 'http://127.0.0.1', 'http://127.0.0.1:65536', 'http://10.0.0.1:8899']) {
    refuses(['claim', '--rpc', rpc, ...base], 'rpc');
  }
  refuses(['join', '--rpc', 'http://127.0.0.1:8899', ...base, '--tickets', '0'], 'tickets');
  refuses(['join', '--rpc', 'http://127.0.0.1:8899', ...base, '--tickets', '01'], 'tickets');
  refuses(['join', '--rpc', 'http://127.0.0.1:8899', ...base, '--tickets', '4294967296'], 'tickets');
  refuses(['pick', '--rpc', 'http://127.0.0.1:8899', ...base, '--round', '24', '--outcome', '1'], 'round');
  refuses(['pick', '--rpc', 'http://127.0.0.1:8899', ...base, '--round', '0', '--outcome', '4'], 'outcome');
  refuses(['claim', '--rpc', 'http://127.0.0.1:8899', ...base, '--cu-price', '100001'], 'cu-price');
  refuses(['claim', '--rpc', 'http://127.0.0.1:8899', ...base, '--tickets', '1'], 'tickets');
  refuses(['claim', '--rpc', 'http://127.0.0.1:8899', ...base.map(x => x === key(4) ? 'not-an-address' : x)], 'mint');
  const create = ['create', '--rpc', 'http://127.0.0.1:8899', '--genesis', key(7), '--mint', key(4), '--keypair', 'k', '--state', 's', '--battle-id', '7', '--journal', 'j', '--births', 'b', '--entry-amount', '1', '--join-deadline', '1800000000'];
  refuses([...create, '--min-players', '1', '--rules-hash', '0'.repeat(64)], 'min-players');
  refuses([...create, '--min-players', '3', '--rules-hash', 'AB'.repeat(32)], 'rules-hash');
  // Players and create may bound their run (1 s to 1 day).
  const joinArgs = ['join', '--rpc', 'http://127.0.0.1:8899', ...base, '--tickets', '1'];
  assert.equal(parseCliArgs([...joinArgs, '--max-wall-s', '300']).maxWallS, 300);
  assert.equal(parseCliArgs(joinArgs).maxWallS, undefined);
  refuses([...joinArgs, '--max-wall-s', '0'], 'max-wall-s');
  refuses([...joinArgs, '--max-wall-s', '86401'], 'max-wall-s');
  assert.equal(parseCliArgs([...create, '--min-players', '3', '--rules-hash', '0'.repeat(64), '--max-wall-s', '90']).maxWallS, 90);
  const ok = parseCliArgs([...create, '--min-players', '3', '--rules-hash', '0'.repeat(64), '--progress']);
  assert.equal(ok.command, 'create');
  assert.equal(ok.minPlayers, 3);
  assert.equal(ok.progress, true);
  assert.equal(ok.cuPrice, 0n);
  assert.deepEqual(ok.endpoint, { kind: 'loopback', url: 'http://127.0.0.1:8899', genesis: key(7) });
  assert.equal(ok.upgradeAuthority, undefined);
  // The endpoint rule (step 4c): exactly one of --rpc and --cluster; loopback needs --genesis;
  // devnet refuses --genesis and needs --upgrade-authority; only `devnet`, exactly.
  const account = ['--mint', key(4), '--keypair', 'k', '--state', 's', '--battle-id', '7'];
  const wf = (...e: string[]) => ['withdraw-fee', ...e, ...account];
  refuses(wf(), 'rpc');
  refuses(wf('--rpc', 'http://127.0.0.1:8899', '--cluster', 'devnet', '--upgrade-authority', 'none'), 'rpc');
  refuses(wf('--rpc', 'http://127.0.0.1:8899'), 'genesis');
  refuses(wf('--cluster', 'devnet', '--genesis', BATTLE_DEVNET.genesisHash, '--upgrade-authority', 'none'), 'genesis');
  refuses(wf('--cluster', 'devnet'), 'upgrade-authority');
  for (const c of ['mainnet', 'Devnet', 'devnet ', 'testnet', 'https://api.devnet.solana.com']) refuses(wf('--cluster', c, '--upgrade-authority', 'none'), 'cluster');
  for (const u of ['None', 'null', '', 'not-an-address']) refuses(wf('--cluster', 'devnet', '--upgrade-authority', u), u === '' ? 'upgrade-authority' : 'upgrade-authority');
  refuses(['check', '--journal', 'j', '--births', 'b', '--cluster', 'devnet'], 'cluster');
  const dev = parseCliArgs(wf('--cluster', 'devnet', '--upgrade-authority', key(70)));
  assert.deepEqual([dev.endpoint, dev.upgradeAuthority], [{ kind: 'devnet', url: 'https://api.devnet.solana.com', genesis: 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG' }, key(70)]);
  assert.equal(parseCliArgs(wf('--cluster', 'devnet', '--upgrade-authority', 'none')).upgradeAuthority, null, '`none` is a pin, not a missing flag');
  assert.equal(parseCliArgs(wf('--rpc', 'http://127.0.0.1:8899', '--genesis', key(7), '--upgrade-authority', 'none')).upgradeAuthority, null);
  // A loopback URL never reaches the devnet or mainnet-beta genesis (a proxy would skip devnet's
  // pacing and program pin): refused 'genesis'.
  for (const g of [BATTLE_DEVNET.genesisHash, MAINNET_BETA_GENESIS_HASH]) {
    assert.throws(() => parseCliArgs(wf('--rpc', 'http://127.0.0.1:8899', '--genesis', g, '--upgrade-authority', 'none')), (e: unknown) => e instanceof RunnerRefusal && e.category === 'genesis', g);
  }
  // The new commands' closed flag sets.
  const lb = ['--rpc', 'http://127.0.0.1:8899', '--genesis', key(7)];
  const init = ['init-config', ...lb, '--mint', key(4), '--keypair', 'k', '--state', 's', '--keeper', key(1), '--admin', key(2), '--upgrade-authority-keypair', 'u'];
  assert.deepEqual([parseCliArgs(init).admin, parseCliArgs(init).upgradeAuthorityKeypair], [key(2), 'u']);
  for (const drop of ['--admin', '--keeper', '--upgrade-authority-keypair']) {
    const i = init.indexOf(drop);
    refuses([...init.slice(0, i), ...init.slice(i + 2)], drop.slice(2));
  }
  refuses([...init, '--battle-id', '7'], 'battle-id');
  refuses([...init, '--treasury', key(3)], 'treasury');
  refuses(init.map(x => x === key(2) ? 'x' : x), 'admin');
  const setc = ['set-config', ...lb, '--mint', key(4), '--keypair', 'k', '--state', 's', '--new-admin', key(2), '--new-keeper', key(1)];
  assert.equal(parseCliArgs([...setc, '--new-admin-keypair', 'n']).newAdminKeypair, 'n');
  refuses([...setc, '--keeper', key(1)], 'keeper');
  refuses(setc.slice(0, -2), 'new-keeper');
  const cancel = ['cancel', ...lb, ...account, '--keeper', key(1)];
  assert.deepEqual(['match-cancelled', 'match-abandoned', 'timeout'].map(r => parseCliArgs([...cancel, '--reason', r]).reason), [1, 2, 4]);
  for (const r of ['3', '1', 'too-few-players', 'Timeout', 'cancelled']) refuses([...cancel, '--reason', r], 'reason');
  refuses(cancel, 'reason');
  refuses([...wf(...lb), '--keeper', key(1)], 'keeper');
  assert.equal(parseCliArgs([...wf(...lb), '--max-wall-s', '60']).maxWallS, 60);
});

test('cli_grammar_is_the_hand_kept_mirror', () => {
  // The localhost cycle builds its argv from this fixture: a grammar change must update both.
  const fixture = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-cli-grammar.json'), 'utf8'));
  assert.deepEqual(JSON.parse(JSON.stringify(CLI_GRAMMAR)), fixture);
  assert.ok(Object.isFrozen(CLI_GRAMMAR) && Object.isFrozen(CLI_GRAMMAR.commands));
  // The endpoint table is what the parser does: every mode's required flags parse to that mode;
  // each dropped required flag is refused; each optional flag is accepted; an endpoint flag the
  // mode does not list, and a mix of both modes, are refused; a command without an endpoint takes
  // none of them.
  const values: Record<string, string> = { rpc: 'http://127.0.0.1:8899', genesis: key(7), cluster: 'devnet', 'upgrade-authority': key(70) };
  const all = ['rpc', 'genesis', 'cluster', 'upgrade-authority'];
  const argv = (flags: readonly string[]) => ['withdraw-fee', '--mint', key(4), '--keypair', 'k', '--state', 's', '--battle-id', '7', ...flags.flatMap(f => [`--${f}`, values[f]!])];
  const refusedArgv = (flags: readonly string[]) => assert.throws(() => parseCliArgs(argv(flags)), RunnerRefusal, flags.join(' '));
  for (const mode of ['loopback', 'devnet'] as const) {
    const { required, optional } = CLI_GRAMMAR.endpoint[mode];
    assert.equal(parseCliArgs(argv(required)).endpoint?.kind, mode);
    for (const r of required) refusedArgv(required.filter(x => x !== r));
    for (const o of optional) assert.equal(parseCliArgs(argv([...required, o])).endpoint?.kind, mode, o);
    for (const other of all.filter(f => !required.includes(f) && !optional.includes(f))) refusedArgv([...required, other]);
  }
  refusedArgv([...new Set([...CLI_GRAMMAR.endpoint.loopback.required, ...CLI_GRAMMAR.endpoint.devnet.required])]);
  assert.deepEqual([...all].sort(), [...new Set([...CLI_GRAMMAR.endpoint.loopback.required, ...CLI_GRAMMAR.endpoint.loopback.optional, ...CLI_GRAMMAR.endpoint.devnet.required, ...CLI_GRAMMAR.endpoint.devnet.optional])].sort());
  for (const f of all) assert.throws(() => parseCliArgs(['check', '--journal', 'j', '--births', 'b', `--${f}`, values[f]!]), RunnerRefusal, f);
  for (const [c, spec] of Object.entries(CLI_GRAMMAR.commands)) assert.equal(spec.endpoint, c !== 'check', c);
});

test('cli_exit_codes_and_the_offline_key_checks', async () => {
  // Every outcome word: 0 when the command's goal holds on chain, 1 for refused and stopped.
  const zero: [string, string][] = [['check', 'ok'], ['create', 'created'], ['create', 'exists'], ['join', 'joined'], ['join', 'already'],
    ['pick', 'confirmed'], ['claim', 'confirmed'], ['refund', 'already'], ['top-up', 'confirmed'], ['init-config', 'initialized'], ['init-config', 'already'],
    ['set-config', 'set'], ['set-config', 'already'], ['cancel', 'cancelled'], ['cancel', 'already'], ['withdraw-fee', 'withdrawn'], ['withdraw-fee', 'already']];
  for (const [c, o] of zero) assert.equal(exitCode(c as never, { outcome: o }), 0, `${c} ${o}`);
  for (const c of Object.keys(SUCCESS_WORDS)) for (const o of ['refused', 'stopped', 'done']) assert.equal(exitCode(c as never, { outcome: o }), 1, `${c} ${o}`);
  for (const [c, o] of [['init-config', 'set'], ['set-config', 'initialized'], ['cancel', 'withdrawn'], ['withdraw-fee', 'cancelled'], ['create', 'already']]) assert.equal(exitCode(c as never, { outcome: o! }), 1, `${c} ${o}`);
  assert.deepEqual([exitCode('run', { outcome: 'cancelled', parity: null }), exitCode('run', { outcome: 'done', parity: null }), exitCode('run', { outcome: 'done', parity: { unexplained: 0 } })], [0, 1, 0]);
  // The key files a command reads, and the identity checks against its flags.
  const lb = ['--rpc', 'http://127.0.0.1:8899', '--genesis', key(7), '--mint', key(4), '--keypair', 'k', '--state', 's'];
  const A = key(2), U = key(40), N = key(41), K = key(1);
  const init = parseCliArgs(['init-config', ...lb, '--keeper', K, '--admin', A, '--upgrade-authority-keypair', 'u']);
  assert.deepEqual(keyFilePaths(init), ['k', 'u']);
  const keypair = (detail?: string) => (e: unknown) => e instanceof RunnerRefusal && e.category === 'keypair' && (detail === undefined || e.detail === detail);
  checkCommandKeys(init, { address: A, cosigners: [U] });
  assert.throws(() => checkCommandKeys(init, { address: N, cosigners: [U] }), keypair('admin'));
  assert.throws(() => checkCommandKeys(init, { address: A, cosigners: [] }), keypair());
  const pinned = parseCliArgs(['init-config', ...lb, '--keeper', K, '--admin', A, '--upgrade-authority-keypair', 'u', '--upgrade-authority', U]);
  checkCommandKeys(pinned, { address: A, cosigners: [U] });
  assert.throws(() => checkCommandKeys(pinned, { address: A, cosigners: [N] }), keypair('upgrade authority'));
  assert.throws(() => checkCommandKeys(parseCliArgs(['init-config', ...lb, '--keeper', K, '--admin', A, '--upgrade-authority-keypair', 'u', '--upgrade-authority', 'none']), { address: A, cosigners: [U] }), keypair('upgrade authority'));
  // The keeper is never the upgrade authority (review 4c-2 #7), as the admin is not: refused offline.
  const keeperUa = parseCliArgs(['init-config', ...lb, '--keeper', U, '--admin', A, '--upgrade-authority-keypair', 'u']);
  assert.throws(() => checkCommandKeys(keeperUa, { address: A, cosigners: [U] }), keypair('keeper is the upgrade authority'));
  // init-config pins the program on its co-signer's address unless a flag says otherwise.
  assert.deepEqual([programExpectation(init, { cosigners: [U] }), programExpectation(pinned, { cosigners: [U] })], [{ upgradeAuthority: U }, { upgradeAuthority: U }]);
  assert.deepEqual(admissionInput(init, { address: A, cosigners: [U] }), { genesisHash: key(7), mint: key(4), keeper: K, program: { upgradeAuthority: U }, init: { admin: A, keeper: K } });
  // set-config: the new admin's key iff it is not the payer, and it must be that address.
  const same = parseCliArgs(['set-config', ...lb, '--new-admin', A, '--new-keeper', K]);
  const hand = parseCliArgs(['set-config', ...lb, '--new-admin', N, '--new-keeper', K, '--new-admin-keypair', 'n']);
  assert.deepEqual([keyFilePaths(same), keyFilePaths(hand)], [['k'], ['k', 'n']]);
  checkCommandKeys(same, { address: A, cosigners: [] });
  checkCommandKeys(hand, { address: A, cosigners: [N] });
  assert.throws(() => checkCommandKeys(hand, { address: A, cosigners: [U] }), keypair('new admin key'));
  assert.throws(() => checkCommandKeys(parseCliArgs(['set-config', ...lb, '--new-admin', N, '--new-keeper', K]), { address: A, cosigners: [] }), keypair('new admin key'));
  assert.throws(() => checkCommandKeys(parseCliArgs(['set-config', ...lb, '--new-admin', A, '--new-keeper', K, '--new-admin-keypair', 'n']), { address: A, cosigners: [N] }), keypair('new admin key'));
  // `none` on a non-init command is a pin (decision D8: never `??`), and the admin commands pin no keeper.
  const none = parseCliArgs(['set-config', ...lb, '--new-admin', A, '--new-keeper', K, '--upgrade-authority', 'none']);
  assert.deepEqual(programExpectation(none, { cosigners: [] }), { upgradeAuthority: null });
  assert.equal(programExpectation(same, { cosigners: [] }), null);
  assert.equal(admissionInput(none, { address: A, cosigners: [] }).keeper, null);
  // cancel: the keeper's key with a match reason; any other key on the timeout only.
  const cancel = (r: string) => parseCliArgs(['cancel', ...lb, '--battle-id', '7', '--keeper', K, '--reason', r]);
  checkCommandKeys(cancel('match-cancelled'), { address: K, cosigners: [] });
  checkCommandKeys(cancel('timeout'), { address: N, cosigners: [] });
  const reason = (e: unknown) => e instanceof RunnerRefusal && e.category === 'arguments' && e.detail === 'reason';
  assert.throws(() => checkCommandKeys(cancel('timeout'), { address: K, cosigners: [] }), reason);
  assert.throws(() => checkCommandKeys(cancel('match-abandoned'), { address: N, cosigners: [] }), reason);
  assert.equal(admissionInput(cancel('timeout'), { address: N, cosigners: [] }).keeper, K);
  // Devnet: the program pin is always there (the grammar requires it).
  const dv = parseCliArgs(['withdraw-fee', '--cluster', 'devnet', '--upgrade-authority', U, '--mint', key(4), '--keypair', 'k', '--state', 's', '--battle-id', '7']);
  assert.deepEqual(admissionInput(dv, { address: A, cosigners: [] }), { genesisHash: BATTLE_DEVNET.genesisHash, mint: key(4), keeper: null, program: { upgradeAuthority: U } });
});

test('cli_refuses_with_a_category_only', () => {
  const s = scratch();
  try {
    const refused = (args: string[], category: string) => {
      const r = cli(args);
      assert.equal(r.code, 1, args.join(' '));
      assert.equal(r.stdout, '');
      assert.equal(r.stderr, `battle refused: ${category}\n`, args.join(' '));
      assert.ok(!r.stderr.includes(s.dir), 'no path in the output');
    };
    refused(['join'], 'arguments');
    refused(playerArgs(s, 'https://api.devnet.solana.com'), 'arguments');
    // Key files: a symlink, too large, a FIFO-like non-file (a directory), a wrong public half.
    const link = join(s.dir, 'link.json'); symlinkSync(s.keyFile, link);
    refused(playerArgs(s, undefined, link), 'keypair: key file');
    const big = join(s.dir, 'big.json'); writeFileSync(big, ' '.repeat(2048), { mode: 0o600 });
    refused(playerArgs(s, undefined, big), 'keypair: key file');
    refused(playerArgs(s, undefined, s.state), 'keypair: key file');
    const shape = join(s.dir, 'shape.json'); writeFileSync(shape, JSON.stringify([1, 2, 3]), { mode: 0o600 });
    refused(playerArgs(s, undefined, shape), 'keypair: key shape');
    const bytes = JSON.parse(readFileSync(s.keyFile, 'utf8')) as number[];
    const other = scratch();
    const mixed = join(s.dir, 'mixed.json');
    writeFileSync(mixed, JSON.stringify([...bytes.slice(0, 32), ...(JSON.parse(readFileSync(other.keyFile, 'utf8')) as number[]).slice(32)]), { mode: 0o600 });
    refused(playerArgs(s, undefined, mixed), 'keypair: pair');
    rmSync(other.dir, { recursive: true, force: true });
    // A state directory others can write to.
    chmodSync(s.state, 0o777);
    refused(playerArgs(s), 'state: state dir');
    chmodSync(s.state, 0o700);
    // Devnet mode: every case fails offline (no test reaches the network). A bad key; a bad state
    // dir; the upgrade authority's key equal to the admin's; --admin not the key's address; a
    // new-admin key of another address; the keeper's key on the timeout path.
    const dv = ['--cluster', 'devnet', '--upgrade-authority', key(70), '--mint', key(4), '--state', s.state];
    refused(['withdraw-fee', ...dv, '--keypair', big, '--battle-id', '7'], 'keypair: key file');
    chmodSync(s.state, 0o777);
    refused(['withdraw-fee', ...dv, '--keypair', s.keyFile, '--battle-id', '7'], 'state: state dir');
    chmodSync(s.state, 0o700);
    const second = scratch();
    refused(['init-config', ...dv, '--keypair', s.keyFile, '--upgrade-authority-keypair', s.keyFile, '--admin', s.pub, '--keeper', key(1)], 'keypair: duplicate');
    refused(['init-config', ...dv, '--keypair', s.keyFile, '--upgrade-authority-keypair', second.keyFile, '--admin', key(2), '--keeper', key(1)], 'keypair: admin');
    refused(['init-config', ...dv.map(x => x === key(70) ? key(71) : x), '--keypair', s.keyFile, '--upgrade-authority-keypair', second.keyFile, '--admin', s.pub, '--keeper', key(1)], 'keypair: upgrade authority');
    refused(['set-config', ...dv, '--keypair', s.keyFile, '--new-admin', key(41), '--new-keeper', key(1), '--new-admin-keypair', second.keyFile], 'keypair: new admin key');
    refused(['set-config', ...dv, '--keypair', s.keyFile, '--new-admin', key(41), '--new-keeper', key(1)], 'keypair: new admin key');
    // Without JSON.rawJSON (the lossless transport's capability) every chain command refuses early.
    const noRaw = spawnSync(process.execPath, ['--import', 'data:text/javascript,delete JSON.rawJSON', CLI, ...playerArgs(s)], { encoding: 'utf8', timeout: 60_000, env: { PATH: process.env.PATH ?? '' } });
    assert.deepEqual([noRaw.status, noRaw.stdout, noRaw.stderr], [1, '', 'battle refused: error: lossless JSON\n']);
    refused(['cancel', ...dv, '--keypair', s.keyFile, '--battle-id', '7', '--keeper', s.pub, '--reason', 'timeout'], 'arguments');
    refused(['cancel', ...dv, '--keypair', s.keyFile, '--battle-id', '7', '--keeper', key(1), '--reason', 'match-cancelled'], 'arguments');
    refused(['withdraw-fee', '--rpc', 'http://127.0.0.1:1', '--genesis', BATTLE_DEVNET.genesisHash, '--mint', key(4), '--state', s.state, '--keypair', s.keyFile, '--battle-id', '7'], 'genesis');
    refused(['withdraw-fee', '--rpc', 'http://127.0.0.1:1', '--genesis', MAINNET_BETA_GENESIS_HASH, '--mint', key(4), '--state', s.state, '--keypair', s.keyFile, '--battle-id', '7'], 'genesis');
    rmSync(second.dir, { recursive: true, force: true });
    assert.deepEqual(readdirSync(s.state), [], 'nothing written by an offline refusal');
  } finally {
    rmSync(s.dir, { recursive: true, force: true });
  }
});

test('cli_check_accepts_every_golden_births_file_and_refuses_one_changed_byte', () => {
  const dirs = [join(repoRoot(), 'clients/ts/src/battle/journal/journals'), join(repoRoot(), 'clients/ts/src/battle/journal/vectors'), LOCAL];
  let n = 0;
  for (const dir of dirs) {
    for (const f of readdirSync(dir).filter(x => x.endsWith('.births.json'))) {
      const births = join(dir, f);
      const id = JSON.parse(readFileSync(births, 'utf8')).journal_id as string;
      const r = cli(['check', '--journal', join(dir, id + '.json'), '--births', births]);
      assert.equal(r.code, 0, `${f}: ${r.stderr}`);
      const out = JSON.parse(r.stdout);
      assert.deepEqual([out.schema, out.command, out.outcome], ['fp065.battle-cli/v1', 'check', 'ok'], f);
      n += 1;
    }
  }
  assert.ok(n >= 10);
  const s = scratch();
  try {
    const changed = join(s.dir, 'changed.births.json');
    writeFileSync(changed, readFileSync(join(LOCAL, 'fp065-localhost.births.json'), 'utf8').replace('"winner":1', '"winner":2'));
    const r = cli(['check', '--journal', join(LOCAL, 'fp065-localhost.json'), '--births', changed]);
    assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', 'battle refused: births\n']);
  } finally {
    rmSync(s.dir, { recursive: true, force: true });
  }
});

/** A loopback port nothing listens on. */
async function closedPort(): Promise<number> {
  const srv = createServer();
  await new Promise<void>(r => srv.listen(0, '127.0.0.1', r));
  const port = (srv.address() as { port: number }).port;
  await new Promise<void>(r => srv.close(() => r()));
  return port;
}

test('cli_unreachable_rpc_and_the_state_lock', async () => {
  const s = scratch();
  try {
    const rpc = `http://127.0.0.1:${await closedPort()}`;
    const r = cli(playerArgs(s, rpc));
    assert.equal(r.code, 1);
    assert.equal(r.stderr, '');
    const out = JSON.parse(r.stdout);
    assert.deepEqual([out.schema, out.command, out.outcome, out.refusal.category], ['fp065.battle-cli/v1', 'join', 'refused', 'rpc']);
    assert.equal(r.stdout.trim().split('\n').length, 1, 'one JSON line');
    // A live process holds the state: refused before any RPC. A dead holder's lock is taken over.
    assert.deepEqual(readdirSync(s.state).filter(f => f.endsWith('.lock')), [], 'the lock is released on exit');
    const [battle] = await findBattlePda(7n);
    const lock = join(s.state, `player-${battle}-${s.pub}.json.lock`);
    writeFileSync(lock, String(process.pid), { mode: 0o600 });
    assert.deepEqual([cli(playerArgs(s, rpc)).stderr], ['battle refused: state: held by a live process\n']);
    const dead = spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))'], { encoding: 'utf8' }).stdout;
    writeFileSync(lock, dead, { mode: 0o600 });
    const t0 = Date.now();
    const again = cli(playerArgs(s, rpc, s.keyFile, BOUNDED));
    // Stopped in admission, before the state opened: no state file, so nothing was ever signed.
    assert.deepEqual([JSON.parse(again.stdout).outcome, JSON.parse(again.stdout).in_flight], ['stopped', false], 'a dead holder is taken over');
    assert.ok(Date.now() - t0 < 8_000, `bounded run took ${Date.now() - t0} ms`);
  } finally {
    rmSync(s.dir, { recursive: true, force: true });
  }
});

/** The CLI in a child; `extra.node` goes before the script (an `--import` stub), `extra.env` adds
 * to the bare PATH. */
function cliAsync(args: string[], extra: Readonly<{ node?: readonly string[]; env?: Readonly<Record<string, string>> }> = {}): Promise<{ code: number | null; stdout: string; stderr: string }> {
  return new Promise(resolve => {
    const p = spawn(process.execPath, [...(extra.node ?? []), CLI, ...args], { env: { PATH: process.env.PATH ?? '', ...extra.env } });
    let stdout = '', stderr = '';
    p.stdout.on('data', (d: Buffer) => { stdout += d.toString('utf8'); });
    p.stderr.on('data', (d: Buffer) => { stderr += d.toString('utf8'); });
    const t = setTimeout(() => p.kill('SIGKILL'), 60_000);
    p.on('close', code => { clearTimeout(t); resolve({ code, stdout, stderr }); });
  });
}

const CLOCK = 'SysvarC1ock11111111111111111111111111111111';
const b64 = (u: Uint8Array) => Buffer.from(u).toString('base64');
type Row = { owner: string; data: Uint8Array; executable?: boolean };
/** A JSON-RPC stub on 127.0.0.1 with the answers the CLI asks for; `rows` maps addresses to accounts
 * and `simulate` answers each simulation in turn. A blockhash is valid `blockhashBlocks` blocks
 * past the slot that issued it (default 150; -40: expired at the next read). */
async function stubRpc(o: { genesis: string; rows: Map<string, Row>; simulate: () => unknown; readsFailAfterSend?: boolean; blockhashBlocks?: number }) {
  let slot = 1000;
  const calls: string[] = [];
  const answer = (method: string, params: unknown[]): unknown => {
    calls.push(method);
    slot += 1;
    switch (method) {
      case 'getGenesisHash': return o.genesis;
      case 'getEpochInfo': return { absoluteSlot: slot - 32, blockHeight: slot - 40, epoch: 0, slotIndex: slot - 32, slotsInEpoch: 432000, transactionCount: null };
      case 'getMultipleAccounts':
        if (o.readsFailAfterSend && calls.includes('sendTransaction')) throw new Error('reads fail after the send');
        return { context: { slot }, value: (params[0] as string[]).map(k => {
        const row = k === CLOCK ? { owner: 'Sysvar1111111111111111111111111111111111111', data: (() => { const c = new Uint8Array(40); new DataView(c.buffer).setBigInt64(32, 1_800_000_000n, true); return c; })() } : o.rows.get(k);
        return row ? { data: [b64(row.data), 'base64'], executable: row.executable === true, lamports: 1_000_000, owner: row.owner, rentEpoch: 0, space: row.data.length } : null;
      }) };
      case 'getLatestBlockhash': return { context: { slot }, value: { blockhash: key(9), lastValidBlockHeight: slot + (o.blockhashBlocks ?? 150) } };
      case 'simulateTransaction': return { context: { slot }, value: { err: o.simulate(), logs: [], accounts: null, unitsConsumed: 0, returnData: null } };
      case 'sendTransaction': throw new Error('the stub never accepts a send');
      case 'getSignatureStatuses': return { context: { slot }, value: (params[0] as string[]).map(() => null) };
      default: throw new Error(`stub: ${method}`);
    }
  };
  const srv = createHttpServer((req, res) => {
    let body = '';
    req.on('data', (c: Buffer) => { body += c.toString('utf8'); });
    req.on('end', () => {
      const q = JSON.parse(body) as { id: unknown; method: string; params?: unknown[] };
      let out: object;
      try { out = { jsonrpc: '2.0', id: q.id, result: answer(q.method, q.params ?? []) }; } catch (e) { out = { jsonrpc: '2.0', id: q.id, error: { code: -32000, message: String(e) } }; }
      res.setHeader('content-type', 'application/json');
      res.end(JSON.stringify(out));
    });
  });
  await new Promise<void>(done => srv.listen(0, '127.0.0.1', done));
  return { url: `http://127.0.0.1:${(srv.address() as AddressInfo).port}`, calls, close: () => new Promise<void>(done => srv.close(() => done())) };
}

test('cli_create_against_a_stub_rpc_reaches_admission_the_state_file_and_simulation', async () => {
  const s = scratch();
  const genesis = key(7);
  const [config, bump] = await findConfigPda();
  const [battle] = await findBattlePda(7n);
  const MINT = key(4);
  const rows = new Map<string, Row>([
    [config, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getConfigEncoder().encode({ admin: key(3) as Address, keeper: s.pub as Address, treasury: key(5) as Address, mint: MINT as Address, bump })) }],
    [MINT, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getMintCodec().encode({ mintAuthority: none(), supply: 0n, decimals: 6, isInitialized: true, freezeAuthority: none() })) }],
  ]);
  // First simulation: the node lacks the blockhash (retried after a sleep); then a program refusal.
  let sims = 0;
  const stub = await stubRpc({ genesis, rows, simulate: () => (++sims === 1 ? 'BlockhashNotFound' : { InstructionError: [0, { Custom: FLASHPOINT_BATTLE_ERROR__INVALID_DEADLINE }] }) });
  const create = (rpc: string, g = genesis) => ['create', '--rpc', rpc, '--genesis', g, '--mint', MINT, '--keypair', s.keyFile, '--state', s.state, '--battle-id', '7',
    '--journal', join(LOCAL, 'fp065-localhost.json'), '--births', join(LOCAL, 'fp065-localhost.births.json'),
    '--entry-amount', '1000000', '--min-players', '3', '--join-deadline', '1800000600', '--rules-hash', '0'.repeat(64)];
  const stateFile = join(s.state, `keeper-${battle}-${s.pub}.json`);
  const one = (r: { code: number | null; stdout: string; stderr: string }) => {
    assert.equal(r.stdout.trim().split('\n').length, 1, r.stdout + r.stderr);
    assert.ok(!r.stdout.includes(s.dir), 'no path in the output');
    return JSON.parse(r.stdout);
  };
  try {
    // Another cluster's genesis: refused before admission, nothing written.
    const g = one(await cliAsync(create(stub.url, key(8))));
    assert.deepEqual([g.outcome, g.refusal.category], ['refused', 'genesis']);
    assert.throws(() => lstatSync(stateFile));
    // Admission passes; the state file is created (0600, parsable); the first simulation is retried
    // after a sleep and the second is the program's refusal: nothing signed, nothing sent.
    const c = one(await cliAsync(create(stub.url)));
    assert.deepEqual([c.outcome, c.refusal.category, c.refusal.detail], ['refused', 'program-refused', `create code ${FLASHPOINT_BATTLE_ERROR__INVALID_DEADLINE}`]);
    assert.equal(sims, 2);
    assert.ok(!stub.calls.includes('sendTransaction'));
    assert.equal(statSync(stateFile).mode & 0o777, 0o600);
    const st = JSON.parse(readFileSync(stateFile, 'utf8'));
    assert.deepEqual([st.schema, st.records.length, st.binding.role, st.binding.battle], ['fp065.battle-cli-state/v1', 0, 'keeper', battle]);
    assert.deepEqual(readdirSync(s.state).filter(f => f !== `keeper-${battle}-${s.pub}.json`), [], 'no lock, temp or stale file left');
    // Lamports sent to the battle PDA (System-owned, no data) are no battle: create goes on.
    rows.set(battle, { owner: '11111111111111111111111111111111', data: new Uint8Array(0) });
    sims = 1;
    assert.equal(one(await cliAsync(create(stub.url))).refusal.category, 'program-refused');
    // Another owner, or another battle at the id, is refused before anything is built.
    rows.set(battle, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(8) });
    assert.deepEqual(Object.values(one(await cliAsync(create(stub.url))).refusal), ['chain', 'battle account owner']);
    const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8')).battle.hex, 'hex')));
    rows.set(battle, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getBattleEncoder().encode(golden)) });
    assert.deepEqual(Object.values(one(await cliAsync(create(stub.url))).refusal), ['chain', 'another battle at this id']);
    // The battle this create would make, already there: 'exists', exit 0. Another rules hash at the
    // same id is another battle.
    const match = await loadMatch(readFileSync(join(LOCAL, 'fp065-localhost.json'), 'utf8'), readFileSync(join(LOCAL, 'fp065-localhost.births.json'), 'utf8'));
    const ours = { ...golden, matchId: Uint8Array.from(match.binding.matchId), rulesHash: new Uint8Array(32), entryAmount: 1_000_000n, minPlayers: 3,
      joinDeadline: 1_800_000_600n, windowSecs: match.binding.windowSecs, deltaSecs: match.binding.deltaSecs };
    rows.set(battle, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getBattleEncoder().encode(ours)) });
    const ex = await cliAsync(create(stub.url));
    assert.deepEqual([ex.code, one(ex).outcome], [0, 'exists']);
    rows.set(battle, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getBattleEncoder().encode({ ...ours, rulesHash: new Uint8Array(32).fill(1) })) });
    assert.deepEqual(Object.values(one(await cliAsync(create(stub.url))).refusal), ['chain', 'another battle at this id']);
    // A player command on that battle without an entry: refund refused 'no entry', exit 1.
    rows.set(battle, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getBattleEncoder().encode(ours)) });
    const refund = await cliAsync(['refund', '--rpc', stub.url, '--genesis', genesis, '--mint', MINT, '--keeper', s.pub, '--keypair', s.keyFile, '--state', s.state, '--battle-id', '7']);
    assert.equal(refund.code, 1);
    assert.deepEqual([one(refund).outcome, one(refund).refusal.detail], ['refused', 'no entry']);
    // An executable account at the PDA is no battle either.
    rows.set(battle, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getBattleEncoder().encode(ours)), executable: true });
    assert.deepEqual(Object.values(one(await cliAsync(create(stub.url))).refusal), ['chain', 'battle account owner']);
    rows.delete(battle);
    // A state file that is a symlink, or garbage, is refused: never followed, never overwritten.
    const validState = readFileSync(stateFile, 'utf8');
    rmSync(stateFile);
    const elsewhere = join(s.dir, 'elsewhere.json');
    writeFileSync(elsewhere, validState, { mode: 0o600 });
    symlinkSync(elsewhere, stateFile);
    // A link to a valid state is still refused at the read: a load that followed it would pass.
    assert.deepEqual(Object.values(one(await cliAsync(create(stub.url))).refusal), ['state', 'read']);
    assert.equal(readFileSync(elsewhere, 'utf8'), validState);
    rmSync(stateFile);
    writeFileSync(stateFile, 'not json', { mode: 0o600 });
    assert.equal(one(await cliAsync(create(stub.url))).refusal.category, 'state');
    assert.equal(readFileSync(stateFile, 'utf8'), 'not json');
  } finally {
    await stub.close();
    rmSync(s.dir, { recursive: true, force: true });
  }
});

test('cli_two_runs_racing_for_a_stale_lock_never_both_hold_it', async () => {
  // A smoke test only (the protocol itself is pinned step by step above): a lock left by a dead
  // process, two runs started at once against an RPC that accepts and never answers. Whoever takes
  // the lock holds it for the whole contest (it waits in its first RPC call until signalled); the
  // other refuses 'state' before any RPC. The test syncs on events, not on wall time: the loser's
  // exit and the holder's connection to the RPC, then two SIGINTs end the holder ('stopped').
  const hold: import('node:net').Socket[] = [];
  const srv = createServer(sock => { hold.push(sock); });
  await new Promise<void>(r => srv.listen(0, '127.0.0.1', r));
  const rpc = `http://127.0.0.1:${(srv.address() as AddressInfo).port}`;
  const start = (s: ReturnType<typeof scratch>) => {
    const p = spawn(process.execPath, [CLI, ...playerArgs(s, rpc)], { env: { PATH: process.env.PATH ?? '' } });
    const r = { p, stdout: '', stderr: '', code: undefined as number | null | undefined };
    p.stdout.on('data', (d: Buffer) => { r.stdout += d.toString('utf8'); });
    p.stderr.on('data', (d: Buffer) => { r.stderr += d.toString('utf8'); });
    p.on('close', code => { r.code = code; });
    return r;
  };
  const until = async (what: string, ok: () => boolean) => {
    const t0 = Date.now();
    while (!ok()) {
      if (Date.now() - t0 > 60_000) throw new Error(`timed out waiting for ${what}`);
      await new Promise(r => setTimeout(r, 20));
    }
  };
  try {
    for (let i = 0; i < 8; i++) {
      const s = scratch();
      try {
        const [battle] = await findBattlePda(7n);
        const lock = join(s.state, `player-${battle}-${s.pub}.json.lock`);
        const dead = spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))'], { encoding: 'utf8' }).stdout;
        writeFileSync(lock, `${dead} stale`, { mode: 0o600 });
        const before = hold.length;
        const runs = [start(s), start(s)];
        // One run exits with an early refusal; the other reached the RPC (it holds the lock).
        await until('the loser and the holder', () => runs.filter(r => r.code !== undefined).length === 1 && hold.length > before);
        const loser = runs.find(r => r.code !== undefined)!, holder = runs.find(r => r.code === undefined)!;
        assert.equal(loser.code, 1);
        assert.ok(['held by a live process', 'taken over meanwhile'].map(d => `battle refused: state: ${d}\n`).includes(loser.stderr), loser.stderr + loser.stdout);
        assert.equal(loser.stdout, '');
        holder.p.kill('SIGINT');
        await new Promise(r => setTimeout(r, 100));
        holder.p.kill('SIGINT');
        await until('the holder to stop', () => holder.code !== undefined);
        assert.deepEqual([holder.code, JSON.parse(holder.stdout).outcome, holder.stderr], [1, 'stopped', '']);
      } finally {
        rmSync(s.dir, { recursive: true, force: true });
      }
    }
  } finally {
    for (const x of hold) x.destroy();
    await new Promise<void>(r => srv.close(() => r()));
  }
});

/** The store's test seams (tools/battle/store.mjs; the CLI passes none). */
type StoreHooks = {
  identity?: string; beforeTakeover?: () => void; afterExists?: () => void; beforeRetake?: () => void;
  beforeCleanup?: (leftovers: string[]) => void; beforeRename?: () => void; renamed?: () => void; afterRename?: () => void;
};

test('cli_state_store_takes_over_only_a_surely_dead_lock_and_stops_saving_once_it_lost_it', async () => {
  // The lock protocol of tools/battle/store.mjs, step by step (two processes cannot be made to
  // interleave on purpose; the race test below is only a smoke test).
  type Store = { save(t: string): Promise<void>; load(): Promise<string | null>; release(): void };
  const { fileStore, lockIdentity } = await import(pathToFileURL(join(repoRoot(), 'tools/battle/store.mjs')).href) as {
    fileStore: (dir: string, name: string, hooks?: StoreHooks) => Store;
    lockIdentity: () => string;
  };
  const dir = mkdtempSync(join(tmpdir(), 'fp065-store-'));
  chmodSync(dir, 0o700);
  const live = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 60000)']);
  const dead = spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))'], { encoding: 'utf8' }).stdout;
  const me = lockIdentity(), boot = me.split('/')[0]!;
  const name = 'player-x.json', file = join(dir, name), lock = `${file}.lock`;
  const refused = (detail?: string) => (e: unknown) => e instanceof RunnerRefusal && e.category === 'state' && (detail === undefined || e.detail === detail);
  try {
    // Held, each with its detail: a live pid of this pid namespace (with or without an identity), a
    // pid this user may not signal (init: EPERM), a lock of another pid namespace of this boot (our
    // own pid there too: it is not ours), and (where this side has a boot id) a lock without one.
    // Never touched.
    const held: [string, string][] = [
      [`${live.pid} n ${me}`, 'held by a live process'], [`${live.pid} n`, 'held by a live process'], ['1 n', 'holder not signalable'],
      [`${dead} n ${boot}/pid:[1]`, boot === 'none' ? 'unknown boot' : 'another pid namespace'],
      [`${process.pid} n ${boot}/pid:[1]`, boot === 'none' ? 'unknown boot' : 'another pid namespace'],
      ...(boot !== 'none' ? [[`${dead} n none/none`, 'unknown boot'], [`${dead} n none/${me.split('/')[1]}`, 'unknown boot']] as [string, string][] : []),
      ...(boot === 'none' ? [[`${live.pid} n another-boot/pid:[1]`, 'unknown boot']] as [string, string][] : []),
    ];
    for (const [text, detail] of held) {
      writeFileSync(lock, text, { mode: 0o600 });
      assert.throws(() => fileStore(dir, name), refused(detail), text);
      assert.equal(readFileSync(lock, 'utf8'), text);
    }
    // Stale: a dead pid, our own pid, another boot (both boot ids known; even with a live pid), an
    // empty or malformed line, a pid no kernel hands out (above 2^31 - 1). Taken over; leftover temp
    // and stale-aside files of this state are removed.
    const stale = [`${dead} n ${me}`, `${process.pid} n ${me}`, '', 'garbage', `2147483648 n ${me}`, `4294967295 n ${me}`, `99999999999 n ${me}`,
      ...(boot !== 'none' ? [`${live.pid} n another-boot/pid:[1]`] : [])];
    for (const text of stale) {
      writeFileSync(lock, text, { mode: 0o600 });
      writeFileSync(`${file}.tmp-deadbeef`, 'x', { mode: 0o600 });
      writeFileSync(`${lock}.stale-00ff`, 'y', { mode: 0o600 });
      const st = fileStore(dir, name);
      assert.deepEqual(readdirSync(dir), [`${name}.lock`], text);
      assert.notEqual(readFileSync(lock, 'utf8'), text);
      st.release();
      assert.deepEqual(readdirSync(dir), [], 'release removes our own lock');
    }
    // A stale lock rewritten in place by a fresh holder (same inode, another line) just before the
    // takeover: neither taken nor put back.
    writeFileSync(lock, `${dead} n ${me}`, { mode: 0o600 });
    assert.throws(() => fileStore(dir, name, { beforeTakeover: () => writeFileSync(lock, `${live.pid} fresh ${me}`) }), refused('taken over meanwhile'));
    assert.deepEqual(readdirSync(dir), []);
    // Two takers interleaved: B takes the stale lock inside A's takeover. A refuses and removes what
    // it renamed away; B then fails closed at its next save. Never two holders.
    writeFileSync(lock, `${dead} n ${me}`, { mode: 0o600 });
    const taker: { b: Store | null } = { b: null };
    assert.throws(() => fileStore(dir, name, { beforeTakeover: () => { taker.b = fileStore(dir, name); } }), refused('taken over meanwhile'));
    assert.ok(taker.b);
    await assert.rejects(taker.b.save('b'), refused('lock lost'));
    assert.deepEqual(readdirSync(dir), []);
    // A store whose lock was taken over refuses to save, before the write and after it.
    const st = fileStore(dir, name);
    await st.save('zero');
    const ino = statSync(file).ino;
    await st.save('one');
    assert.notEqual(statSync(file).ino, ino, 'a save replaces the file (temp and rename), never writes it in place');
    assert.equal(await st.load(), 'one');
    writeFileSync(lock, `${live.pid} other ${me}`, { mode: 0o600 });
    await assert.rejects(st.save('two'), refused('lock lost'));
    assert.equal(readFileSync(file, 'utf8'), 'one', 'nothing written after the lock was lost');
    st.release();
    assert.equal(readFileSync(lock, 'utf8'), `${live.pid} other ${me}`, 'release leaves another lock alone');
    rmSync(lock);
    const st2 = fileStore(dir, name, { afterRename: () => writeFileSync(lock, `${live.pid} thief ${me}`, { mode: 0o600 }) });
    await assert.rejects(st2.save('three'), refused('lock lost'));
    assert.deepEqual(readdirSync(dir).sort(), [name, `${name}.lock`]);
    rmSync(lock);
    // Another writer renames its state over ours while we write (it took the lock over and gave it
    // back, or lost it and wrote on): the save refuses before its rename, and their bytes stay.
    const other = (text: string) => { const t = `${file}.other`; writeFileSync(t, text, { mode: 0o600 }); renameSync(t, file); };
    let st3: Store;
    st3 = fileStore(dir, name, { beforeRename: () => other('theirs') });
    assert.equal(await st3.load(), 'three');
    await assert.rejects(st3.save('mine'), refused('lock lost'));
    assert.equal(readFileSync(file, 'utf8'), 'theirs', "the other writer's bytes are untouched");
    assert.deepEqual(readdirSync(dir).sort(), [name, `${name}.lock`], 'our temp file is removed');
    st3.release();
    // The same inode number and size handed out again (the freed inode reused by a writer that saved
    // twice): the change time still tells the files apart.
    let swaps = 0;
    // (A wait past the file system's coarse timestamp tick first.)
    st3 = fileStore(dir, name, { beforeRename: () => { if (swaps++ === 0) { const t0 = Date.now(); while (Date.now() - t0 < 30) { /* tick */ } const ino = statSync(file).ino; writeFileSync(file, 'th3irs'); assert.equal(statSync(file).ino, ino); } } });
    assert.equal(await st3.load(), 'theirs');
    await assert.rejects(st3.save('x'), refused('lock lost'));
    assert.equal(readFileSync(file, 'utf8'), 'th3irs');
    st3.release();
    // A state absent at load that another writer creates meanwhile: refused too. Our own saves in a
    // row (each a rename, which moves the change time) never trip the check.
    rmSync(file);
    st3 = fileStore(dir, name, { beforeRename: () => { if (swaps++ === 1) other('created'); } });
    assert.equal(await st3.load(), null);
    await assert.rejects(st3.save('a'), refused('lock lost'));
    st3.release();
    rmSync(file);
    st3 = fileStore(dir, name);
    assert.equal(await st3.load(), null);
    for (const t of ['a', 'b', 'c', 'd']) await st3.save(t);
    assert.equal(await st3.load(), 'd');
    await st3.save('e');
    assert.equal(readFileSync(file, 'utf8'), 'e');
    st3.release();
  } finally {
    live.kill('SIGKILL');
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cli_state_store_races_its_own_seams_pin', async () => {
  // Review 4c-1: the races between two CLIs, each driven through a test seam of the store.
  const { fileStore } = await import(pathToFileURL(join(repoRoot(), 'tools/battle/store.mjs')).href) as {
    fileStore: (dir: string, name: string, hooks?: StoreHooks) => { save(t: string): Promise<void>; load(): Promise<string | null>; release(): void };
  };
  const dir = mkdtempSync(join(tmpdir(), 'fp065-store-'));
  chmodSync(dir, 0o700);
  const live = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 60000)']);
  const dead = spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))'], { encoding: 'utf8' }).stdout;
  const name = 'player-x.json', file = join(dir, name), lock = `${file}.lock`;
  const refused = (detail: string) => (e: unknown) => e instanceof RunnerRefusal && e.category === 'state' && e.detail === detail;
  try {
    // A2 on any platform: a side without a boot id (macOS: none/none) cannot judge a lock that has
    // one, whatever its pid: held 'unknown boot', never taken over.
    for (const text of [`${live.pid} n 1b2c-boot/pid:[4026531836]`, `${dead} n 1b2c-boot/pid:[4026531836]`]) {
      writeFileSync(lock, text, { mode: 0o600 });
      assert.throws(() => fileStore(dir, name, { identity: 'none/none' }), refused('unknown boot'), text);
      assert.equal(readFileSync(lock, 'utf8'), text);
    }
    rmSync(lock);
    // The cleanup after taking the lock goes on past an entry another process removed first: a
    // pending temp of a stalled former holder is still disarmed (its rename can then not land).
    writeFileSync(lock, `${dead} n none/none`, { mode: 0o600 });
    for (const f of [`${name}.lock.stale-0001`, `${name}.tmp-0002`, `${name}.tmp-0003`]) writeFileSync(join(dir, f), 'x', { mode: 0o600 });
    const st = fileStore(dir, name, { identity: 'none/none', beforeCleanup: leftovers => { assert.equal(leftovers.length, 3); rmSync(join(dir, leftovers[0]!)); } });
    assert.deepEqual(readdirSync(dir), [`${name}.lock`], 'every leftover removed');
    st.release();
    // D11: the identity of our save is our own inode's (through our descriptor), not whatever the
    // path names after the rename: a file renamed over ours right then is another writer's, and
    // the next save refuses instead of renaming over it.
    const s2 = fileStore(dir, name, { renamed: () => { const t = `${file}.third`; writeFileSync(t, 'third', { mode: 0o600 }); renameSync(t, file); } });
    await s2.load();
    await s2.save('mine');
    assert.equal(readFileSync(file, 'utf8'), 'third');
    s2.release();
    rmSync(file);
    const s3 = fileStore(dir, name, { renamed: (() => { let n = 0; return () => { if (n++ === 0) { const t = `${file}.third`; writeFileSync(t, 'third', { mode: 0o600 }); renameSync(t, file); } }; })() });
    await s3.load();
    await s3.save('mine');
    await assert.rejects(s3.save('again'), refused('lock lost'));
    assert.equal(readFileSync(file, 'utf8'), 'third', "the other writer's bytes survive");
    s3.release();
    rmSync(file);
    // A lock that vanishes between our failed take and our read of it (its holder exiting): the
    // take is retried once and succeeds; if another process took the lock in between, the run
    // refuses 'taken over meanwhile', never 'lock unreadable'.
    writeFileSync(lock, `${live.pid} n none/none`, { mode: 0o600 });
    const s4 = fileStore(dir, name, { identity: 'none/none', afterExists: () => rmSync(lock) });
    assert.ok(readFileSync(lock, 'utf8').startsWith(`${process.pid} `), 'ours after the retry');
    s4.release();
    writeFileSync(lock, `${live.pid} n none/none`, { mode: 0o600 });
    assert.throws(() => fileStore(dir, name, { identity: 'none/none', afterExists: () => rmSync(lock), beforeRetake: () => writeFileSync(lock, `${live.pid} other none/none`, { mode: 0o600 }) }), refused('taken over meanwhile'));
    assert.equal(readFileSync(lock, 'utf8'), `${live.pid} other none/none`);
    rmSync(lock);
    // A lock that exists but cannot be read stays 'lock unreadable'.
    mkdirSync(lock);
    assert.throws(() => fileStore(dir, name), refused('lock unreadable'));
  } finally {
    live.kill('SIGKILL');
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cli_second_signal_prints_one_stopped_line_and_exits_at_once', async () => {
  // An RPC that accepts and never answers: the genesis call hangs. The first SIGINT only asks to
  // stop at the next step; the second prints one JSON line 'stopped', exits 1 and leaves no lock.
  const hold: import('node:net').Socket[] = [];
  const srv = createServer(sock => { hold.push(sock); });
  await new Promise<void>(r => srv.listen(0, '127.0.0.1', r));
  const s = scratch();
  try {
    const rpc = `http://127.0.0.1:${(srv.address() as AddressInfo).port}`;
    const p = spawn(process.execPath, [CLI, ...playerArgs(s, rpc)], { env: { PATH: process.env.PATH ?? '' } });
    let stdout = '';
    p.stdout.on('data', (d: Buffer) => { stdout += d.toString('utf8'); });
    let stderr = '';
    p.stderr.on('data', (d: Buffer) => { stderr += d.toString('utf8'); });
    let closed = false;
    const done = new Promise<number | null>(r => p.on('close', code => { closed = true; r(code); }));
    // Wait until the CLI is inside the genesis call; fail (not hang) if it exits or takes 20 s.
    await new Promise<void>((r, j) => {
      const t0 = Date.now();
      const t = setInterval(() => {
        if (hold.length > 0) { clearInterval(t); r(); }
        else if (closed || Date.now() - t0 > 20_000) { clearInterval(t); j(new Error(`the CLI never reached the RPC: ${stdout}${stderr}`)); }
      }, 20);
    });
    const t0 = Date.now();
    p.kill('SIGINT');
    await new Promise(r => setTimeout(r, 200));
    p.kill('SIGINT');
    const code = await done;
    assert.ok(Date.now() - t0 < 5_000, `took ${Date.now() - t0} ms`);
    assert.equal(code, 1);
    const out = JSON.parse(stdout);
    assert.equal(stdout.trim().split('\n').length, 1);
    // Before the state opened, and no state file: nothing was ever signed (review 4d-1 #1).
    assert.deepEqual([out.command, out.outcome, out.signal, out.in_flight], ['join', 'stopped', 'SIGINT', false]);
    assert.deepEqual(readdirSync(s.state).filter(f => f.endsWith('.lock')), []);
  } finally {
    for (const x of hold) x.destroy();
    await new Promise<void>(r => srv.close(() => r()));
    rmSync(s.dir, { recursive: true, force: true });
  }
});

test('cli_create_with_other_parameters_while_one_is_in_flight_is_refused', async () => {
  // A create whose send is never accepted stays in flight (bounded run: 'stopped', in_flight). A
  // rerun with another entry amount must not resend those bytes as its own: refused 'state'. The
  // same parameters resend them. A player bounded to 1 s on a battle no node shows stops in time.
  const s = scratch();
  const genesis = key(7);
  const [config, bump] = await findConfigPda();
  const MINT = key(4);
  const rows = new Map<string, Row>([
    [config, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getConfigEncoder().encode({ admin: key(3) as Address, keeper: s.pub as Address, treasury: key(5) as Address, mint: MINT as Address, bump })) }],
    [MINT, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getMintCodec().encode({ mintAuthority: none(), supply: 0n, decimals: 6, isInitialized: true, freezeAuthority: none() })) }],
  ]);
  const stub = await stubRpc({ genesis, rows, simulate: () => null });
  const create = (amount: string) => ['create', '--rpc', stub.url, '--genesis', genesis, '--mint', MINT, '--keypair', s.keyFile, '--state', s.state, '--battle-id', '7',
    '--journal', join(LOCAL, 'fp065-localhost.json'), '--births', join(LOCAL, 'fp065-localhost.births.json'),
    '--entry-amount', amount, '--min-players', '3', '--join-deadline', '1800000600', '--rules-hash', '0'.repeat(64), '--max-wall-s', '2'];
  try {
    const first = await cliAsync(create('1000000'));
    assert.equal(first.code, 1);
    assert.deepEqual([JSON.parse(first.stdout).outcome, JSON.parse(first.stdout).in_flight], ['stopped', true]);
    const sends = stub.calls.filter(c => c === 'sendTransaction').length;
    assert.ok(sends >= 1);
    const other = await cliAsync(create('2000000'));
    assert.equal(other.code, 1);
    assert.deepEqual(Object.values(JSON.parse(other.stdout).refusal), ['state', 'another create in flight with other parameters']);
    assert.equal(stub.calls.filter(c => c === 'sendTransaction').length, sends, 'nothing sent under the other parameters');
    const same = await cliAsync(create('1000000'));
    assert.deepEqual([JSON.parse(same.stdout).outcome, JSON.parse(same.stdout).in_flight], ['stopped', true]);
    assert.ok(stub.calls.filter(c => c === 'sendTransaction').length > sends, 'the same parameters resend it');
    // Stopped in admission (a closed port), before this run opened its state: the line still says
    // that the state's create can land, read from the state file as the lock found it (review 4d-1
    // #1). Under another genesis the state is not this command's: no `in_flight` (a rerun refuses
    // `state`).
    const closed = `http://127.0.0.1:${await closedPort()}`;
    const early = await cliAsync(create('1000000').map(a => a === stub.url ? closed : a));
    assert.deepEqual([early.code, JSON.parse(early.stdout).outcome, JSON.parse(early.stdout).in_flight], [1, 'stopped', true]);
    const foreign = await cliAsync(create('1000000').map(a => a === stub.url ? closed : a === genesis ? key(8) : a));
    assert.deepEqual([foreign.code, JSON.parse(foreign.stdout).outcome, Object.hasOwn(JSON.parse(foreign.stdout), 'in_flight')], [1, 'stopped', false]);
    const t0 = Date.now();
    const p = await cliAsync(['join', '--rpc', stub.url, '--genesis', genesis, '--mint', MINT, '--keeper', s.pub, '--keypair', s.keyFile, '--state', s.state, '--battle-id', '7', '--tickets', '1', '--max-wall-s', '1']);
    assert.deepEqual([p.code, JSON.parse(p.stdout).outcome], [1, 'stopped']);
    assert.ok(Date.now() - t0 < 20_000, `took ${Date.now() - t0} ms`);
  } finally {
    await stub.close();
    rmSync(s.dir, { recursive: true, force: true });
  }
});

test('cli_admin_commands_and_cancel_reach_admission_and_the_chain_against_a_stub_rpc', async () => {
  const s = scratch();
  const genesis = key(7);
  const [config, bump] = await findConfigPda();
  const [battle] = await findBattlePda(7n);
  const [vault] = await findVaultPda({ battle });
  const MINT = key(4);
  const configRow = (admin: string) => ({ owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getConfigEncoder().encode({ admin: admin as Address, keeper: s.pub as Address, treasury: key(5) as Address, mint: MINT as Address, bump })) });
  const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8')).battle.hex, 'hex')));
  const rows = new Map<string, Row>([
    [config, configRow(key(3))],
    [MINT, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getMintCodec().encode({ mintAuthority: none(), supply: 0n, decimals: 6, isInitialized: true, freezeAuthority: none() })) }],
    [battle, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getBattleEncoder().encode({ ...golden, state: 1, feeWithdrawn: 0, mint: MINT as Address, vault })) }],
  ]);
  const stub = await stubRpc({ genesis, rows, simulate: () => ({ InstructionError: [0, { Custom: 6036 }] }) });
  const lb = ['--rpc', stub.url, '--genesis', genesis, '--mint', MINT, '--keypair', s.keyFile, '--state', s.state];
  const one = (r: { code: number | null; stdout: string; stderr: string }) => {
    assert.equal(r.stdout.trim().split('\n').length, 1, r.stdout + r.stderr);
    assert.ok(!r.stdout.includes(s.dir), 'no path in the output');
    return JSON.parse(r.stdout);
  };
  const other = scratch();
  try {
    // init-config: the stub has no Program account; admission refuses before any state is opened.
    const init = await cliAsync(['init-config', ...lb, '--upgrade-authority-keypair', other.keyFile, '--admin', s.pub, '--keeper', key(1)]);
    assert.deepEqual([init.code, one(init).outcome, one(init).refusal.category, one(init).refusal.detail], [1, 'refused', 'admission', 'program account']);
    assert.ok(!readdirSync(s.state).some(f => f.startsWith('config-')), 'no config state file');
    // A deployment of the pinned size and authority (the co-signer's) but other ELF bytes: the
    // 408 KB ProgramData row comes through the lossless transport, then the hash refuses it.
    const [programData] = await findBattleProgramDataPda();
    const programRow = new Uint8Array(36); programRow[0] = 2; programRow.set(getAddressEncoder().encode(programData), 4);
    const pdRow = new Uint8Array(45 + BATTLE_ELF.bytes); pdRow[0] = 3; pdRow[12] = 1; pdRow.set(getAddressEncoder().encode(other.pub as Address), 13);
    pdRow.set([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1], 45);
    rows.set(FLASHPOINT_BATTLE_PROGRAM_ADDRESS, { owner: LOADER_V3, data: programRow, executable: true });
    rows.set(programData, { owner: LOADER_V3, data: pdRow });
    const elf = await cliAsync(['init-config', ...lb, '--upgrade-authority-keypair', other.keyFile, '--admin', s.pub, '--keeper', key(1)]);
    assert.deepEqual([elf.code, ...Object.values(one(elf).refusal)], [1, 'admission', 'elf hash']);
    const wrongUa = await cliAsync(['init-config', ...lb, '--upgrade-authority-keypair', s.keyFile, '--admin', s.pub, '--keeper', key(1)]);
    assert.equal(wrongUa.stderr, 'battle refused: keypair: duplicate\n', 'the admin key as the co-signer');
    rows.delete(FLASHPOINT_BATTLE_PROGRAM_ADDRESS); rows.delete(programData);
    // `--upgrade-authority none` on a non-init command is a pin: the program is admitted (here:
    // refused, the stub has none), never skipped.
    const none = await cliAsync(['set-config', ...lb, '--new-admin', s.pub, '--new-keeper', key(1), '--upgrade-authority', 'none']);
    assert.deepEqual(Object.values(one(none).refusal), ['admission', 'program account']);
    // set-config without a pin on loopback: the Config's admin is another key: refused 'not the admin'.
    const notAdmin = await cliAsync(['set-config', ...lb, '--new-admin', s.pub, '--new-keeper', key(1)]);
    assert.deepEqual([notAdmin.code, one(notAdmin).outcome, ...Object.values(one(notAdmin).refusal), one(notAdmin).config], [1, 'refused', 'chain', 'not the admin', config]);
    // cancel by the keeper: its own state file; the simulation's refusal signs nothing.
    const c = await cliAsync(['cancel', ...lb, '--battle-id', '7', '--keeper', s.pub, '--reason', 'match-cancelled']);
    assert.deepEqual([c.code, one(c).outcome, ...Object.values(one(c).refusal), one(c).code, one(c).battle], [1, 'refused', 'program-refused', 'cancel code 6036', 6036, battle]);
    // withdraw-fee by the admin of a battle not final: refused 'not final'.
    rows.set(config, configRow(s.pub));
    const w = await cliAsync(['withdraw-fee', ...lb, '--battle-id', '7']);
    assert.deepEqual([w.code, one(w).outcome, ...Object.values(one(w).refusal), one(w).battle], [1, 'refused', 'chain', 'not final', battle]);
    assert.ok(!stub.calls.includes('sendTransaction'));
    assert.deepEqual(readdirSync(s.state).sort(), [`cancel-${battle}-${s.pub}.json`, `config-${config}-${s.pub}.json`, `fee-${battle}-${s.pub}.json`].sort());
    const st = JSON.parse(readFileSync(join(s.state, `config-${config}-${s.pub}.json`), 'utf8'));
    assert.deepEqual([st.binding.role, st.binding.battle, st.records.length], ['config', config, 0]);
  } finally {
    await stub.close();
    rmSync(s.dir, { recursive: true, force: true });
    rmSync(other.dir, { recursive: true, force: true });
  }
});

test('cli_create_bounded_while_reads_fail_after_its_send_stops_in_flight', async () => {
  // 4a #8: the deadline reaches the read retries after a send; the line says what is in flight.
  const s = scratch();
  const genesis = key(7);
  const [config, bump] = await findConfigPda();
  const MINT = key(4);
  const rows = new Map<string, Row>([
    [config, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getConfigEncoder().encode({ admin: key(3) as Address, keeper: s.pub as Address, treasury: key(5) as Address, mint: MINT as Address, bump })) }],
    [MINT, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getMintCodec().encode({ mintAuthority: none(), supply: 0n, decimals: 6, isInitialized: true, freezeAuthority: none() })) }],
  ]);
  const stub = await stubRpc({ genesis, rows, simulate: () => null, readsFailAfterSend: true });
  try {
    const t0 = Date.now();
    const r = await cliAsync(['create', '--rpc', stub.url, '--genesis', genesis, '--mint', MINT, '--keypair', s.keyFile, '--state', s.state, '--battle-id', '7',
      '--journal', join(LOCAL, 'fp065-localhost.json'), '--births', join(LOCAL, 'fp065-localhost.births.json'),
      '--entry-amount', '1000000', '--min-players', '3', '--join-deadline', '1800000600', '--rules-hash', '0'.repeat(64), '--max-wall-s', '2']);
    assert.ok(Date.now() - t0 < 10_000, `took ${Date.now() - t0} ms`);
    const out = JSON.parse(r.stdout);
    assert.deepEqual([r.code, out.outcome, out.in_flight], [1, 'stopped', true]);
    assert.ok(stub.calls.includes('sendTransaction'));
  } finally {
    await stub.close();
    rmSync(s.dir, { recursive: true, force: true });
  }
});

test('cli_in_flight_before_the_state_opens_reads_the_state_file_as_the_lock_found_it', async () => {
  // Review 4d-1 #1: a `stopped` line printed before the state opens (a stop in admission, a second
  // signal) says `in_flight` too: from the state file as the lock found it, under the binding
  // admission pins (the Battle program, the endpoint's genesis). No file: false. A state the command
  // would refuse to open (another cluster, a damaged file): none. `run` never says it.
  const s = scratch();
  try {
    const joinArgs = parseCliArgs(playerArgs(s));
    const [battle] = await findBattlePda(7n);
    const binding = commandBinding(joinArgs, battle, s.pub, null);
    assert.deepEqual(binding, {
      role: 'player', program: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, genesis: key(7), battle, signer: s.pub, journal_sha256: null, births_sha256: null,
    });
    assert.equal(inFlightAtLock(joinArgs, binding, null), false, 'no state file: nothing signed');
    let text: string | null = null;
    await RunnerState.open({ load: async () => text, save: async t => { text = t; } }, binding);
    assert.equal(inFlightAtLock(joinArgs, binding, text), false, 'a state with no attempt');
    assert.equal(inFlightAtLock(joinArgs, { ...binding, genesis: key(8) }, text), undefined, 'a state of another cluster');
    assert.equal(inFlightAtLock(joinArgs, binding, '{'), undefined, 'a damaged state');
    const run = parseCliArgs(['run', '--rpc', 'http://127.0.0.1:1', '--genesis', key(7), '--mint', key(4), '--keypair', s.keyFile, '--state', s.state, '--battle-id', '7',
      '--journal', join(LOCAL, 'fp065-localhost.json'), '--births', join(LOCAL, 'fp065-localhost.births.json')]);
    const match = { journalSha256: 'a'.repeat(64), birthsSha256: 'b'.repeat(64) };
    assert.deepEqual([commandBinding(run, battle, s.pub, match).role, commandBinding(run, battle, s.pub, match).journal_sha256], ['keeper', 'a'.repeat(64)]);
    assert.equal(inFlightAtLock(run, commandBinding(run, battle, s.pub, match), null), undefined, '`run` reports no in_flight');
  } finally {
    rmSync(s.dir, { recursive: true, force: true });
  }
});

// ----- step 4d-4: the operator's own devnet RPC (BATTLE_DEVNET_RPC_URL, a secret) -----

/** A fake API key in a fake URL: no real key anywhere; no output may ever hold either. */
const FAKE_KEY = 'fp065FakeApiKeyNotReal0123';
const ENV_URL = `https://devnet.rpc-provider.test/?api-key=${FAKE_KEY}`;
const clockB64 = () => { const c = Buffer.alloc(40); c.writeBigInt64LE(1_800_000_000n, 32); return c.toString('base64'); };
/** The child CLI's global fetch, as a module given to `--import` (no test reaches a network): a
 * devnet node with no Battle program (admission refuses `admission`), or another genesis
 * (`genesis`), or a fetch that throws an error naming the URL it was given (`throw`). It logs one
 * line per call, `ok` when the URL is FP065_STUB_URL, else `other`: never the URL itself. */
const STUB = `import { appendFileSync } from 'node:fs';
globalThis.fetch = async (url, init) => {
  const mode = process.env.FP065_STUB_MODE;
  appendFileSync(process.env.FP065_STUB_LOG, (String(url) === process.env.FP065_STUB_URL ? 'ok' : 'other') + '\\n');
  if (mode === 'throw') throw new TypeError('fetch failed: ' + String(url));
  const body = JSON.parse(String(init.body));
  const clock = { data: ['${clockB64()}', 'base64'], executable: false, lamports: 1, owner: 'Sysvar1111111111111111111111111111111111111', rentEpoch: 0, space: 40 };
  const result = body.method === 'getGenesisHash' ? (mode === 'genesis' ? '${MAINNET_BETA_GENESIS_HASH}' : '${BATTLE_DEVNET.genesisHash}')
    : body.method === 'getEpochInfo' ? { absoluteSlot: 500, blockHeight: 490, epoch: 0, slotIndex: 0, slotsInEpoch: 432000, transactionCount: null }
    : body.method === 'getMultipleAccounts' ? { context: { slot: 501 }, value: [...Array(body.params[0].length - 1).fill(null), clock] } : null;
  return new Response(JSON.stringify({ jsonrpc: '2.0', id: body.id, result }), { status: 200, headers: { 'content-type': 'application/json' } });
};`;

test('cli_devnet_rpc_from_the_environment_is_checked_used_and_never_printed', () => {
  // Step 4d-4 (operator, 2026-11-20): on devnet the CLI uses BATTLE_DEVNET_RPC_URL when
  // it is set and non-empty, else the public URL; a bad one is refused before any network call; the
  // JSON line says which kind (`rpc`), never the URL; loopback ignores the variable. Every output
  // (stdout, the progress events on stderr, every file the CLI leaves) is free of the URL and key.
  // Step 4d-5: with `--progress` the first event on devnet names the kind too, before any network
  // call (`run` shows it long before the match); none on loopback, nothing without `--progress`.
  const s = scratch();
  const log = join(s.dir, 'stub.log');
  const run = (args: string[], env: Record<string, string>, stub: string | null = null) => {
    rmSync(log, { force: true });
    const r = spawnSync(process.execPath, [...(stub ? ['--import', `data:text/javascript,${encodeURIComponent(STUB)}`] : []), CLI, ...args], {
      encoding: 'utf8', timeout: 60_000, env: { PATH: process.env.PATH ?? '', ...env, ...(stub ? { FP065_STUB_MODE: stub, FP065_STUB_LOG: log } : {}) },
    });
    const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap(d => d.isDirectory() ? files(join(dir, d.name)) : [join(dir, d.name)]);
    const outputs = [r.stdout, r.stderr, ...files(s.dir).filter(f => f !== s.keyFile).map(f => readFileSync(f, 'utf8'))].join('\n');
    assert.ok(!outputs.includes(FAKE_KEY) && !outputs.includes('rpc-provider.test'), `the URL leaked: ${args[0]} ${stub}`);
    let calls: string[] = [];
    try { calls = readFileSync(log, 'utf8').trim().split('\n').filter(Boolean); } catch { /* no call */ }
    return { code: r.status, stdout: r.stdout, stderr: r.stderr, json: r.stdout ? JSON.parse(r.stdout) as Record<string, unknown> & { refusal?: { category: string } } : null, calls };
  };
  const firstEvent = (stderr: string) => JSON.parse(stderr.split('\n')[0] || 'null') as unknown;
  const dv = ['join', '--cluster', 'devnet', '--upgrade-authority', key(70), '--keypair', s.keyFile, '--mint', key(4), '--state', s.state, '--battle-id', '7', '--keeper', key(1), '--tickets', '1', '--progress', '--max-wall-s', '20'];
  try {
    // Set: every call goes to it; the line says "rpc":"env"; the cluster is still pinned by its
    // genesis and the program by its key (no program here: `admission`; another genesis: `genesis`).
    const env = { BATTLE_DEVNET_RPC_URL: ENV_URL, FP065_STUB_URL: ENV_URL };
    const a = run(dv, env, 'admission');
    assert.deepEqual([a.code, a.json?.rpc, a.json?.outcome, a.json?.refusal?.category], [1, 'env', 'refused', 'admission']);
    assert.ok(a.calls.length >= 2 && a.calls.every(c => c === 'ok'), a.calls.join(','));
    assert.deepEqual(firstEvent(a.stderr), { event: 'rpc', rpc: 'env' }, a.stderr);
    const q = run(dv.filter(x => x !== '--progress'), env, 'admission');
    assert.deepEqual([q.json?.rpc, q.json?.refusal?.category, q.stderr], ['env', 'admission', ''], 'no progress event without --progress');
    const g = run(dv, env, 'genesis');
    assert.deepEqual([g.code, g.json?.rpc, g.json?.refusal?.category], [1, 'env', 'genesis']);
    assert.deepEqual(firstEvent(g.stderr), { event: 'rpc', rpc: 'env' }, g.stderr);
    // A fetch error that names the URL: no output carries it (the run's line is a plain refusal or stop).
    const t = run(dv.map(x => x === '20' ? '3' : x), env, 'throw');
    assert.ok(t.code === 1 && t.json?.rpc === 'env' && ['refused', 'stopped'].includes(String(t.json?.outcome)), t.stdout);
    assert.deepEqual(firstEvent(t.stderr), { event: 'rpc', rpc: 'env' }, t.stderr);
    // Unset or empty: the public URL, "rpc":"public".
    for (const unset of [{}, { BATTLE_DEVNET_RPC_URL: '' }] as Record<string, string>[]) {
      const p = run(dv, { ...unset, FP065_STUB_URL: BATTLE_DEVNET.url }, 'admission');
      assert.deepEqual([p.json?.rpc, p.json?.refusal?.category], ['public', 'admission']);
      assert.deepEqual(firstEvent(p.stderr), { event: 'rpc', rpc: 'public' }, p.stderr);
      assert.ok(p.calls.length >= 2 && p.calls.every(c => c === 'ok'), p.calls.join(','));
    }
    // A bad URL: refused before any network call, one stderr line, nothing on stdout.
    for (const bad of [`http://devnet.rpc-provider.test/?api-key=${FAKE_KEY}`, `https://user:${FAKE_KEY}@devnet.rpc-provider.test/`, `https://devnet.rpc-provider.test/#${FAKE_KEY}`,
      `https://127.0.0.1/?api-key=${FAKE_KEY}`, `https://localhost/?api-key=${FAKE_KEY}`, `not a url ${FAKE_KEY}`]) {
      const b = run(dv, { BATTLE_DEVNET_RPC_URL: bad, FP065_STUB_URL: bad }, 'admission');
      assert.deepEqual([b.code, b.stdout, b.stderr, b.calls], [1, '', 'battle refused: rpc: devnet rpc url\n', []]);
    }
    // Loopback ignores the variable, even a bad one: no early refusal, no `rpc` field, no `rpc`
    // progress event (this bounded run stops in admission: nothing at all on stderr).
    const l = run(playerArgs(s, 'http://127.0.0.1:1', s.keyFile, [...BOUNDED, '--progress']), { BATTLE_DEVNET_RPC_URL: `http://bad.rpc-provider.test/?api-key=${FAKE_KEY}` });
    assert.ok(l.json !== null && !Object.hasOwn(l.json, 'rpc') && l.stderr === '', l.stdout + l.stderr);
    assert.deepEqual(readdirSync(s.state), [], 'no state file, no lock left');
  } finally {
    rmSync(s.dir, { recursive: true, force: true });
  }
});

// ----- step 4d-10: the operator's fallback devnet RPC (BATTLE_DEVNET_RPC_FALLBACK_URL, a secret) -----

const FB_KEY = 'fp065FallbackKeyNotReal4567';
const FB_URL = `https://devnet.rpc-fallback.test/?api_key=${FB_KEY}`;
/** The child CLI's global fetch for two endpoints, as a module given to `--import`: a devnet node
 * with no Battle program at FP065_STUB_PRIMARY and FP065_STUB_FALLBACK (or at the public URL). Mode
 * `primary-down` (`fallback-down`): every call to the first (the fallback) fails with an error
 * naming its URL; `fallback-genesis`: the fallback answers another genesis. One log line per call, `primary`, `fallback`, `public` or
 * `other` and the method: never a URL. */
const FB_STUB = `import { appendFileSync } from 'node:fs';
globalThis.fetch = async (url, init) => {
  const env = process.env, u = String(url), body = JSON.parse(String(init.body));
  const which = u === env.FP065_STUB_PRIMARY ? 'primary' : u === env.FP065_STUB_FALLBACK ? 'fallback' : u === '${BATTLE_DEVNET.url}' ? 'public' : 'other';
  appendFileSync(env.FP065_STUB_LOG, which + ' ' + body.method + '\\n');
  if (which === 'other' || (which === 'primary' && env.FP065_STUB_MODE === 'primary-down') || (which === 'fallback' && env.FP065_STUB_MODE === 'fallback-down')) throw new TypeError('fetch failed: ' + u, { cause: new Error('connect ECONNREFUSED ' + u) });
  const clock = { data: ['${clockB64()}', 'base64'], executable: false, lamports: 1, owner: 'Sysvar1111111111111111111111111111111111111', rentEpoch: 0, space: 40 };
  const result = body.method === 'getGenesisHash' ? (which === 'fallback' && env.FP065_STUB_MODE === 'fallback-genesis' ? '${MAINNET_BETA_GENESIS_HASH}' : '${BATTLE_DEVNET.genesisHash}')
    : body.method === 'getEpochInfo' ? { absoluteSlot: 500, blockHeight: 490, epoch: 0, slotIndex: 0, slotsInEpoch: 432000, transactionCount: null }
    : body.method === 'getMultipleAccounts' ? { context: { slot: 501 }, value: [...Array(body.params[0].length - 1).fill(null), clock] } : null;
  return new Response(JSON.stringify({ jsonrpc: '2.0', id: body.id, result }), { status: 200, headers: { 'content-type': 'application/json' } });
};`;

test('cli_devnet_fallback_rpc_takes_over_is_checked_and_never_printed', () => {
  // Step 4d-10 (operator, 2026-11-24: OrbitFlare as a fallback devnet RPC): with
  // BATTLE_DEVNET_RPC_FALLBACK_URL set, a call the first RPC fails goes to the fallback; the JSON
  // line adds `"rpc_fallback":true`, `rpc_fallback_ok` and `rpc_switches`; with `--progress` the
  // first event names the fallback, `rpc_check` events say each RPC's genesis check (a dead
  // fallback is visible at the start) and each move is an `rpc_switch` event. A fallback of another cluster is refused
  // (`genesis`, `fallback rpc`), a bad URL early (`devnet fallback rpc url`). Neither URL nor key is
  // in any output.
  const s = scratch();
  const log = join(s.dir, 'stub.log');
  const run = (env: Record<string, string>, mode: string) => {
    rmSync(log, { force: true });
    const r = spawnSync(process.execPath, ['--import', `data:text/javascript,${encodeURIComponent(FB_STUB)}`, CLI, 'join', '--cluster', 'devnet', '--upgrade-authority', key(70),
      '--keypair', s.keyFile, '--mint', key(4), '--state', s.state, '--battle-id', '7', '--keeper', key(1), '--tickets', '1', '--progress', '--max-wall-s', '20'], {
      encoding: 'utf8', timeout: 60_000, env: { PATH: process.env.PATH ?? '', FP065_STUB_PRIMARY: ENV_URL, FP065_STUB_FALLBACK: FB_URL, FP065_STUB_MODE: mode, FP065_STUB_LOG: log, ...env },
    });
    const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap(d => d.isDirectory() ? files(join(dir, d.name)) : [join(dir, d.name)]);
    const outputs = [r.stdout, r.stderr, ...files(s.dir).filter(f => f !== s.keyFile && f !== log).map(f => readFileSync(f, 'utf8'))].join('\n');
    for (const secret of [FAKE_KEY, FB_KEY, 'rpc-provider.test', 'rpc-fallback.test']) assert.ok(!outputs.includes(secret), `a URL leaked (${mode})`);
    let calls: string[] = [];
    try { calls = readFileSync(log, 'utf8').trim().split('\n').filter(Boolean); } catch { /* no call */ }
    const events = r.stderr.split('\n').filter(Boolean).map(l => { try { return JSON.parse(l) as Record<string, unknown>; } catch { return { line: l }; } });
    return { code: r.status, stdout: r.stdout, stderr: r.stderr, json: r.stdout ? JSON.parse(r.stdout) as Record<string, unknown> & { refusal?: { category: string; detail: string } } : null, calls, events };
  };
  const both = { BATTLE_DEVNET_RPC_URL: ENV_URL, BATTLE_DEVNET_RPC_FALLBACK_URL: FB_URL };
  try {
    // Both up: the first one serves everything after the genesis check of both; no switch.
    const a = run(both, 'ok');
    assert.deepEqual([a.code, a.json?.rpc, a.json?.rpc_fallback, a.json?.rpc_fallback_ok, a.json?.rpc_switches, a.json?.refusal?.category], [1, 'env', true, true, 0, 'admission'], a.stdout);
    assert.deepEqual(a.events[0], { event: 'rpc', rpc: 'env', fallback: true }, a.stderr);
    assert.deepEqual(a.events.filter(e => e.event === 'rpc_check').map(e => `${String(e.rpc)} ${String(e.ok)}`).sort(), ['fallback true', 'primary true'], a.stderr);
    assert.ok(!a.events.some(e => e.event === 'rpc_switch'), a.stderr);
    assert.deepEqual(a.calls.filter(c => c.startsWith('fallback')), ['fallback getGenesisHash'], a.calls.join(','));
    // The first one down: the fallback serves (one switch, in the line and as an event).
    const b = run(both, 'primary-down');
    assert.deepEqual([b.code, b.json?.rpc, b.json?.rpc_fallback, b.json?.rpc_fallback_ok, b.json?.rpc_switches, b.json?.refusal?.category], [1, 'env', true, true, 1, 'admission'], b.stdout);
    assert.deepEqual(b.events.filter(e => e.event === 'rpc_check' && e.rpc === 'primary'), [{ event: 'rpc_check', rpc: 'primary', ok: false }], 'one event for the failing primary, not one per retry');
    assert.deepEqual(b.events.filter(e => e.event === 'rpc_switch'), [{ event: 'rpc_switch', to: 'fallback' }], b.stderr);
    assert.ok(b.calls.includes('fallback getMultipleAccounts'), b.calls.join(','));
    // A dead fallback (a wrong key, an IP not on its list): the first one serves, and the start says
    // so: an `rpc_check` event with ok false and `"rpc_fallback_ok":false` in the line.
    const d = run(both, 'fallback-down');
    assert.deepEqual([d.json?.rpc_fallback, d.json?.rpc_fallback_ok, d.json?.rpc_switches, d.json?.refusal?.category], [true, false, 0, 'admission'], d.stdout);
    assert.deepEqual(d.events.filter(e => e.event === 'rpc_check' && e.rpc === 'fallback'), [{ event: 'rpc_check', rpc: 'fallback', ok: false }], d.stderr);
    // A fallback of another cluster: refused at admission, nothing signed.
    const g = run(both, 'fallback-genesis');
    assert.deepEqual([g.code, g.json?.outcome, g.json?.refusal?.category, g.json?.refusal?.detail], [1, 'refused', 'genesis', 'fallback rpc'], g.stdout);
    // Only the fallback: the public RPC first.
    const p = run({ BATTLE_DEVNET_RPC_FALLBACK_URL: FB_URL }, 'ok');
    assert.deepEqual([p.json?.rpc, p.json?.rpc_fallback, p.json?.rpc_fallback_ok, p.json?.refusal?.category], ['public', true, true, 'admission'], p.stdout);
    assert.deepEqual(p.events[0], { event: 'rpc', rpc: 'public', fallback: true }, p.stderr);
    assert.ok(p.calls.includes('public getGenesisHash') && p.calls.includes('fallback getGenesisHash') && !p.calls.some(c => c.startsWith('primary')), p.calls.join(','));
    // A bad fallback URL: refused before any network call, one stderr line, nothing on stdout.
    for (const bad of [`http://devnet.rpc-fallback.test/?api_key=${FB_KEY}`, `https://${FB_KEY}@devnet.rpc-fallback.test/`, `https://localhost/?api_key=${FB_KEY}`, `not a url ${FB_KEY}`]) {
      const x = run({ ...both, BATTLE_DEVNET_RPC_FALLBACK_URL: bad }, 'ok');
      assert.deepEqual([x.code, x.stdout, x.stderr, x.calls], [1, '', 'battle refused: rpc: devnet fallback rpc url\n', []]);
    }
    // No fallback (unset or empty): the line and the first event are as before step 4d-10.
    const n = run({ BATTLE_DEVNET_RPC_URL: ENV_URL, BATTLE_DEVNET_RPC_FALLBACK_URL: '' }, 'ok');
    assert.ok(n.json !== null && !['rpc_fallback', 'rpc_fallback_ok', 'rpc_switches'].some(k => Object.hasOwn(n.json!, k)), n.stdout);
    assert.deepEqual(n.events[0], { event: 'rpc', rpc: 'env' }, n.stderr);
    assert.ok(!n.events.some(e => e.event === 'rpc_check'), n.stderr);
    assert.ok(n.calls.every(c => c.startsWith('primary')), n.calls.join(','));
  } finally {
    rmSync(s.dir, { recursive: true, force: true });
  }
});

/** Marks the leak test's fake ELF (bytes 8..15 of it, `FP065-no`): only it hashes to the pin. */
const FAKE_ELF_MARK = [0x46, 0x50, 0x30, 0x36, 0x35, 0x2d, 0x6e, 0x6f];
/** The child's fetch and digest for the leak test, as a module given to `--import` (no test reaches
 * a network). A call to FP065_STUB_URL whose method is in FP065_STUB_FAIL fails with an error that
 * names that URL: `throw`, a fetch error with a cause naming it too; `answer`, a JSON-RPC error
 * answer naming it. Every other call to it goes on to the stub RPC at FP065_STUB_FORWARD. One log
 * line per call: `ok` or `other` (never the URL), the method, `failed` or `served`. WebCrypto's
 * digest answers the ELF pin for the fake ELF (`FAKE_ELF_MARK`) alone, so the devnet admission
 * passes with every other check real. */
const LEAK_STUB = `import { appendFileSync } from 'node:fs';
const subtle = globalThis.crypto.subtle, digest = subtle.digest.bind(subtle), mark = ${JSON.stringify(FAKE_ELF_MARK)};
Object.defineProperty(subtle, 'digest', { configurable: true, writable: true, value: async (alg, data) => {
  const u = ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
  if (u.length === ${BATTLE_ELF.bytes} && mark.every((b, i) => u[8 + i] === b)) return Uint8Array.from(Buffer.from('${BATTLE_ELF.sha256}', 'hex')).buffer;
  return digest(alg, data);
} });
const forward = globalThis.fetch;
globalThis.fetch = async (url, init) => {
  const u = String(url), env = process.env, body = JSON.parse(String(init.body));
  const fail = u === env.FP065_STUB_URL && env.FP065_STUB_FAIL.split(',').includes(body.method);
  appendFileSync(env.FP065_STUB_LOG, (u === env.FP065_STUB_URL ? 'ok' : 'other') + ' ' + body.method + ' ' + (fail ? 'failed' : 'served') + '\\n');
  if (u !== env.FP065_STUB_URL) throw new TypeError('fetch failed: ' + u);
  if (fail && env.FP065_STUB_MODE === 'throw') throw new TypeError('fetch failed: ' + u, { cause: new Error('connect ECONNREFUSED ' + new URL(u).host + ' ' + u) });
  if (fail) return new Response(JSON.stringify({ jsonrpc: '2.0', id: body.id, error: { code: -32401, message: 'invalid api key: ' + u, data: { url: u } } }), { status: 200, headers: { 'content-type': 'application/json' } });
  return forward(env.FP065_STUB_FORWARD, { method: 'POST', headers: { 'content-type': 'application/json' }, body: init.body, signal: init.signal });
};`;

test('cli_devnet_rpc_url_never_printed_after_admission_on_send_and_status_errors', async () => {
  // Step 4d-5 (review 4d-4): past admission, with `--progress` on, the operator's RPC fails the
  // send and every signature status read with an error that names its URL (a thrown fetch error
  // with a cause, or a JSON-RPC error answer). A pick on devnet signs, persists and sends; its
  // blockhash is expired at the next read, so the run also reads the status of its attempt to prove
  // it gone (and gets the error), until its wall bound. No output carries the URL or its key: the
  // JSON line, every progress event on stderr, every file the CLI leaves (state, journal).
  const MINT = key(4), UA = key(70), KEEPER = key(1);
  const [config, bump] = await findConfigPda();
  const [battle] = await findBattlePda(7n);
  const [vault] = await findVaultPda({ battle });
  const [programData] = await findBattleProgramDataPda();
  const vectors = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8'));
  const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(vectors.battle.hex, 'hex')));
  const entry = getEntryDecoder().decode(Uint8Array.from(Buffer.from(vectors.entry.hex, 'hex')));
  const programRow = new Uint8Array(36); programRow[0] = 2; programRow.set(getAddressEncoder().encode(programData), 4);
  const pdRow = new Uint8Array(45 + BATTLE_ELF.bytes); pdRow[0] = 3; pdRow[12] = 1; pdRow.set(getAddressEncoder().encode(UA), 13);
  pdRow.set([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1], 45); pdRow.set(FAKE_ELF_MARK, 45 + 8);
  const rows = new Map<string, Row>([
    [FLASHPOINT_BATTLE_PROGRAM_ADDRESS, { owner: LOADER_V3, data: programRow, executable: true }],
    [programData, { owner: LOADER_V3, data: pdRow }],
    [config, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getConfigEncoder().encode({ admin: key(3) as Address, keeper: KEEPER as Address, treasury: key(5) as Address, mint: MINT as Address, bump })) }],
    [MINT, { owner: TOKEN_PROGRAM_ADDRESS, data: new Uint8Array(getMintCodec().encode({ mintAuthority: none(), supply: 0n, decimals: 6, isInitialized: true, freezeAuthority: none() })) }],
    [battle, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getBattleEncoder().encode({ ...golden, state: BATTLE_STATE.live, mint: MINT as Address, vault })) }],
  ]);
  const stub = await stubRpc({ genesis: BATTLE_DEVNET.genesisHash, rows, simulate: () => null, blockhashBlocks: -40 });
  // `throw+fallback`: the same, with a fallback RPC set whose every call fails with an error naming
  // its URL (FB_URL is no stub URL): the failed send and status reads go to it too.
  const modes = ['throw', 'answer', 'throw+fallback'] as const;
  const scratches = modes.map(() => scratch());
  try {
    for (const s of scratches) {
      const [entryAddress] = await findEntryPda({ battle, player: s.pub as Address });
      rows.set(entryAddress, { owner: FLASHPOINT_BATTLE_PROGRAM_ADDRESS, data: new Uint8Array(getEntryEncoder().encode({ ...entry, battle, player: s.pub as Address, lives: 1, cursor: 0, claimed: false, refunded: false, picks: new Uint8Array(24), tickets: 1 })) });
    }
    const runs = await Promise.all(modes.map(async (mode, i) => {
      const s = scratches[i]!;
      const log = join(s.dir, 'stub.log');
      const r = await cliAsync(['pick', '--cluster', 'devnet', '--upgrade-authority', UA, '--keypair', s.keyFile, '--mint', MINT, '--state', s.state, '--battle-id', '7',
        '--keeper', KEEPER, '--round', '0', '--outcome', '1', '--progress', '--max-wall-s', '12'], {
        node: ['--import', `data:text/javascript,${encodeURIComponent(LEAK_STUB)}`],
        env: { BATTLE_DEVNET_RPC_URL: ENV_URL, FP065_STUB_URL: ENV_URL, FP065_STUB_FAIL: 'sendTransaction,getSignatureStatuses', FP065_STUB_MODE: mode === 'throw+fallback' ? 'throw' : mode, FP065_STUB_LOG: log, FP065_STUB_FORWARD: stub.url,
          ...(mode === 'throw+fallback' ? { BATTLE_DEVNET_RPC_FALLBACK_URL: FB_URL } : {}) },
      });
      const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap(d => d.isDirectory() ? files(join(dir, d.name)) : [join(dir, d.name)]);
      const left = files(s.dir).filter(f => f !== s.keyFile);
      return { mode, r, left, outputs: [r.stdout, r.stderr, ...left.map(f => readFileSync(f, 'utf8'))].join('\n'), calls: readFileSync(log, 'utf8').trim().split('\n') };
    }));
    for (const { mode, r, left, outputs, calls } of runs) {
      // The secret is in no output (checked first: a leak fails here, whatever else broke).
      assert.ok(![FAKE_KEY, 'rpc-provider.test', FB_KEY, 'rpc-fallback.test'].some(x => outputs.includes(x)), `${mode}: a URL leaked`);
      const ctx = `${mode}: ${r.stdout}${r.stderr.slice(0, 2000)}`;
      // The run got past admission, sent its pick, and failed the send and the status reads.
      const out = JSON.parse(r.stdout) as Record<string, unknown>;
      assert.deepEqual([r.code, out.outcome, out.rpc, out.in_flight], [1, 'stopped', 'env', true], ctx);
      const events = r.stderr.split('\n').filter(Boolean).map(l => JSON.parse(l) as Record<string, unknown>);
      assert.deepEqual(events[0], mode === 'throw+fallback' ? { event: 'rpc', rpc: 'env', fallback: true } : { event: 'rpc', rpc: 'env' }, ctx);
      assert.ok(events.some(e => e.event === 'sent' && e.op === 'pick-0'), ctx);
      assert.ok(events.some(e => e.event === 'waiting' && e.op === 'pick-0' && e.reason === 'rpc'), `the attempt's status read failed: ${ctx}`);
      assert.ok(calls.every(c => c.startsWith('ok ') || (mode === 'throw+fallback' && c.startsWith('other '))), calls.join(','));
      // The fallback, unchecked at admission, is checked again when the first RPC fails the send.
      if (mode === 'throw+fallback') assert.ok(calls.filter(c => c.startsWith('other getGenesisHash')).length >= 2, `the fallback was tried again: ${calls.join(',')}`);
      for (const c of ['ok sendTransaction failed', 'ok getSignatureStatuses failed']) assert.ok(calls.includes(c), `${mode}: ${c}`);
      assert.ok(left.some(f => f.endsWith('.json') && f.includes(`${sep}state${sep}`)), `${mode}: the state file`);
    }
  } finally {
    await stub.close();
    for (const s of scratches) rmSync(s.dir, { recursive: true, force: true });
  }
});
