/** Explicit SDK configuration. Provider boundaries must never use ambient clusters. */
import { address, getAddressDecoder, getAddressEncoder } from '@solana/kit';
import { FLASHPOINT_MARKET_PROGRAM_ADDRESS } from './generated/programs/flashpointMarket.js';

export function localhostRpc(value: string): string {
  if (typeof value !== 'string' || !/^https?:\/\/(?:127\.0\.0\.1|\[::1\])(?::[1-9][0-9]{0,4})?\/?$/.test(value)) throw new Error('Literal localhost RPC required');
  const url = new URL(value);
  if (!['http:', 'https:'].includes(url.protocol) || !['127.0.0.1', '[::1]'].includes(url.hostname) || url.username || url.password || url.search || url.hash || url.pathname !== '/') throw new Error('Literal localhost RPC required');
  return url.toString();
}

export const DEVNET_RPC_URL = 'https://api.devnet.solana.com';
/** Genesis hash of Solana devnet; wallets name this cluster `solana:devnet`, not by its genesis. */
export const DEVNET_GENESIS_HASH = 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG';

export type DevnetProfileInput = Readonly<{
  schemaVersion: 1;
  rpcUrl: string;
  expectedGenesisHash: string;
  programAddress: string;
  configAddress: string;
  mintAddress: string;
  elfSha256: string;
  elfByteLength: number;
  abiSha256: string;
  roles: Readonly<{
    admin: string;
    creatorAuthority: string;
    resolverAuthority: string;
    pauserAuthority: string;
  }>;
  treasuryDestination: string;
  referralVault: string;
  upgradeAuthority: string;
}>;

const configuredDevnetProfile: unique symbol = Symbol('Configured devnet profile');
const admittedDevnetProfiles = new WeakSet<object>();
export type DevnetProfile = DevnetProfileInput & Readonly<{
  mode: 'devnet';
  canonicalIdentity: string;
  [configuredDevnetProfile]: true;
}>;

export type LocalRehearsalProfileInput = Omit<DevnetProfileInput, 'upgradeAuthority'> & Readonly<{
  upgradeAuthority: string | null;
}>;
const configuredLocalRehearsalProfile: unique symbol = Symbol('Configured local rehearsal profile');
const admittedLocalRehearsalProfiles = new WeakSet<object>();
export type LocalRehearsalProfile = LocalRehearsalProfileInput & Readonly<{
  mode: 'local-rehearsal';
  canonicalIdentity: string;
  [configuredLocalRehearsalProfile]: true;
}>;
export type LifecycleProfile = DevnetProfile | LocalRehearsalProfile;

const profileFields = [
  'schemaVersion', 'rpcUrl', 'expectedGenesisHash', 'programAddress', 'configAddress', 'mintAddress',
  'elfSha256', 'elfByteLength', 'abiSha256', 'roles', 'treasuryDestination', 'referralVault', 'upgradeAuthority',
] as const;
const roleFields = ['admin', 'creatorAuthority', 'resolverAuthority', 'pauserAuthority'] as const;

function refuseProfile(): never { throw new Error('Configured devnet profile refused'); }

/** Require the exact admitted configuration object without reading caller-owned fields. */
export function requireDevnetProfile(value: unknown): DevnetProfile {
  if (value === null || typeof value !== 'object' || !admittedDevnetProfiles.has(value)) refuseProfile();
  return value as DevnetProfile;
}

/** Require the exact admitted local configuration without reading caller-owned fields. */
export function requireLocalRehearsalProfile(value: unknown): LocalRehearsalProfile {
  if (value === null || typeof value !== 'object' || !admittedLocalRehearsalProfiles.has(value))
    throw new Error('Configured local rehearsal profile refused');
  return value as LocalRehearsalProfile;
}

/** Check private admission before selecting a lifecycle transport or reading its pins. */
export function requireLifecycleProfile(value: unknown): LifecycleProfile {
  if (value === null || typeof value !== 'object' ||
      (!admittedDevnetProfiles.has(value) && !admittedLocalRehearsalProfiles.has(value)))
    throw new Error('Configured lifecycle profile refused');
  return value as LifecycleProfile;
}

/** Copy only exact data properties, without invoking caller-owned accessors. */
function dataFields(value: unknown, fields: readonly string[]): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) refuseProfile();
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) refuseProfile();
  const descriptors = Object.getOwnPropertyDescriptors(value);
  const keys = Reflect.ownKeys(descriptors);
  if (keys.length !== fields.length || keys.some(key => typeof key !== 'string' || !fields.includes(key))) refuseProfile();
  return Object.fromEntries(fields.map(field => {
    const descriptor = descriptors[field];
    if (!descriptor || !('value' in descriptor) || !descriptor.enumerable) refuseProfile();
    return [field, descriptor.value];
  }));
}

function publicBinding(value: unknown): void {
  if (typeof value !== 'string') refuseProfile();
  try {
    const bytes = getAddressEncoder().encode(address(value));
    if (getAddressDecoder().decode(bytes) !== value) refuseProfile();
  } catch { refuseProfile(); }
}

