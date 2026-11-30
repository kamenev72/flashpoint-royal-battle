import assert from 'node:assert/strict';
import { test } from 'node:test';
import { address, getAddressDecoder, getAddressEncoder, getProgramDerivedAddress } from '@solana/kit';
import { getMintEncoder, getTokenEncoder, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { FLASHPOINT_MARKET_PROGRAM_ADDRESS } from '../src/generated/programs/flashpointMarket.js';
import * as implementation from '../src/config.js';
import * as accounts from '../src/accounts.js';
import * as sdk from '../src/index.js';
import { findConfigPda, findReferralVaultPda, getConfigDecoder, getConfigEncoder } from '../src/generated/index.js';
import { fingerprint } from '../src/quote.js';

const key = (value: number) => getAddressDecoder().decode(new Uint8Array(32).fill(value));
const fixture = () => ({
  schemaVersion: 1,
  rpcUrl: 'https://api.devnet.solana.com',
  expectedGenesisHash: key(1),
  programAddress: FLASHPOINT_MARKET_PROGRAM_ADDRESS,
  configAddress: key(2),
  mintAddress: key(3),
  elfSha256: 'a'.repeat(64),
  elfByteLength: 262144,
  abiSha256: 'b'.repeat(64),
  roles: { admin: key(4), creatorAuthority: key(5), resolverAuthority: key(6), pauserAuthority: key(7) },
  treasuryDestination: key(8),
  referralVault: key(9),
  upgradeAuthority: key(10),
});

type Profile = ReturnType<typeof fixture> & { mode: 'devnet'; canonicalIdentity: string };
function admit(input: unknown): Profile {
  const fn = (implementation as unknown as { admitDevnetProfile?: (value: unknown) => Profile }).admitDevnetProfile;
  assert.equal(typeof fn, 'function', 'Explicit configured DevnetProfile admission is absent');
  return fn!(input);
}

test('configured_devnet_profile_is_explicit_immutable_and_not_on_chain_evidence', () => {
  const input = fixture(), profile = admit(input);
  assert.equal(profile.mode, 'devnet');
  assert.equal(profile.rpcUrl, 'https://api.devnet.solana.com');
  assert.equal(profile.programAddress, FLASHPOINT_MARKET_PROGRAM_ADDRESS);
  assert.equal(profile.expectedGenesisHash, input.expectedGenesisHash);
  assert.equal(Object.isFrozen(profile), true);
  assert.equal(Object.isFrozen(profile.roles), true);
  input.roles.admin = key(11);
  input.mintAddress = key(12);
  assert.equal(profile.roles.admin, key(4));
  assert.equal(profile.mintAddress, key(3));
  assert.equal('complete' in profile, false);
  assert.equal('verified' in profile, false);
  assert.equal('witness' in profile, false);
  assert.throws(() => { profile.roles.admin = key(13); }, TypeError);
});

test('devnet_endpoint_has_no_custom_cluster_credentials_redirect_or_proxy_fallback', () => {
  for (const rpcUrl of [
    'https://api.mainnet-beta.solana.com', 'https://api.testnet.solana.com', 'http://api.devnet.solana.com',
    'https://api.devnet.solana.com/', 'https://api.devnet.solana.com:443', 'https://API.DEVNET.SOLANA.COM',
    'https://api.devnet.solana.com.evil.test', 'https://user@api.devnet.solana.com',
    'https://api.devnet.solana.com?proxy=1', 'https://api.devnet.solana.com#fragment',
    'https://api.devnet.solana.com/path', ' https://api.devnet.solana.com', 'http://127.0.0.1:8899', '',
  ]) assert.throws(() => admit({ ...fixture(), rpcUrl }), rpcUrl);
  for (const extra of [{ cluster: 'mainnet' }, { proxy: 'https://proxy.test' }, { redirects: true }])
    assert.throws(() => admit({ ...fixture(), ...extra }));
});

test('profile_refuses_wrong_program_and_noncanonical_public_bindings', () => {
  assert.throws(() => admit({ ...fixture(), programAddress: key(11) }));
  for (const field of ['expectedGenesisHash', 'programAddress', 'configAddress', 'mintAddress', 'treasuryDestination', 'referralVault', 'upgradeAuthority']) {
    for (const invalid of ['', '0'.repeat(44), '1'.repeat(31), '1'.repeat(33), ` ${key(1)}`, 1, null])
      assert.throws(() => admit({ ...fixture(), [field]: invalid }), field);
  }
  for (const role of Object.keys(fixture().roles)) {
    assert.throws(() => admit({ ...fixture(), roles: { ...fixture().roles, [role]: 'bad-public-key' } }));
  }
});

test('profile_refuses_unknown_missing_and_authority_shaped_fields', () => {
  const input = fixture();
  for (const field of Object.keys(input)) {
    const missing = { ...input } as Record<string, unknown>;
    delete missing[field];
    assert.throws(() => admit(missing), field);
  }
  for (const extra of [{ complete: true }, { verified: true }, { witness: {} }, { secretKey: 'forbidden' }, { schemaVersion: 2 }])
    assert.throws(() => admit({ ...input, ...extra }));
  for (const roles of [{ ...input.roles, keeper: key(11) }, { admin: key(4) }, null, [], { ...input.roles, admin: undefined }])
    assert.throws(() => admit({ ...input, roles }));
  for (const invalid of [undefined, null, [], 'devnet']) assert.throws(() => admit(invalid));
  assert.throws(() => admit({ ...input, [Symbol('hidden')]: true }));
  assert.throws(() => admit(Object.create(input)));
  const getter = { ...input };
  Object.defineProperty(getter, 'mintAddress', { get: () => key(3), enumerable: true });
  assert.throws(() => admit(getter));
});

test('profile_requires_exact_digest_and_bounded_whole_elf_length', () => {
  for (const field of ['abiSha256', 'elfSha256']) {
    for (const invalid of ['a'.repeat(63), 'a'.repeat(65), 'A'.repeat(64), 'g'.repeat(64), '', null, 1])
      assert.throws(() => admit({ ...fixture(), [field]: invalid }));
  }
  for (const elfByteLength of [0, -1, 1.5, Number.MAX_SAFE_INTEGER, 1048576 - 44, NaN, Infinity, '262144', null])
    assert.throws(() => admit({ ...fixture(), elfByteLength }));
  assert.equal(admit({ ...fixture(), elfByteLength: 1048576 - 45 }).elfByteLength, 1048576 - 45);
});

test('canonical_profile_identity_binds_every_configured_field_and_all_roles', () => {
  const input = fixture(), baseline = admit(input).canonicalIdentity;
  assert.equal(typeof baseline, 'string');
  assert.equal(admit(Object.fromEntries(Object.entries(input).reverse())).canonicalIdentity, baseline);
  assert.equal(admit({ ...input, roles: Object.fromEntries(Object.entries(input.roles).reverse()) }).canonicalIdentity, baseline);
  const changed = {
    expectedGenesisHash: key(11), configAddress: key(11), mintAddress: key(11),
    elfSha256: 'c'.repeat(64), elfByteLength: input.elfByteLength + 1, abiSha256: 'c'.repeat(64),
    treasuryDestination: key(11), referralVault: key(11), upgradeAuthority: key(11),
  };
  for (const [field, value] of Object.entries(changed))
    assert.notEqual(admit({ ...input, [field]: value }).canonicalIdentity, baseline, field);
  for (const role of Object.keys(input.roles))
    assert.notEqual(admit({ ...input, roles: { ...input.roles, [role]: key(11) } }).canonicalIdentity, baseline, role);
  const identity = JSON.parse(baseline) as unknown[];
  assert.ok(identity.includes(input.rpcUrl));
  assert.ok(identity.includes(input.programAddress));
  assert.ok(identity.includes(input.schemaVersion));
});

test('localhost_rpc_default_remains_literal_loopback_and_rejects_devnet', () => {
  assert.equal(implementation.localhostRpc('http://127.0.0.1:8899'), 'http://127.0.0.1:8899/');
  assert.equal(implementation.localhostRpc('https://[::1]:8899'), 'https://[::1]:8899/');
  for (const value of ['https://api.devnet.solana.com', 'https://api.mainnet-beta.solana.com', 'http://localhost:8899', 'http://127.1:8899', 'http://user@127.0.0.1:8899', 'http://127.0.0.1:8899/?redirect=remote'])
    assert.throws(() => implementation.localhostRpc(value));
});

test('runtime_profile_admission_requires_exact_object_identity_without_reading_untrusted_fields', () => {
  const requireProfile = (implementation as unknown as { requireDevnetProfile?: (value: unknown) => Profile }).requireDevnetProfile;
  assert.equal(typeof requireProfile, 'function', 'Runtime configured DevnetProfile identity check is absent');
  const profile = admit(fixture());
  assert.equal(requireProfile!(profile), profile);
  let traps = 0;
  const proxy = new Proxy(profile, {
    get() { traps++; throw new Error('Caller getter must not run'); },
    getPrototypeOf() { traps++; throw new Error('Caller prototype must not run'); },
    ownKeys() { traps++; throw new Error('Caller keys must not run'); },
  });
  const revoked = Proxy.revocable(profile, {}); revoked.revoke();
  for (const forged of [
    { ...profile }, Object.freeze({ ...profile }), structuredClone(profile),
    Object.create(profile), new Proxy(profile, {}), proxy, revoked.proxy,
    fixture(), undefined, null, 'devnet', 1,
  ]) assert.throws(() => requireProfile!(forged), /^Error: Configured devnet profile refused$/);
  assert.equal(traps, 0);
});

const localFixture = () => ({ ...fixture(), rpcUrl: 'http://127.0.0.1:8899', upgradeAuthority: null as string | null });
type LocalProfile = ReturnType<typeof localFixture> & { mode: 'local-rehearsal'; canonicalIdentity: string };
function localProfileFactories() {
  const api = implementation as unknown as {
    admitLocalRehearsalProfile?: (input: unknown) => LocalProfile;
    requireLocalRehearsalProfile?: (value: unknown) => LocalProfile;
    requireLifecycleProfile?: (value: unknown) => LocalProfile | Profile;
  };
  assert.equal(typeof api.admitLocalRehearsalProfile, 'function', 'Explicit LocalRehearsalProfile admission is absent');
  assert.equal(typeof api.requireLocalRehearsalProfile, 'function', 'LocalRehearsalProfile identity fence is absent');
  assert.equal(typeof api.requireLifecycleProfile, 'function', 'Checked lifecycle profile union is absent');
  return { admit: api.admitLocalRehearsalProfile!, require: api.requireLocalRehearsalProfile!, lifecycle: api.requireLifecycleProfile! };
}

test('local_rehearsal_expected_pins_allow_native_none_authority_without_claiming_chain_proof', () => {
  const input = localFixture(), api = localProfileFactories(), profile = api.admit(input);
  assert.equal(profile.mode, 'local-rehearsal');
  assert.equal(profile.rpcUrl, 'http://127.0.0.1:8899/');
  assert.equal(profile.upgradeAuthority, null);
  assert.equal(profile.programAddress, FLASHPOINT_MARKET_PROGRAM_ADDRESS);
  assert.equal(Object.isFrozen(profile), true);
  assert.equal(Object.isFrozen(profile.roles), true);
  input.roles.admin = key(11); input.mintAddress = key(12);
  assert.equal(profile.roles.admin, key(4)); assert.equal(profile.mintAddress, key(3));
  for (const field of ['complete', 'verified', 'witness', 'localOriginWitness', 'admittedAccounts']) assert.equal(field in profile, false);
  assert.throws(() => { profile.roles.admin = key(13); }, TypeError);
  assert.equal(api.require(profile), profile);
});

test('local_rehearsal_has_explicit_canonical_loopback_and_some_upgrade_authority', () => {
  const api = localProfileFactories();
  for (const [rpcUrl, canonical] of [
    ['http://127.0.0.1:8899', 'http://127.0.0.1:8899/'],
    ['https://[::1]:8899/', 'https://[::1]:8899/'],
    ['http://127.0.0.1:80', 'http://127.0.0.1/'],
    ['https://127.0.0.1:443', 'https://127.0.0.1/'],
  ]) {
    const profile = api.admit({ ...localFixture(), rpcUrl, upgradeAuthority: key(10) });
    assert.equal(profile.rpcUrl, canonical); assert.equal(profile.upgradeAuthority, key(10));
  }
});

test('local_rehearsal_refuses_remote_ambient_credentials_query_and_nonliteral_loopback', () => {
  const api = localProfileFactories();
  for (const rpcUrl of [
    'https://api.devnet.solana.com', 'https://api.mainnet-beta.solana.com', 'http://localhost:8899',
    'http://127.1:8899', 'http://2130706433:8899', 'http://127.0.0.2:8899', 'http://[::ffff:127.0.0.1]:8899',
    'http://user@127.0.0.1:8899', 'http://user:password@127.0.0.1:8899',
    'http://127.0.0.1:8899/?proxy=remote', 'http://127.0.0.1:8899/#fragment',
    'http://127.0.0.1:8899/path', 'http://127.0.0.1:65536', ' http://127.0.0.1:8899',
    'http://127.0.0.1:08899', '', null, 1,
  ]) assert.throws(() => api.admit({ ...localFixture(), rpcUrl }), String(rpcUrl));
});

test('local_rehearsal_reuses_strict_public_pin_data_property_and_digest_validation', () => {
  const api = localProfileFactories(), input = localFixture();
  for (const field of Object.keys(input)) {
    const missing = { ...input } as Record<string, unknown>; delete missing[field];
    assert.throws(() => api.admit(missing), field);
  }
  for (const extra of [{ complete: true }, { witness: {} }, { mode: 'devnet' }, { schemaVersion: 2 }, { [Symbol('hidden')]: true }])
    assert.throws(() => api.admit({ ...input, ...extra }));
  for (const field of ['expectedGenesisHash', 'programAddress', 'configAddress', 'mintAddress', 'treasuryDestination', 'referralVault'])
    for (const invalid of ['', '0'.repeat(44), '1'.repeat(31), ` ${key(1)}`, null, 1])
      assert.throws(() => api.admit({ ...input, [field]: invalid }), field);
  assert.throws(() => api.admit({ ...input, programAddress: key(11) }));
  for (const upgradeAuthority of [undefined, '', 'bad-public-key', 1, { some: key(10) }])
    assert.throws(() => api.admit({ ...input, upgradeAuthority }));
  for (const role of Object.keys(input.roles))
    assert.throws(() => api.admit({ ...input, roles: { ...input.roles, [role]: 'bad-public-key' } }));
  for (const field of ['elfSha256', 'abiSha256'])
    for (const invalid of ['a'.repeat(63), 'a'.repeat(65), 'A'.repeat(64), 'g'.repeat(64), null, 1])
      assert.throws(() => api.admit({ ...input, [field]: invalid }), field);
  for (const elfByteLength of [0, -1, 1.5, 1048576 - 44, NaN, Infinity, '262144', null])
    assert.throws(() => api.admit({ ...input, elfByteLength }));
  assert.equal(api.admit({ ...input, elfByteLength: 1048576 - 45 }).elfByteLength, 1048576 - 45);
  let getters = 0;
  const getter = { ...input }; Object.defineProperty(getter, 'mintAddress', { get() { getters++; return key(3); }, enumerable: true });
  assert.throws(() => api.admit(getter));
  const roleGetter = { ...input.roles }; Object.defineProperty(roleGetter, 'admin', { get() { getters++; return key(4); }, enumerable: true });
  assert.throws(() => api.admit({ ...input, roles: roleGetter }));
  assert.equal(getters, 0);
  for (const invalid of [Object.create(input), null, [], undefined]) assert.throws(() => api.admit(invalid));
});

test('local_rehearsal_identity_binds_mode_canonical_endpoint_all_pins_and_authority_option', () => {
  const api = localProfileFactories(), input = localFixture(), baseline = api.admit(input).canonicalIdentity;
  assert.equal(api.admit(Object.fromEntries(Object.entries(input).reverse())).canonicalIdentity, baseline);
  assert.equal(api.admit({ ...input, rpcUrl: 'http://127.0.0.1:8899/', roles: Object.fromEntries(Object.entries(input.roles).reverse()) }).canonicalIdentity, baseline);
  assert.deepEqual(JSON.parse(baseline), [
    'flashpoint-configured-local-rehearsal-profile/v1', 'local-rehearsal', 1, 'http://127.0.0.1:8899/',
    key(1), FLASHPOINT_MARKET_PROGRAM_ADDRESS, key(2), key(3), 'a'.repeat(64), 262144, 'b'.repeat(64),
    key(4), key(5), key(6), key(7), key(8), key(9), null,
  ]);
  const changes = {
    rpcUrl: 'http://127.0.0.1:8900', expectedGenesisHash: key(11), configAddress: key(11), mintAddress: key(11),
    elfSha256: 'c'.repeat(64), elfByteLength: input.elfByteLength + 1, abiSha256: 'c'.repeat(64),
    treasuryDestination: key(11), referralVault: key(11), upgradeAuthority: key(10),
  };
  for (const [field, value] of Object.entries(changes)) assert.notEqual(api.admit({ ...input, [field]: value }).canonicalIdentity, baseline, field);
  for (const role of Object.keys(input.roles))
    assert.notEqual(api.admit({ ...input, roles: { ...input.roles, [role]: key(11) } }).canonicalIdentity, baseline, role);
  assert.notEqual(api.admit({ ...input, upgradeAuthority: key(10) }).canonicalIdentity, api.admit({ ...input, upgradeAuthority: key(11) }).canonicalIdentity);
  assert.notEqual(baseline, admit(fixture()).canonicalIdentity);
});

test('lifecycle_profile_requires_private_admission_before_any_proxy_or_getter_read', () => {
  const api = localProfileFactories(), local = api.admit(localFixture()), devnet = admit(fixture());
  assert.equal(api.lifecycle(local), local); assert.equal(api.lifecycle(devnet), devnet);
  assert.throws(() => api.require(devnet)); assert.throws(() => implementation.requireDevnetProfile(local));
  let traps = 0;
  const proxy = new Proxy(local, {
    get() { traps++; throw new Error('Caller getter must not run'); },
    getPrototypeOf() { traps++; throw new Error('Caller prototype must not run'); },
    ownKeys() { traps++; throw new Error('Caller keys must not run'); },
  });
  const revoked = Proxy.revocable(local, {}); revoked.revoke();
  const getter = Object.defineProperty({}, 'mode', { get() { traps++; throw new Error('Caller mode must not run'); }, enumerable: true });
  for (const forged of [
    { ...local }, Object.freeze({ ...local }), structuredClone(local), Object.create(local), new Proxy(local, {}),
    proxy, revoked.proxy, getter, localFixture(), undefined, null, 'local-rehearsal', 1,
  ]) { assert.throws(() => api.require(forged)); assert.throws(() => api.lifecycle(forged)); }
  assert.equal(traps, 0);
});

test('local_profile_admission_cannot_change_devnet_fixed_endpoint_authority_or_identity_bytes', () => {
  const input = fixture(), profile = admit(input);
  assert.equal(profile.canonicalIdentity, JSON.stringify([
    'flashpoint-configured-devnet-profile/v1', 1, 'https://api.devnet.solana.com', key(1),
    FLASHPOINT_MARKET_PROGRAM_ADDRESS, key(2), key(3), 'a'.repeat(64), 262144, 'b'.repeat(64),
    key(4), key(5), key(6), key(7), key(8), key(9), key(10),
  ]));
  assert.throws(() => admit(localFixture())); assert.throws(() => admit({ ...input, upgradeAuthority: null }));
});

async function currentAccountFixture() {
  const program = FLASHPOINT_MARKET_PROGRAM_ADDRESS;
  const loader = address('BPFLoaderUpgradeab1e11111111111111111111111');
  const [config, configBump] = await findConfigPda();
  const [referralVault, referralVaultBump] = await findReferralVaultPda();
  const [programData] = await getProgramDerivedAddress({ programAddress: loader, seeds: [getAddressEncoder().encode(program)] });
  const elf = new Uint8Array(64); elf.set([0x7f, 69, 76, 70, 2, 1, 1]); elf[63] = 11;
  const pins = { ...fixture(), configAddress: config, referralVault, elfByteLength: elf.length, elfSha256: await fingerprint(elf) };
  const profile = implementation.admitDevnetProfile(pins);
  const programBytes = new Uint8Array(36); new DataView(programBytes.buffer).setUint32(0, 2, true); programBytes.set(getAddressEncoder().encode(programData), 4);
  const programDataBytes = new Uint8Array(45 + elf.length);
  const view = new DataView(programDataBytes.buffer); view.setUint32(0, 3, true); view.setBigUint64(4, 7n, true);
  programDataBytes[12] = 1; programDataBytes.set(getAddressEncoder().encode(address(pins.upgradeAuthority)), 13); programDataBytes.set(elf, 45);
  const row = (accountAddress: string, owner: string, data: Uint8Array, executable = false) => ({ address: address(accountAddress), owner: address(owner), data, executable, lamports: 1n, space: data.length });
  const configBytes = new Uint8Array(getConfigEncoder().encode({ version: 1, bump: configBump, admin: address(pins.roles.admin), creatorAuthority: address(pins.roles.creatorAuthority), resolverAuthority: address(pins.roles.resolverAuthority), pauserAuthority: address(pins.roles.pauserAuthority), treasuryDestination: address(pins.treasuryDestination), usdcMint: address(pins.mintAddress), referralVault, referralVaultBump, seq: 1n, koraPaymentDestination: key(0), maxNetworkFeeMicro: 0n, reserved: new Uint8Array(128) }));
  const mintBytes = new Uint8Array(getMintEncoder().encode({ mintAuthority: null, supply: 1_000_000_000n, decimals: 6, isInitialized: true, freezeAuthority: null }));
  const tokenBytes = new Uint8Array(getTokenEncoder().encode({ mint: address(pins.mintAddress), owner: config, amount: 0n, delegate: null, state: 1, isNative: null, delegatedAmount: 0n, closeAuthority: null }));
  return { profile, pins, snapshot: { commitment: 'finalized' as const, contextSlot: 9, genesisHash: pins.expectedGenesisHash, abiSha256: pins.abiSha256, deploymentSlot: 7n, program: row(program, loader, programBytes, true), programData: row(programData, loader, programDataBytes), config: row(config, program, configBytes), mint: row(pins.mintAddress, TOKEN_PROGRAM_ADDRESS, mintBytes), referralVault: row(referralVault, TOKEN_PROGRAM_ADDRESS, tokenBytes) } };
}

type CurrentProof = { contextSlot: number; canonicalIdentity: string; accountFingerprint: string };
function accountFactories() {
  const api = accounts as unknown as {
    admitDevnetAccounts?: (profile: unknown, snapshot: unknown) => Promise<CurrentProof>;
    requireDevnetAccounts?: (proof: unknown, profile: unknown, minimum: number, config?: unknown, mint?: unknown) => CurrentProof;
  };
  assert.equal(typeof api.admitDevnetAccounts, 'function', 'Current devnet account admission is absent');
  assert.equal(typeof api.requireDevnetAccounts, 'function', 'Current devnet proof identity fence is absent');
  return { admit: api.admitDevnetAccounts!, require: api.requireDevnetAccounts! };
}

test('current_devnet_account_proof_has_exact_same_bank_bindings_and_no_origin_claim', async () => {
  const { profile, snapshot } = await currentAccountFixture(); const api = accountFactories();
  const proof = await api.admit(profile, snapshot);
  assert.equal(proof.contextSlot, 9); assert.equal(proof.canonicalIdentity, profile.canonicalIdentity);
  assert.match(proof.accountFingerprint, /^[a-f0-9]{64}$/); assert.equal(Object.isFrozen(proof), true);
  assert.equal(api.require(proof, profile, 9, snapshot.config, snapshot.mint), proof);
  for (const claim of ['complete', 'witness', 'origin', 'accounts', 'config', 'mint']) assert.equal(claim in proof, false, claim);
  const copiedConfig = structuredClone(snapshot.config), copiedMint = structuredClone(snapshot.mint);
  snapshot.config.data[0] = 0; snapshot.mint.data[0] = 1;
  assert.equal(api.require(proof, profile, 9, copiedConfig, copiedMint), proof);
  assert.throws(() => api.require(proof, profile, 9, snapshot.config, copiedMint));
  assert.throws(() => api.require(proof, profile, 9, copiedConfig, snapshot.mint));
});

test('current_devnet_proof_refuses_forged_objects_profile_and_slot_or_account_drift', async () => {
  const { profile, pins, snapshot } = await currentAccountFixture(); const api = accountFactories(), proof = await api.admit(profile, snapshot);
  let traps = 0; const proxy = new Proxy(proof, { get() { traps++; throw new Error('must not read'); } });
  const revoked = Proxy.revocable(proof, {}); revoked.revoke();
  for (const forged of [{ ...proof }, structuredClone(proof), Object.create(proof), proxy, revoked.proxy, null]) assert.throws(() => api.require(forged, profile, 9));
  assert.equal(traps, 0);
  assert.throws(() => api.require(proof, implementation.admitDevnetProfile(pins), 9));
  assert.throws(() => api.require(proof, profile, 10));
  for (const minimum of [-1, NaN, 0.5, Infinity]) assert.throws(() => api.require(proof, profile, minimum));
});

test('current_devnet_proof_captures_native_bytes_before_async_work_without_calling_iterators', async () => {
  const { profile, snapshot } = await currentAccountFixture(), api = accountFactories();
  const config = structuredClone(snapshot.config), mint = structuredClone(snapshot.mint); let iterators = 0;
  Object.defineProperty(snapshot.config.data, Symbol.iterator, { value() { iterators++; throw new Error('must not iterate caller bytes'); } });
  const pending = api.admit(profile, snapshot);
  snapshot.programData.data[45] = 0; snapshot.config.data[0] = 0; snapshot.mint.data[0] = 1;
  const proof = await pending;
  assert.equal(api.require(proof, profile, 9, config, mint), proof); assert.equal(iterators, 0);
  const next = await currentAccountFixture(); next.snapshot.config.data = new Proxy(next.snapshot.config.data, {});
  await assert.rejects(() => api.admit(next.profile, next.snapshot), /^Error: Devnet account admission refused$/);
});

test('current_devnet_admission_refuses_wrong_observation_owners_loader_and_allocation', async () => {
  const { profile, snapshot } = await currentAccountFixture(); const { admit } = accountFactories();
  const mutations: ((s: typeof snapshot) => void)[] = [
    s => { s.genesisHash = key(11); }, s => { s.abiSha256 = 'c'.repeat(64); },
    s => { s.contextSlot = 0; }, s => { s.contextSlot = 1.5; }, s => { s.deploymentSlot = 0n; }, s => { s.deploymentSlot = 10n; },
    s => { s.program.address = key(11); }, s => { s.program.owner = TOKEN_PROGRAM_ADDRESS; }, s => { s.program.executable = false; },
    s => { s.program.data[0] = 3; }, s => { s.program.data[4] = s.program.data[4]! ^ 1; }, s => { s.program.data = new Uint8Array(37); s.program.space = 37; },
    s => { s.programData.address = key(11); }, s => { s.programData.owner = TOKEN_PROGRAM_ADDRESS; }, s => { s.programData.executable = true; },
    s => { s.programData.data[0] = 2; }, s => { s.programData.data[4] = 8; }, s => { s.programData.data[12] = 0; },
    s => { s.programData.data[13] = s.programData.data[13]! ^ 1; }, s => { s.programData.data[45] = 0; }, s => { s.programData.data[108] = 12; },
    s => { s.programData.data = Uint8Array.from([...s.programData.data, 0]); s.programData.space++; },
    s => { s.programData.data = s.programData.data.slice(0, -1); s.programData.space--; },
    s => { s.config.lamports = 0n; }, s => { s.mint.space++; },
  ];
  for (const [index, mutate] of mutations.entries()) { const changed = structuredClone(snapshot); mutate(changed); await assert.rejects(() => admit(profile, changed), /Devnet account admission refused/, String(index)); }
  await assert.rejects(() => admit({ ...profile }, snapshot));
  await assert.rejects(() => admit(profile, { ...snapshot, commitment: 'confirmed' }));
  await assert.rejects(() => admit(profile, { ...snapshot, complete: true }));
  const getter = { ...snapshot }; Object.defineProperty(getter, 'genesisHash', { get() { throw new Error('getter must not run'); }, enumerable: true });
  await assert.rejects(() => admit(profile, getter), /^Error: Devnet account admission refused$/);
});

test('current_devnet_admission_checks_generated_config_roles_treasury_mint_and_referral_pdas', async () => {
  const { profile, snapshot } = await currentAccountFixture(); const { admit } = accountFactories();
  for (const field of ['admin', 'creatorAuthority', 'resolverAuthority', 'pauserAuthority', 'treasuryDestination', 'usdcMint', 'referralVault'] as const) {
    const changed = structuredClone(snapshot), config = getConfigDecoder().decode(changed.config.data);
    changed.config.data = new Uint8Array(getConfigEncoder().encode({ ...config, [field]: key(11) }));
    await assert.rejects(() => admit(profile, changed), /Devnet account admission refused/, field);
  }
  for (const patch of [{ bump: 0 }, { referralVaultBump: 0 }, { version: 2 }, { seq: 0n }, { reserved: new Uint8Array(128).fill(1) }, { koraPaymentDestination: key(11) }, { maxNetworkFeeMicro: 1n }]) {
    const changed = structuredClone(snapshot), config = getConfigDecoder().decode(changed.config.data);
    changed.config.data = new Uint8Array(getConfigEncoder().encode({ ...config, ...patch })); await assert.rejects(() => admit(profile, changed));
  }
  for (const row of ['config', 'mint', 'referralVault'] as const) {
    const changed = structuredClone(snapshot); changed[row].address = key(11); await assert.rejects(() => admit(profile, changed));
    changed[row] = structuredClone(snapshot[row]); changed[row].owner = key(11); await assert.rejects(() => admit(profile, changed));
  }
});

test('current_devnet_admission_requires_canonical_revoked_classic_supply_and_safe_referral_vault', async () => {
  const { profile, snapshot } = await currentAccountFixture(); const { admit } = accountFactories();
  for (const patch of [{ supply: 999_999_999n }, { supply: 1_000_000_001n }, { decimals: 9 }, { isInitialized: false }, { mintAuthority: key(11) }, { freezeAuthority: key(11) }]) {
    const changed = structuredClone(snapshot); changed.mint.data = new Uint8Array(getMintEncoder().encode({ mintAuthority: null, supply: 1_000_000_000n, decimals: 6, isInitialized: true, freezeAuthority: null, ...patch }));
    await assert.rejects(() => admit(profile, changed));
  }
  for (const patch of [{ mint: key(11) }, { owner: key(11) }, { state: 2 }, { delegate: key(11) }, { isNative: 1n }, { delegatedAmount: 1n }, { closeAuthority: key(11) }]) {
    const changed = structuredClone(snapshot); changed.referralVault.data = new Uint8Array(getTokenEncoder().encode({ mint: snapshot.mint.address, owner: snapshot.config.address, amount: 0n, delegate: null, state: 1, isNative: null, delegatedAmount: 0n, closeAuthority: null, ...patch }));
    await assert.rejects(() => admit(profile, changed));
  }
  for (const row of ['mint', 'referralVault'] as const) {
    const changed = structuredClone(snapshot); changed[row].data[row === 'mint' ? 0 : 4] = row === 'mint' ? 2 : 1; await assert.rejects(() => admit(profile, changed));
    changed[row].data = Uint8Array.from([...snapshot[row].data, 0]); changed[row].space++; await assert.rejects(() => admit(profile, changed));
  }
});

async function currentLocalAccountFixture(upgradeAuthority: string | null = null) {
  const { pins, snapshot } = await currentAccountFixture();
  const profile = implementation.admitLocalRehearsalProfile({ ...pins, rpcUrl: 'http://127.0.0.1:8899', upgradeAuthority });
  snapshot.deploymentSlot = 0n;
  new DataView(snapshot.programData.data.buffer).setBigUint64(4, 0n, true);
  snapshot.programData.data[12] = upgradeAuthority === null ? 0 : 1;
  snapshot.programData.data.fill(0, 13, 45);
  if (upgradeAuthority !== null) snapshot.programData.data.set(getAddressEncoder().encode(address(upgradeAuthority)), 13);
  return { profile, pins, snapshot };
}

function localAccountFactories() {
  const api = accounts as unknown as {
    admitLocalRehearsalAccounts?: (profile: unknown, snapshot: unknown) => Promise<CurrentProof>;
    requireLocalRehearsalAccounts?: (proof: unknown, profile: unknown, minimum: number, config?: unknown, mint?: unknown) => CurrentProof;
  };
  assert.equal(typeof api.admitLocalRehearsalAccounts, 'function', 'Current local rehearsal account admission is absent');
  assert.equal(typeof api.requireLocalRehearsalAccounts, 'function', 'Current local rehearsal proof identity fence is absent');
  assert.equal((sdk as unknown as typeof api).admitLocalRehearsalAccounts, api.admitLocalRehearsalAccounts);
  assert.equal((sdk as unknown as typeof api).requireLocalRehearsalAccounts, api.requireLocalRehearsalAccounts);
  return { admit: api.admitLocalRehearsalAccounts!, require: api.requireLocalRehearsalAccounts! };
}

test('current_local_rehearsal_accounts_accept_native_zero_deployment_and_actual_authority_option', async () => {
  const api = localAccountFactories();
  for (const authority of [null, key(10)]) {
    const { profile, snapshot } = await currentLocalAccountFixture(authority);
    const proof = await api.admit(profile, snapshot);
    assert.equal(proof.contextSlot, 9); assert.equal(proof.canonicalIdentity, profile.canonicalIdentity);
    assert.match(proof.accountFingerprint, /^[a-f0-9]{64}$/); assert.equal(Object.isFrozen(proof), true);
    assert.equal(api.require(proof, profile, 9, snapshot.config, snapshot.mint), proof);
    for (const claim of ['complete', 'witness', 'origin', 'accounts', 'config', 'mint', 'history']) assert.equal(claim in proof, false);
  }
});

test('current_local_and_devnet_accounts_use_disjoint_private_profiles_proofs_and_domains', async () => {
  const local = await currentLocalAccountFixture(), devnet = await currentAccountFixture();
  const api = localAccountFactories(), external = accountFactories();
  const proof = await api.admit(local.profile, local.snapshot), devnetProof = await external.admit(devnet.profile, devnet.snapshot);
  await assert.rejects(() => api.admit(devnet.profile, local.snapshot));
  await assert.rejects(() => external.admit(local.profile, local.snapshot));
  assert.throws(() => api.require(devnetProof, local.profile, 9));
  assert.throws(() => external.require(proof, devnet.profile, 9));
  assert.notEqual(proof.accountFingerprint, devnetProof.accountFingerprint);
  const { snapshot } = await currentLocalAccountFixture(key(10));
  await assert.rejects(() => external.admit(devnet.profile, snapshot));
  const zeroExternal = structuredClone(devnet.snapshot); zeroExternal.programData.data[12] = 0; zeroExternal.programData.data.fill(0, 13, 45);
  await assert.rejects(() => external.admit(devnet.profile, zeroExternal));
});

test('current_local_proof_requires_private_identity_safe_context_floor_and_exact_quote_bytes', async () => {
  const { profile, pins, snapshot } = await currentLocalAccountFixture(), api = localAccountFactories();
  const proof = await api.admit(profile, snapshot);
  let traps = 0;
  const proxy = new Proxy(proof, { get() { traps++; throw new Error('must not read'); } });
  const revoked = Proxy.revocable(proof, {}); revoked.revoke();
  for (const forged of [{ ...proof }, structuredClone(proof), Object.create(proof), proxy, revoked.proxy, null]) assert.throws(() => api.require(forged, profile, 9));
  const profileProxy = new Proxy(profile, { get() { traps++; throw new Error('must not read'); } });
  await assert.rejects(() => api.admit(profileProxy, snapshot));
  assert.throws(() => api.require(proof, profileProxy, 9));
  assert.equal(traps, 0);
  assert.throws(() => api.require(proof, implementation.admitLocalRehearsalProfile({ ...pins, rpcUrl: 'http://127.0.0.1:8899', upgradeAuthority: null }), 9));
  for (const minimum of [10, -1, NaN, 0.5, Infinity, Number.MAX_SAFE_INTEGER + 1]) assert.throws(() => api.require(proof, profile, minimum));
  assert.throws(() => api.require(proof, profile, 9, snapshot.config));
  assert.throws(() => api.require(proof, profile, 9, undefined, snapshot.mint));
  const config = structuredClone(snapshot.config), mint = structuredClone(snapshot.mint);
  snapshot.config.data[0] = 0; snapshot.mint.data[0] = 1;
  assert.equal(api.require(proof, profile, 9, config, mint), proof);
  assert.throws(() => api.require(proof, profile, 9, snapshot.config, mint));
  assert.throws(() => api.require(proof, profile, 9, config, snapshot.mint));
});

test('current_local_accounts_capture_bytes_before_async_work_and_refuse_accessor_observations', async () => {
  const { profile, snapshot } = await currentLocalAccountFixture(), api = localAccountFactories();
  const config = structuredClone(snapshot.config), mint = structuredClone(snapshot.mint); let reads = 0;
  Object.defineProperty(snapshot.config.data, Symbol.iterator, { value() { reads++; throw new Error('must not iterate caller bytes'); } });
  const pending = api.admit(profile, snapshot);
  snapshot.programData.data[45] = 0; snapshot.config.data[0] = 0; snapshot.mint.data[0] = 1;
  assert.equal(api.require(await pending, profile, 9, config, mint).contextSlot, 9); assert.equal(reads, 0);
  const next = await currentLocalAccountFixture();
  const getter = { ...next.snapshot }; Object.defineProperty(getter, 'genesisHash', { get() { reads++; throw new Error('getter'); }, enumerable: true });
  await assert.rejects(() => api.admit(next.profile, getter), /^Error: Local rehearsal account admission refused$/);
  const accountGetter = { ...next.snapshot.config }; Object.defineProperty(accountGetter, 'data', { get() { reads++; throw new Error('getter'); }, enumerable: true });
  await assert.rejects(() => api.admit(next.profile, { ...next.snapshot, config: accountGetter }));
  assert.equal(reads, 0);
  next.snapshot.config.data = new Proxy(next.snapshot.config.data, {});
  await assert.rejects(() => api.admit(next.profile, next.snapshot));
});

test('current_local_accounts_refuse_nonzero_deployment_noncanonical_none_and_authority_drift', async () => {
  const api = localAccountFactories();
  for (const authority of [null, key(10)]) {
    const { profile, snapshot } = await currentLocalAccountFixture(authority);
    const mutations: ((s: typeof snapshot) => void)[] = [
      s => { s.deploymentSlot = 1n; new DataView(s.programData.data.buffer).setBigUint64(4, 1n, true); },
      s => { s.deploymentSlot = -1n; }, s => { s.programData.data[4] = 1; },
      s => { s.programData.data[12] = authority === null ? 1 : 0; },
      s => { s.programData.data[12] = 2; }, s => { s.programData.data[13] = s.programData.data[13]! ^ 1; },
    ];
    for (const [index, mutate] of mutations.entries()) { const changed = structuredClone(snapshot); mutate(changed); await assert.rejects(() => api.admit(profile, changed), /Local rehearsal account admission refused/, String(index)); }
  }
});

test('current_local_accounts_retain_finalized_genesis_loader_elf_pda_and_bounded_plain_data_controls', async () => {
  const { profile, snapshot } = await currentLocalAccountFixture(), api = localAccountFactories();
  const mutations: ((s: typeof snapshot) => void)[] = [
    s => { s.genesisHash = key(11); }, s => { s.abiSha256 = 'c'.repeat(64); },
    s => { s.contextSlot = 0; }, s => { s.contextSlot = -1; }, s => { s.contextSlot = 1.5; }, s => { s.contextSlot = Number.MAX_SAFE_INTEGER + 1; },
    s => { s.program.address = key(11); }, s => { s.program.owner = TOKEN_PROGRAM_ADDRESS; }, s => { s.program.executable = false; },
    s => { s.program.data[0] = 3; }, s => { s.program.data[4] = s.program.data[4]! ^ 1; },
    s => { s.programData.address = key(11); }, s => { s.programData.owner = TOKEN_PROGRAM_ADDRESS; }, s => { s.programData.executable = true; },
    s => { s.programData.data[0] = 2; }, s => { s.programData.data[45] = 0; }, s => { s.programData.data[108] = 12; },
    s => { s.programData.data = Uint8Array.from([...s.programData.data, 0]); s.programData.space++; },
    s => { s.config.lamports = 0n; }, s => { s.config.lamports = 1n << 64n; }, s => { s.mint.space++; },
    s => { s.config.data = new Uint8Array(1_048_577); s.config.space = s.config.data.length; },
  ];
  for (const [index, mutate] of mutations.entries()) { const changed = structuredClone(snapshot); mutate(changed); await assert.rejects(() => api.admit(profile, changed), /Local rehearsal account admission refused/, String(index)); }
  for (const row of ['config', 'mint', 'referralVault'] as const) {
    const changed = structuredClone(snapshot); changed[row].address = key(11); await assert.rejects(() => api.admit(profile, changed));
    changed[row] = structuredClone(snapshot[row]); changed[row].owner = key(11); await assert.rejects(() => api.admit(profile, changed));
  }
  for (const changed of [{ ...snapshot, commitment: 'confirmed' }, { ...snapshot, complete: true }, Object.create(snapshot)]) await assert.rejects(() => api.admit(profile, changed));
});

test('current_local_accounts_retain_canonical_config_roles_and_revoked_classic_supply_vault_controls', async () => {
  const { profile, snapshot } = await currentLocalAccountFixture(), api = localAccountFactories();
  for (const field of ['admin', 'creatorAuthority', 'resolverAuthority', 'pauserAuthority', 'treasuryDestination', 'usdcMint', 'referralVault'] as const) {
    const changed = structuredClone(snapshot), config = getConfigDecoder().decode(changed.config.data);
    changed.config.data = new Uint8Array(getConfigEncoder().encode({ ...config, [field]: key(11) })); await assert.rejects(() => api.admit(profile, changed), /Local rehearsal account admission refused/, field);
  }
  for (const patch of [{ bump: 0 }, { referralVaultBump: 0 }, { version: 2 }, { seq: 0n }, { reserved: new Uint8Array(128).fill(1) }, { koraPaymentDestination: key(11) }, { maxNetworkFeeMicro: 1n }]) {
    const changed = structuredClone(snapshot), config = getConfigDecoder().decode(changed.config.data);
    changed.config.data = new Uint8Array(getConfigEncoder().encode({ ...config, ...patch })); await assert.rejects(() => api.admit(profile, changed));
  }
  for (const patch of [{ supply: 999_999_999n }, { supply: 1_000_000_001n }, { decimals: 9 }, { isInitialized: false }, { mintAuthority: key(11) }, { freezeAuthority: key(11) }]) {
    const changed = structuredClone(snapshot); changed.mint.data = new Uint8Array(getMintEncoder().encode({ mintAuthority: null, supply: 1_000_000_000n, decimals: 6, isInitialized: true, freezeAuthority: null, ...patch })); await assert.rejects(() => api.admit(profile, changed));
  }
  for (const patch of [{ mint: key(11) }, { owner: key(11) }, { state: 2 }, { delegate: key(11) }, { isNative: 1n }, { delegatedAmount: 1n }, { closeAuthority: key(11) }]) {
    const changed = structuredClone(snapshot); changed.referralVault.data = new Uint8Array(getTokenEncoder().encode({ mint: snapshot.mint.address, owner: snapshot.config.address, amount: 0n, delegate: null, state: 1, isNative: null, delegatedAmount: 0n, closeAuthority: null, ...patch })); await assert.rejects(() => api.admit(profile, changed));
  }
  for (const row of ['config', 'mint', 'referralVault'] as const) {
    const changed = structuredClone(snapshot); changed[row].data = Uint8Array.from([...changed[row].data, 0]); changed[row].space++; await assert.rejects(() => api.admit(profile, changed));
  }
  for (const row of ['mint', 'referralVault'] as const) {
    const changed = structuredClone(snapshot); changed[row].data[row === 'mint' ? 0 : 4] = row === 'mint' ? 2 : 1; await assert.rejects(() => api.admit(profile, changed));
  }
});

// Public synthetic post-revoke bytes: inactive COption bodies are retained by SPL.
const retainedOptions = [
  ['mintAuthority', 'mint', 0, 36], ['freezeAuthority', 'mint', 46, 82],
  ['delegate', 'referralVault', 72, 108], ['nativeReserve', 'referralVault', 109, 121],
  ['closeAuthority', 'referralVault', 129, 165],
] as const;
for (const mode of ['devnet', 'local'] as const) {
  for (const [name, row, tag, end] of retainedOptions) {
    test(`current_${mode}_accounts_accept_retained_none_${name}_and_bind_raw_proof`, async () => {
      const { profile, snapshot } = mode === 'devnet' ? await currentAccountFixture() : await currentLocalAccountFixture();
      const api = mode === 'devnet' ? accountFactories() : localAccountFactories();
      const zeroProof = await api.admit(profile, snapshot);
      snapshot[row].data.fill(8, tag + 4, end);
      const original = structuredClone(snapshot), proof = await api.admit(profile, snapshot);
      assert.notEqual(proof.accountFingerprint, zeroProof.accountFingerprint);
      assert.deepEqual(snapshot, original);
      assert.equal(api.require(proof, profile, 9, snapshot.config, snapshot.mint), proof);
      if (row === 'mint') {
        assert.throws(() => api.require(zeroProof, profile, 9, snapshot.config, snapshot.mint));
        snapshot.mint.data[tag + 4] = snapshot.mint.data[tag + 4]! ^ 1;
        assert.throws(() => api.require(proof, profile, 9, snapshot.config, snapshot.mint));
        assert.equal(api.require(proof, profile, 9, original.config, original.mint), proof);
      }
    });
  }
  test(`current_${mode}_accounts_refuse_malformed_raw_coption_tags_and_flags_with_retained_bodies`, async () => {
    const { profile, snapshot } = mode === 'devnet' ? await currentAccountFixture() : await currentLocalAccountFixture();
    const api = mode === 'devnet' ? accountFactories() : localAccountFactories();
    for (const [, row, tag, end] of retainedOptions) snapshot[row].data.fill(8, tag + 4, end);
    for (const [name, row, tag] of retainedOptions) {
      for (const value of [1, 2, 256, 1 << 24]) {
        const bad = structuredClone(snapshot);
        new DataView(bad[row].data.buffer).setUint32(tag, value, true);
        await assert.rejects(() => api.admit(profile, bad), /admission refused/, `${name} tag ${value}`);
      }
    }
    for (const [row, offset, value] of [['mint', 45, 2], ['referralVault', 108, 3]] as const) {
      const bad = structuredClone(snapshot); bad[row].data[offset] = value;
      await assert.rejects(() => api.admit(profile, bad), /admission refused/);
    }
    for (const row of ['mint', 'referralVault'] as const) {
      const bad = structuredClone(snapshot); bad[row].executable = true;
      await assert.rejects(() => api.admit(profile, bad), /admission refused/);
      bad[row].executable = false; bad[row].data = bad[row].data.slice(0, -1); bad[row].space--;
      await assert.rejects(() => api.admit(profile, bad), /admission refused/);
    }
  });
}

test('confirmed_local_quote_factory_has_private_identity_and_cannot_admit_finalized_financial_reads',async()=>{
 const {profile,snapshot}=await currentLocalAccountFixture(),quote=await accounts.admitLocalRehearsalQuoteAccounts(profile,{...snapshot,commitment:'confirmed'});
 assert.equal(accounts.requireLocalRehearsalQuoteAccounts(quote,profile,9,snapshot.config,snapshot.mint),quote);
 assert.throws(()=>accounts.requireLocalRehearsalAccounts(quote,profile,9));
 const finalized=await accounts.admitLocalRehearsalAccounts(profile,snapshot);
 assert.throws(()=>accounts.requireLocalRehearsalQuoteAccounts(finalized,profile,9));
 assert.throws(()=>accounts.requireLocalRehearsalQuoteAccounts({...quote},profile,9));
 await assert.rejects(()=>accounts.admitLocalRehearsalQuoteAccounts(profile,{...snapshot,commitment:'finalized'} as never));
 await assert.rejects(()=>accounts.admitLocalRehearsalAccounts(profile,{...snapshot,commitment:'confirmed'} as never));
});
test('confirmed_quote_factory_keeps_native_elf_roles_and_exact_config_bytes_load_bearing',async()=>{
 const {profile,snapshot}=await currentLocalAccountFixture();
 for(const row of ['programData','config','mint'] as const){const changed=structuredClone(snapshot);const offset=row==='mint'?44:changed[row].data.length-1;changed[row].data[offset]=changed[row].data[offset]!^1;await assert.rejects(()=>accounts.admitLocalRehearsalQuoteAccounts(profile,{...changed,commitment:'confirmed'}));}
 const quote=await accounts.admitLocalRehearsalQuoteAccounts(profile,{...snapshot,commitment:'confirmed'});
 const changed={...snapshot.config,data:new Uint8Array(snapshot.config.data)};changed.data[8]=changed.data[8]!^1;
 assert.throws(()=>accounts.requireLocalRehearsalQuoteAccounts(quote,profile,9,changed,snapshot.mint));
 assert.throws(()=>accounts.requireLocalRehearsalQuoteAccounts(quote,profile,10,snapshot.config,snapshot.mint));
});


function confirmedDevnetAccountFactories() {
 const api=accounts as unknown as {
  admitDevnetQuoteAccounts?:(profile:unknown,snapshot:unknown)=>Promise<CurrentProof>;
  requireDevnetQuoteAccounts?:(proof:unknown,profile:unknown,minimum:number,config?:unknown,mint?:unknown)=>CurrentProof;
 };
 assert.equal(typeof api.admitDevnetQuoteAccounts,'function','Confirmed devnet account admission is absent');
 assert.equal(typeof api.requireDevnetQuoteAccounts,'function','Confirmed devnet proof identity fence is absent');
 return {admit:api.admitDevnetQuoteAccounts!,require:api.requireDevnetQuoteAccounts!};
}
test('confirmed_devnet_accounts_have_separate_private_identity_and_commitment_domain',async()=>{
 const {profile,snapshot}=await currentAccountFixture(),api=confirmedDevnetAccountFactories();
 const proof=await api.admit(profile,{...snapshot,commitment:'confirmed'}),finalized=await accounts.admitDevnetAccounts(profile,snapshot);
 assert.equal(api.require(proof,profile,9,snapshot.config,snapshot.mint),proof);
 assert.equal(Object.isFrozen(proof),true);assert.notEqual(proof.accountFingerprint,finalized.accountFingerprint);
 assert.throws(()=>accounts.requireDevnetAccounts(proof,profile,9));assert.throws(()=>api.require(finalized,profile,9));
 await assert.rejects(()=>api.admit(profile,snapshot));
 await assert.rejects(()=>accounts.admitDevnetAccounts(profile,{...snapshot,commitment:'confirmed'} as never));
 const local=await currentLocalAccountFixture(),localProof=await accounts.admitLocalRehearsalQuoteAccounts(local.profile,{...local.snapshot,commitment:'confirmed'});
 assert.throws(()=>api.require(localProof,profile,9));assert.throws(()=>accounts.requireLocalRehearsalQuoteAccounts(proof,local.profile,9));
 await assert.rejects(()=>api.admit(local.profile,{...snapshot,commitment:'confirmed'}));
 const again=implementation.admitDevnetProfile((await currentAccountFixture()).pins);
 assert.throws(()=>api.require(proof,again,9));
 for(const claim of ['complete','witness','origin','accounts','config','mint'])assert.equal(claim in proof,false);
});
test('confirmed_devnet_accounts_refuse_unoriginal_objects_without_reading_their_fields',async()=>{
 const {profile,snapshot}=await currentAccountFixture(),api=confirmedDevnetAccountFactories(),proof=await api.admit(profile,{...snapshot,commitment:'confirmed'});
 let reads=0;const poisoned=new Proxy(proof,{get(){reads++;throw Error('must not read');}}),revoked=Proxy.revocable(proof,{});revoked.revoke();
 const getter=Object.defineProperty({},'contextSlot',{enumerable:true,get(){reads++;throw Error('must not read');}});
 for(const fake of [{...proof},structuredClone(proof),Object.create(proof),new Proxy(proof,{}),poisoned,revoked.proxy,getter,null])assert.throws(()=>api.require(fake,profile,9));
 const badProfile=new Proxy(profile,{get(){reads++;throw Error('must not read');}}),revokedProfile=Proxy.revocable(profile,{});revokedProfile.revoke();
 for(const fake of [{...profile},structuredClone(profile),Object.create(profile),new Proxy(profile,{}),badProfile,revokedProfile.proxy]){
  await assert.rejects(()=>api.admit(fake,{...snapshot,commitment:'confirmed'}));assert.throws(()=>api.require(proof,fake,9));
 }
 assert.equal(reads,0);
 for(const minimum of [10,-1,NaN,.5,Infinity,Number.MAX_SAFE_INTEGER+1])assert.throws(()=>api.require(proof,profile,minimum));
});
test('confirmed_devnet_accounts_keep_all_current_elf_authority_config_mint_and_slot_checks',async()=>{
 const {profile,snapshot}=await currentAccountFixture(),api=confirmedDevnetAccountFactories();
 const mutations:[string,(s:typeof snapshot)=>void][]=[
  ['slot',s=>{s.contextSlot=6;}],['genesis',s=>{s.genesisHash=key(90);}],['abi',s=>{s.abiSha256='c'.repeat(64);}],
  ['deployment',s=>{s.deploymentSlot=0n;}],['loader',s=>{s.program.owner=key(90);}],['executable',s=>{s.program.executable=false;}],
  ['elf',s=>{s.programData.data[s.programData.data.length-1]=s.programData.data[s.programData.data.length-1]!^1;}],['authority',s=>{s.programData.data[13]=s.programData.data[13]!^1;}],
  ['config',s=>{const c=getConfigDecoder().decode(s.config.data);s.config.data=new Uint8Array(getConfigEncoder().encode({...c,admin:key(90)}));}],
  ['mint',s=>{s.mint.data=new Uint8Array(getMintEncoder().encode({mintAuthority:key(90),supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}));}],
  ['supply',s=>{s.mint.data=new Uint8Array(getMintEncoder().encode({mintAuthority:null,supply:999_999_999n,decimals:6,isInitialized:true,freezeAuthority:null}));}],
 ];
 for(const [name,mutate] of mutations){const changed=structuredClone(snapshot);mutate(changed);await assert.rejects(()=>api.admit(profile,{...changed,commitment:'confirmed'}),/Confirmed devnet quote account admission refused/,name);}
 const proof=await api.admit(profile,{...snapshot,commitment:'confirmed'}),config=structuredClone(snapshot.config),mint=structuredClone(snapshot.mint);
 config.data[config.data.length-1]=config.data[config.data.length-1]!^1;mint.data[44]=mint.data[44]!^1;
 assert.throws(()=>api.require(proof,profile,9,config,snapshot.mint));assert.throws(()=>api.require(proof,profile,9,snapshot.config,mint));
 assert.throws(()=>api.require(proof,profile,9,snapshot.config));assert.throws(()=>api.require(proof,profile,9,undefined,snapshot.mint));
});
test('confirmed_devnet_accounts_capture_bytes_before_pda_and_hash_awaits',async()=>{
 const {profile,snapshot}=await currentAccountFixture(),api=confirmedDevnetAccountFactories(),config=structuredClone(snapshot.config),mint=structuredClone(snapshot.mint);
 const pending=api.admit(profile,{...snapshot,commitment:'confirmed'});snapshot.config.data[0]=snapshot.config.data[0]!^1;snapshot.mint.data[44]=snapshot.mint.data[44]!^1;
 assert.equal(api.require(await pending,profile,9,config,mint).contextSlot,9);
});

test('wallet_chain_names_devnet_by_cluster_and_local_validators_by_genesis', () => {
  const devnet = admit({ ...fixture(), expectedGenesisHash: implementation.DEVNET_GENESIS_HASH });
  assert.equal(implementation.walletChain(devnet), 'solana:devnet');
  const { upgradeAuthority, ...pins } = fixture();
  const local = implementation.admitLocalRehearsalProfile({ ...pins, rpcUrl: 'http://127.0.0.1:8899', upgradeAuthority });
  assert.equal(implementation.walletChain(local), `solana:${local.expectedGenesisHash}`);
  const localOnDevnetGenesis = implementation.admitLocalRehearsalProfile({
    ...pins, rpcUrl: 'http://127.0.0.1:8899', upgradeAuthority, expectedGenesisHash: implementation.DEVNET_GENESIS_HASH });
  assert.equal(implementation.walletChain(localOnDevnetGenesis), `solana:${implementation.DEVNET_GENESIS_HASH}`);
});

test('wallet_chain_refuses_a_devnet_profile_off_the_devnet_genesis_and_unadmitted_profiles', () => {
  assert.throws(() => implementation.walletChain(admit(fixture())), /Devnet wallet chain requires the Solana devnet genesis/);
  assert.throws(() => implementation.walletChain({ ...fixture(), mode: 'devnet', expectedGenesisHash: implementation.DEVNET_GENESIS_HASH }),
    /Configured lifecycle profile refused/);
  assert.throws(() => implementation.walletChain(null), /Configured lifecycle profile refused/);
});

