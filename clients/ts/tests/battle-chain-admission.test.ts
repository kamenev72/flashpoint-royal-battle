import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { getAddressDecoder, getAddressEncoder, type Address } from '@solana/kit';
import { findAssociatedTokenPda, getMintEncoder, getTokenEncoder, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import {
  admitBattleChain, admitBattleInit, admitBattleProgram, BATTLE_ELF, findBattlePda, findBattleProgramDataPda, findConfigPda, FLASHPOINT_BATTLE_PROGRAM_ADDRESS,
  getBattleDecoder, getConfigEncoder, LOADER_V3, MAX_PROGRAM_DATA, type BattleChainExpectation, type BattleChainObservation, type BattleInitExpectation,
  type BattleInitObservation, type ProgramObservation,
} from '../src/battle/chain/index.js';
import { checkBattleProgram } from '../src/battle/chain/program.js';
import { ADMISSION_RETRY, admitForCommand, BATTLE_DEVNET, RunnerRefusal, type BattleChainPort } from '../src/battle/chain/runner/index.js';
import { admitForCommandWith } from '../src/battle/chain/runner/admit.js';
import { FLASHPOINT_MARKET_PROGRAM_ADDRESS, hashBytes } from '../src/index.js';
import { repoRoot } from '../tools/codegen.mjs';
import { MODEL_GENESIS, ModelChain } from './battle-chain-model.js';

const golden = getBattleDecoder().decode(Uint8Array.from(Buffer.from(JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8')).battle.hex, 'hex')));

const key = (n: number) => getAddressDecoder().decode(new Uint8Array(32).fill(n)) as Address;
const program = FLASHPOINT_BATTLE_PROGRAM_ADDRESS;
const genesis = key(90), keeper = key(1), admin = key(2), treasury = key(3), mintAddress = key(4);
const mintBytes = (patch: object = {}) => new Uint8Array(getMintEncoder().encode({ mintAuthority: null, supply: 1_000_000n, decimals: 6, isInitialized: true, freezeAuthority: null, ...patch }));

async function deployment() {
  const [configAddress, bump] = await findConfigPda({ programAddress: program });
  const configBytes = (patch: object = {}) => new Uint8Array(getConfigEncoder().encode({ admin, keeper, treasury, mint: mintAddress, bump, ...patch }));
  const expected: BattleChainExpectation = { programAddress: program, configAddress, mintAddress, keeper, genesisHash: genesis };
  const observation: BattleChainObservation = {
    genesisHash: genesis,
    config: { address: configAddress, owner: program, data: configBytes() },
    mint: { address: mintAddress, owner: TOKEN_PROGRAM_ADDRESS, data: mintBytes() },
  };
  return { expected, observation, configBytes, bump };
}

test('battle_admission_accepts_the_published_deployment', async () => {
  const { expected, observation } = await deployment();
  const admitted = await admitBattleChain(expected, observation);
  assert.deepEqual({ ...admitted }, {
    programAddress: program, configAddress: expected.configAddress, mintAddress, admin, keeper, treasury, genesisHash: genesis,
  });
  assert.ok(Object.isFrozen(admitted));
});

test('battle_admission_refuses_each_mismatch', async () => {
  const { expected: e, observation: o, configBytes, bump } = await deployment();
  const cases: [string, BattleChainExpectation, BattleChainObservation][] = [
    ['program', { ...e, programAddress: FLASHPOINT_MARKET_PROGRAM_ADDRESS }, o],
    ['genesis hash', e, { ...o, genesisHash: key(91) }],
    ['config address', { ...e, configAddress: key(5) }, { ...o, config: { ...o.config, address: key(5) } }],
    ['config owner', e, { ...o, config: { ...o.config, owner: TOKEN_PROGRAM_ADDRESS } }],
    ['config owner', e, { ...o, config: { ...o.config, executable: true } }],
    ['config bytes', e, { ...o, config: { ...o.config, data: o.config.data.slice(0, -1) } }],
    ['config bump', e, { ...o, config: { ...o.config, data: configBytes({ bump: (bump + 1) % 256 }) } }],
    ['keeper', { ...e, keeper: key(6) }, o],
    ['keeper', e, { ...o, config: { ...o.config, data: configBytes({ keeper: key(6) }) } }],
    ['config mint', { ...e, mintAddress: key(7) }, { ...o, mint: { ...o.mint, address: key(7) } }],
    ['mint owner', e, { ...o, mint: { ...o.mint, owner: program } }],
    ['mint bytes', e, { ...o, mint: { ...o.mint, data: o.mint.data.slice(0, 81) } }],
    ['mint', e, { ...o, mint: { ...o.mint, data: mintBytes({ decimals: 9 }) } }],
    ['mint', e, { ...o, mint: { ...o.mint, data: mintBytes({ isInitialized: false }) } }],
  ];
  for (const [reason, expected, observation] of cases) {
    await assert.rejects(admitBattleChain(expected, observation), { message: 'Battle admission refused: ' + reason }, reason);
  }
});

// ----- step 4c: the Config init-config creates, an unpinned keeper, the program by its real key -----

const tokenBytes = (o: { mint?: Address; owner: Address; state?: number }) => new Uint8Array(getTokenEncoder().encode({
  mint: o.mint ?? mintAddress, owner: o.owner, amount: 0n, delegate: null, state: o.state ?? 1, isNative: null, delegatedAmount: 0n, closeAuthority: null,
}));
async function initCase() {
  const [configAddress, bump] = await findConfigPda({ programAddress: program });
  const [ata] = await findAssociatedTokenPda({ owner: admin, mint: mintAddress, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  const expected: BattleInitExpectation = { mintAddress, admin, keeper, genesisHash: genesis };
  const observation: BattleInitObservation = {
    genesisHash: genesis, config: null,
    mint: { address: mintAddress, owner: TOKEN_PROGRAM_ADDRESS, data: mintBytes({ mintAuthority: admin }) },
    treasury: { address: ata, owner: TOKEN_PROGRAM_ADDRESS, data: tokenBytes({ owner: admin }) },
  };
  const config = (patch: object = {}) => ({ address: configAddress, owner: program, data: new Uint8Array(getConfigEncoder().encode({ admin, keeper, treasury: ata, mint: mintAddress, bump, ...patch })) });
  return { expected, observation, config, ata, configAddress, bump };
}

test('battle_admission_with_an_unpinned_keeper_admits_the_config_keeper', async () => {
  const { expected, observation } = await deployment();
  const admitted = await admitBattleChain({ ...expected, keeper: null }, observation);
  assert.equal(admitted.keeper, keeper);
  await assert.rejects(admitBattleChain({ ...expected, keeper: key(6) }, observation), { message: 'Battle admission refused: keeper' });
});

test('battle_init_admission_admits_the_config_it_creates_and_refuses_each_mismatch', async () => {
  const { expected: e, observation: o, config, ata, configAddress } = await initCase();
  const want = { programAddress: program, configAddress, mintAddress, admin, keeper, treasury: ata, genesisHash: genesis };
  for (const [what, c, exists] of [
    ['absent', null, false], ['lamports only', { address: configAddress, owner: '11111111111111111111111111111111' as Address, data: new Uint8Array(0) }, false], ['the same', config(), true],
  ] as const) {
    const r = await admitBattleInit(e, { ...o, config: c });
    assert.deepEqual([{ ...r.chain }, r.exists], [want, exists], what);
    assert.ok(Object.isFrozen(r) && Object.isFrozen(r.chain));
  }
  const [, bump] = await findConfigPda({ programAddress: program });
  const cases: [string, BattleInitExpectation, BattleInitObservation][] = [
    ['genesis hash', e, { ...o, genesisHash: key(91) }],
    ['mint', e, { ...o, mint: { ...o.mint, data: mintBytes({ mintAuthority: admin, decimals: 9 }) } }],
    ['mint owner', e, { ...o, mint: { ...o.mint, owner: program } }],
    ['mint authority', e, { ...o, mint: { ...o.mint, data: mintBytes() } }],
    ['mint authority', e, { ...o, mint: { ...o.mint, data: mintBytes({ mintAuthority: key(8) }) } }],
    ['freeze authority', e, { ...o, mint: { ...o.mint, data: mintBytes({ mintAuthority: admin, freezeAuthority: admin }) } }],
    ['treasury', e, { ...o, treasury: null }],
    ['treasury', e, { ...o, treasury: { ...o.treasury!, data: tokenBytes({ owner: key(8) }) } }],
    ['treasury', e, { ...o, treasury: { ...o.treasury!, data: tokenBytes({ owner: admin, state: 2 }) } }],
    ['treasury', e, { ...o, treasury: { ...o.treasury!, data: tokenBytes({ owner: admin, mint: key(8) }) } }],
    ['treasury', e, { ...o, treasury: { ...o.treasury!, owner: program } }],
    ['treasury', e, { ...o, treasury: { ...o.treasury!, address: key(8) } }],
    ['config owner', e, { ...o, config: { ...config(), owner: TOKEN_PROGRAM_ADDRESS } }],
    ['config owner', e, { ...o, config: { address: configAddress, owner: '11111111111111111111111111111111' as Address, data: new Uint8Array(1) } }],
    ['another config', e, { ...o, config: config({ keeper: key(8) }) }],
    ['another config', e, { ...o, config: config({ admin: key(8) }) }],
    ['another config', e, { ...o, config: config({ treasury: key(8) }) }],
    ['another config', e, { ...o, config: config({ bump: (bump + 1) % 256 }) }],
    ['another config', e, { ...o, config: { ...config(), data: config().data.slice(0, -1) } }],
  ];
  for (const [reason, expected, observation] of cases) {
    await assert.rejects(admitBattleInit(expected, observation), { message: 'Battle admission refused: ' + reason }, reason);
  }
});

/** A synthetic 1 KiB "ELF" with its own pin: the deployed layout without the real artifact. */
const ELF = Uint8Array.from({ length: 1024 }, (_, i) => i < 7 ? [0x7f, 0x45, 0x4c, 0x46, 2, 1, 1][i]! : (i * 7 + 3) & 0xff);
async function programCase(o: { pad?: number; slot?: bigint; authority?: Address | null; stale?: boolean } = {}) {
  const pin = { sha256: await hashBytes(ELF), bytes: ELF.length };
  const [pda] = await findBattleProgramDataPda();
  const programData = new Uint8Array(45 + ELF.length + (o.pad ?? 0));
  const v = new DataView(programData.buffer);
  v.setUint32(0, 3, true); v.setBigUint64(4, o.slot ?? 5n, true);
  const authority = o.authority === undefined ? key(70) : o.authority;
  if (authority !== null) { programData[12] = 1; programData.set(getAddressEncoder().encode(authority), 13); }
  else if (o.stale) programData.set(getAddressEncoder().encode(key(71)), 13);
  programData.set(ELF, 45);
  const programBytes = new Uint8Array(36);
  new DataView(programBytes.buffer).setUint32(0, 2, true); programBytes.set(getAddressEncoder().encode(pda), 4);
  const observation: ProgramObservation = {
    contextSlot: 10n,
    program: { address: program, owner: LOADER_V3 as Address, data: programBytes, executable: true },
    programData: { address: pda, owner: LOADER_V3 as Address, data: programData, executable: false },
  };
  return { pin, pda, observation };
}

test('battle_program_admission_accepts_the_pinned_deployment_padded_or_not', async () => {
  type Case = { pad?: number; slot?: bigint; authority?: Address | null; stale?: boolean };
  const cases: [string, Case, Address | null][] = [
    ['unpadded', {}, key(70)], ['padded with zeros', { pad: 300_000 }, key(70)], ['slot 0', { slot: 0n }, key(70)], ['slot = context slot', { slot: 10n }, key(70)],
    ['final (none)', { authority: null }, null],
    // The loader's SetAuthority to None rewrites the tag only: stale key bytes stay, and are no evidence.
    ['final, stale key bytes', { authority: null, stale: true }, null],
  ];
  for (const [what, o, expected] of cases) {
    const { pin, pda, observation } = await programCase(o);
    const d = await checkBattleProgram(pin, { upgradeAuthority: expected }, observation);
    assert.deepEqual({ ...d }, {
      programData: pda, elfSha256: pin.sha256, elfBytes: 1024, programDataBytes: 45 + 1024 + (o.pad ?? 0), deploySlot: o.slot ?? 5n, upgradeAuthority: expected,
    }, what);
  }
});

test('battle_program_admission_refuses_each_mismatch', async () => {
  const { pin, observation: o } = await programCase();
  const padded = (await programCase({ pad: 64 })).observation;
  const pd = (patch: (d: Uint8Array) => void, from = o) => { const data = Uint8Array.from(from.programData!.data); patch(data); return { ...from, programData: { ...from.programData!, data } }; };
  const prog = (patch: (d: Uint8Array) => void) => { const data = Uint8Array.from(o.program!.data); patch(data); return { ...o, program: { ...o.program!, data } }; };
  const ua = { upgradeAuthority: key(70) as string | null };
  const cases: [string, typeof ua, ProgramObservation][] = [
    ['program account', ua, { ...o, program: null }],
    ['program account', ua, { ...o, program: { ...o.program!, address: key(72) } }],
    ['program owner', ua, { ...o, program: { ...o.program!, owner: program } }],
    ['program executable', ua, { ...o, program: { ...o.program!, executable: false } }],
    ['program data address', ua, prog(d => { d[0] = 3; })],
    ['program data address', ua, prog(d => { d[20] = d[20]! ^ 1; })],
    ['program data address', ua, { ...o, program: { ...o.program!, data: o.program!.data.slice(0, 35) } }],
    ['program data missing', ua, { ...o, programData: null }],
    ['program data owner', ua, { ...o, programData: { ...o.programData!, owner: TOKEN_PROGRAM_ADDRESS } }],
    ['program data owner', ua, { ...o, programData: { ...o.programData!, executable: true } }],
    ['program data owner', ua, { ...o, programData: { ...o.programData!, address: key(73) } }],
    ['program data size', ua, { ...o, programData: { ...o.programData!, data: o.programData!.data.slice(0, -1) } }],
    ['program data size', ua, { ...o, programData: { ...o.programData!, data: (() => { const d = new Uint8Array(MAX_PROGRAM_DATA + 1); d.set(o.programData!.data); return d; })() } }],
    ['program data variant', ua, pd(d => { d[0] = 2; })],
    ['program data slot', ua, pd(d => { new DataView(d.buffer).setBigUint64(4, 11n, true); })],
    ['upgrade authority', { upgradeAuthority: key(74) }, o],
    ['upgrade authority', ua, pd(d => { d[12] = 0; })],
    ['upgrade authority', { upgradeAuthority: null }, o],
    ['upgrade authority', ua, pd(d => { d[12] = 2; })],
    ['elf magic', ua, pd(d => { d[45] = 0; })],
    ['elf magic', ua, pd(d => { d[51] = 2; })],
    ['elf hash', ua, pd(d => { d[45 + 500] = d[45 + 500]! ^ 1; })],
    ['elf hash', ua, pd(d => { d[45 + 1023] = d[45 + 1023]! ^ 1; })],
    ['program data tail', ua, pd(d => { d[d.length - 1] = 1; }, padded)],
    ['program data tail', ua, pd(d => { d[45 + 1024] = 1; }, padded)],
  ];
  for (const [reason, expected, observation] of cases) {
    await assert.rejects(checkBattleProgram(pin, expected, observation), { message: 'Battle admission refused: ' + reason }, reason);
  }
  // The exported admission pins the real ELF: the synthetic deployment, padded to its size, is
  // refused by its hash.
  await assert.rejects(admitBattleProgram(ua, o), { message: 'Battle admission refused: program data size' });
  const sized = (await programCase({ pad: BATTLE_ELF.bytes - ELF.length })).observation;
  await assert.rejects(admitBattleProgram(ua, sized), { message: 'Battle admission refused: elf hash' });
});

test('battle_elf_pin_is_the_rust_pin', async () => {
  const vectors = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/tests/fixtures/battle-accounts.json'), 'utf8'));
  assert.deepEqual({ ...BATTLE_ELF }, vectors.elf);
  assert.equal((await findBattleProgramDataPda())[0], vectors.program_data);
  const profile = JSON.parse(readFileSync(join(repoRoot(), 'reports/battle/cu_profile.json'), 'utf8'));
  assert.equal(BATTLE_ELF.sha256, profile.battle_elf_sha256);
});

test('battle_command_admission_binds_the_cluster_and_devnet_to_the_program', async () => {
  // A model chain serving Config, the mint (authority: the admin), the admin's treasury, and a
  // synthetic Program/ProgramData of the synthetic pin.
  const { pin, pda, observation } = await programCase({ slot: 0n, pad: BATTLE_ELF.bytes - ELF.length });
  const check = (e: { upgradeAuthority: string | null }, ob: ProgramObservation) => checkBattleProgram(pin, e, ob);
  const [battleAddr] = await findBattlePda(7n);
  const model = new ModelChain({ battle: battleAddr, kickoffUnix: 1_800_000_000n, matchId: new Uint8Array(32), windowSecs: 30n, deltaSecs: 5n, golden, finalizedLag: 4n, players: 0 });
  const [ata] = await findAssociatedTokenPda({ owner: admin, mint: mintAddress, tokenProgram: TOKEN_PROGRAM_ADDRESS });
  model.setRow(mintAddress, { owner: TOKEN_PROGRAM_ADDRESS, data: mintBytes({ mintAuthority: admin }) });
  model.setRow(ata, { owner: TOKEN_PROGRAM_ADDRESS, data: tokenBytes({ owner: admin }) });
  model.setRow(program, { owner: LOADER_V3 as Address, data: Uint8Array.from(observation.program!.data), executable: true });
  model.setRow(pda, { owner: LOADER_V3 as Address, data: Uint8Array.from(observation.programData!.data) });
  await model.setConfig({ admin, keeper, treasury: ata, mint: mintAddress, bump: 0 });
  await model.setConfig({ admin, keeper, treasury: ata, mint: mintAddress, bump: model.configBump });
  const p = model.port();
  let genesisCalls = 0;
  const port: BattleChainPort = { ...p, genesisHash: () => { genesisCalls += 1; return p.operations.getGenesisHash(); } };
  const retry = { sleep: (ms: number) => model.sleep(ms) };
  const input = { genesisHash: MODEL_GENESIS, mint: mintAddress, keeper, program: null };
  const refusedWith = async (category: string, detail: string, i: object, r: object = retry) => {
    await assert.rejects(admitForCommandWith(check, port, { ...input, ...i }, r as typeof retry), (e: unknown) => e instanceof RunnerRefusal && e.category === category && e.detail === detail, `${category} ${detail}`);
  };
  // Loopback without a program pin: the Config, mint and keeper only.
  const plain = await admitForCommandWith(check, port, input, retry);
  assert.deepEqual([plain.admitted.admin, plain.admitted.keeper, plain.deployment, plain.initExists], [admin, keeper, null, null]);
  // With the pin: the deployment is admitted in the same bank and reported.
  const pinned = await admitForCommandWith(check, port, { ...input, program: { upgradeAuthority: key(70) } }, retry);
  assert.deepEqual([pinned.deployment?.programData, pinned.deployment?.upgradeAuthority, pinned.deployment?.elfSha256], [pda, key(70), pin.sha256]);
  await refusedWith('admission', 'upgrade authority', { program: { upgradeAuthority: key(74) } });
  await refusedWith('admission', 'upgrade authority', { program: { upgradeAuthority: null } });
  // The exported admission pins the real ELF.
  await assert.rejects(admitForCommand(port, { ...input, program: { upgradeAuthority: key(70) } }, retry), (e: unknown) => e instanceof RunnerRefusal && e.detail === 'elf hash');
  // Devnet means program admission: refused before any RPC call, over any endpoint.
  const before = genesisCalls;
  await refusedWith('admission', 'program pin required on devnet', { genesisHash: BATTLE_DEVNET.genesisHash });
  assert.equal(genesisCalls, before, 'no RPC call');
  await refusedWith('admission', 'program pin required for init-config', { init: { admin, keeper } });
  // Another cluster; a genesis read that fails is retried (a public RPC's 429), bounded.
  await refusedWith('genesis', '', { genesisHash: key(91) });
  model.rpcDown.genesis = 3;
  assert.equal((await admitForCommandWith(check, port, input, retry)).admitted.keeper, keeper);
  // The retry is injectable (tests); the CLI's is pinned: 50 attempts, 200 ms apart (about 10 s).
  assert.deepEqual({ ...ADMISSION_RETRY }, { attempts: 50, intervalMs: 200 });
  const slept: number[] = [];
  model.rpcDown.genesis = 2;
  await admitForCommandWith(check, port, input, { sleep: async ms => { slept.push(ms); }, intervalMs: 7 });
  assert.deepEqual(slept.slice(0, 2), [7, 7]);
  slept.length = 0;
  model.rpcDown.genesis = 2;
  await admitForCommandWith(check, port, input, { sleep: async ms => { slept.push(ms); } });
  assert.deepEqual(slept.slice(0, 2), [200, 200]);
  model.rpcDown.genesis = 100;
  await refusedWith('rpc', 'genesis', {}, { ...retry, attempts: 5 });
  await refusedWith('stopped', 'genesis', {}, { ...retry, shouldStop: () => true });
  model.rpcDown.genesis = 0;
  // An unpinned keeper (the admin's commands), and a pinned one that differs.
  assert.equal((await admitForCommandWith(check, port, { ...input, keeper: null }, retry)).admitted.keeper, keeper);
  await refusedWith('admission', 'keeper', { keeper: key(8) });
  // init-config: the Config to create exists already with these values (initExists), or not.
  const init = await admitForCommandWith(check, port, { ...input, keeper: null, program: { upgradeAuthority: key(70) }, init: { admin, keeper } }, retry);
  assert.deepEqual([init.admitted.treasury, init.admitted.admin, init.initExists, init.deployment?.programData], [ata, admin, true, pda]);
  await refusedWith('admission', 'another config', { program: { upgradeAuthority: key(70) }, init: { admin, keeper: key(8) } });
  await model.setConfig(null);
  assert.equal((await admitForCommandWith(check, port, { ...input, program: { upgradeAuthority: key(70) }, init: { admin, keeper } }, retry)).initExists, false);
  await refusedWith('admission', 'config account', {});
  model.setRow(mintAddress, null);
  await refusedWith('admission', 'mint account', {});
});