/**
 * Admit supplied expected configuration, without RPC calls or on-chain proof.
 * Runtime admission must independently compare these pins before accepting an intent.
 */
function checkedProfileBindings(input: unknown, authorityMayBeAbsent: boolean): {
  values: Record<string, unknown>; roles: Record<string, unknown>;
} {
  const values = dataFields(input, profileFields);
  const roles = dataFields(values.roles, roleFields);
  if (values.schemaVersion !== 1 || values.programAddress !== FLASHPOINT_MARKET_PROGRAM_ADDRESS) refuseProfile();
  for (const field of ['expectedGenesisHash', 'programAddress', 'configAddress', 'mintAddress', 'treasuryDestination', 'referralVault']) publicBinding(values[field]);
  if (!authorityMayBeAbsent || values.upgradeAuthority !== null) publicBinding(values.upgradeAuthority);
  for (const role of roleFields) publicBinding(roles[role]);
  for (const field of ['elfSha256', 'abiSha256']) {
    const digest = values[field];
    if (typeof digest !== 'string' || !/^[a-f0-9]{64}$/.test(digest)) refuseProfile();
  }
  // The native loader prefix and the whole ELF must fit the public account cap.
  if (typeof values.elfByteLength !== 'number' || !Number.isInteger(values.elfByteLength) || values.elfByteLength <= 0 || values.elfByteLength > 1024 * 1024 - 45) refuseProfile();
  return { values, roles };
}

/**
 * The Wallet Standard chain an admitted profile's wallet must list. A local validator is named by
 * its genesis; devnet by `solana:devnet`, only when the profile pins the real devnet genesis
 * (the RPC genesis is admitted separately before any wallet exists).
 */
export function walletChain(value: unknown): `solana:${string}` {
  const profile = requireLifecycleProfile(value);
  if (profile.mode === 'devnet') {
    if (profile.expectedGenesisHash !== DEVNET_GENESIS_HASH) throw new Error('Devnet wallet chain requires the Solana devnet genesis');
    return 'solana:devnet';
  }
  return `solana:${profile.expectedGenesisHash}`;
}

/** Expected devnet pins only; current accounts and external origin require separate proofs. */
export function admitDevnetProfile(input: unknown): DevnetProfile {
  const { values, roles } = checkedProfileBindings(input, false);
  if (values.rpcUrl !== DEVNET_RPC_URL) refuseProfile();
  const bindings = values as unknown as DevnetProfileInput;
  const frozenRoles = Object.freeze(roles) as DevnetProfileInput['roles'];
  // Fixed positional fields keep the identity independent of caller key order.
  const canonicalIdentity = JSON.stringify([
    'flashpoint-configured-devnet-profile/v1', bindings.schemaVersion, bindings.rpcUrl,
    bindings.expectedGenesisHash, bindings.programAddress, bindings.configAddress, bindings.mintAddress,
    bindings.elfSha256, bindings.elfByteLength, bindings.abiSha256,
    ...roleFields.map(role => frozenRoles[role]), bindings.treasuryDestination,
    bindings.referralVault, bindings.upgradeAuthority,
  ]);
  const profile = Object.freeze({
    ...bindings, roles: frozenRoles, mode: 'devnet', canonicalIdentity, [configuredDevnetProfile]: true as const,
  });
  admittedDevnetProfiles.add(profile);
  return profile;
}

/** Expected local pins only; this configuration never proves controlled genesis or accounts. */
export function admitLocalRehearsalProfile(input: unknown): LocalRehearsalProfile {
  try {
    const { values, roles } = checkedProfileBindings(input, true);
    if (typeof values.rpcUrl !== 'string') throw new Error('Literal localhost RPC required');
    const bindings = { ...values, rpcUrl: localhostRpc(values.rpcUrl) } as unknown as LocalRehearsalProfileInput;
    const frozenRoles = Object.freeze(roles) as LocalRehearsalProfileInput['roles'];
    const canonicalIdentity = JSON.stringify([
      'flashpoint-configured-local-rehearsal-profile/v1', 'local-rehearsal', bindings.schemaVersion, bindings.rpcUrl,
      bindings.expectedGenesisHash, bindings.programAddress, bindings.configAddress, bindings.mintAddress,
      bindings.elfSha256, bindings.elfByteLength, bindings.abiSha256,
      ...roleFields.map(role => frozenRoles[role]), bindings.treasuryDestination,
      bindings.referralVault, bindings.upgradeAuthority,
    ]);
    const profile = Object.freeze({
      ...bindings, roles: frozenRoles, mode: 'local-rehearsal', canonicalIdentity,
      [configuredLocalRehearsalProfile]: true as const,
    });
    admittedLocalRehearsalProfiles.add(profile);
    return profile;
  } catch { throw new Error('Configured local rehearsal profile refused'); }
}
