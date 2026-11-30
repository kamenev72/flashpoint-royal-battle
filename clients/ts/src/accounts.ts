/** Canonical account decoding, preserving the owner and address checks. */
import { address, getAddressDecoder, getAddressEncoder, getProgramDerivedAddress, type Address, type ReadonlyUint8Array } from '@solana/kit';
import { getMintCodec, getTokenCodec, TOKEN_PROGRAM_ADDRESS, type Token } from '@solana-program/token';
import { findClaimCursorPda, findConfigPda, findPassPda, findReferralVaultPda, getBonusPassDecoder, getClaimCursorDecoder, getConfigDecoder, getMarketDecoder, getPositionDecoder, type BonusPass, type ClaimCursor, type Market, type Position } from './generated/index.js';
import { marketBonus } from './bonus.js';
import { requireDevnetProfile, requireLocalRehearsalProfile, type DevnetProfile, type LocalRehearsalProfile, type LifecycleProfile } from './config.js';
import { fingerprint } from './quote.js';
export type WireAccount = Readonly<{address: Address; owner: Address; data: ReadonlyUint8Array; executable?: boolean}>;
export type BuyPreState = Readonly<{market: WireAccount; position: WireAccount|null; buyerToken: WireAccount; vault: WireAccount; config: WireAccount; mint: WireAccount; referralAccrual?: WireAccount|null}>;
export function owned(account: WireAccount, expectedAddress: Address, expectedOwner: Address): void {
  if (account.address !== expectedAddress || account.owner !== expectedOwner || account.executable) throw new Error('Account owner or identity mismatch');
}
export function marketAccount(account: WireAccount, key: Address, program: Address): Market {
  owned(account,key,program); const value=getMarketDecoder().decode(account.data);
  if (value.version!==1 || value.k<2 || value.k>8) throw new Error('Unsupported market');
  // FP-064: the rule bytes must be a layout the program accepts (rule 0 all zero).
  try { marketBonus(value); } catch { throw new Error('Unsupported market'); }
  return value;
}
export function positionAccount(account: WireAccount, key: Address, program: Address, market: Address, buyer: Address): Position {
  owned(account,key,program); const value=getPositionDecoder().decode(account.data);
  if(value.version!==1 || value.market!==market || value.authority!==buyer || value.settled) throw new Error('Position identity mismatch'); return value;
}
/** FP-064: a cranker's pass over a rule-1 market, at its canonical PDA. */
export async function bonusPassAccount(account: WireAccount, program: Address, market: Address, cranker: Address): Promise<BonusPass> {
  const [key,bump]=await findPassPda({market,cranker},{programAddress:program});
  owned(account,key,program); const value=getBonusPassDecoder().decode(account.data);
  if(value.version!==1 || value.bump!==bump || value.market!==market || value.cranker!==cranker || value.reserved.some(byte=>byte!==0)) throw new Error('Bonus pass identity mismatch'); return value;
}
/** FP-064: a position's claim cursor, at its canonical PDA. */
export async function claimCursorAccount(account: WireAccount, program: Address, position: Address, authority: Address): Promise<ClaimCursor> {
  const [key,bump]=await findClaimCursorPda({position},{programAddress:program});
  owned(account,key,program); const value=getClaimCursorDecoder().decode(account.data);
  if(value.version!==1 || value.bump!==bump || value.position!==position || value.authority!==authority || value.reserved.some(byte=>byte!==0)) throw new Error('Claim cursor identity mismatch'); return value;
}
/** SPL None preserves inactive bodies; tags and every meaningful byte stay exact. */
export function canonicalClassicSplBytes(data: ReadonlyUint8Array, encoded: ReadonlyUint8Array): boolean {
  if (data.length !== encoded.length || (data.length !== 82 && data.length !== 165)) return false;
  const options = data.length === 82 ? [[0, 36], [46, 82]] as const : [[72, 108], [109, 121], [129, 165]] as const;
  const inactive: [number, number][] = [];
  for (const [tag, end] of options) {
    if ((data[tag] !== 0 && data[tag] !== 1) || data[tag + 1] !== 0 || data[tag + 2] !== 0 || data[tag + 3] !== 0) return false;
    if (data[tag] === 0) inactive.push([tag + 4, end]);
  }
  return encoded.every((value, index) => value === data[index] || inactive.some(([start, end]) => index >= start && index < end));
}
export function tokenAccount(account: WireAccount, key: Address, mint: Address, authority: Address): Token {
  owned(account,key,TOKEN_PROGRAM_ADDRESS); const codec=getTokenCodec(); const value=codec.decode(account.data);
  const encoded=codec.encode(value);
  if(!canonicalClassicSplBytes(account.data,encoded) || value.mint!==mint || value.owner!==authority || value.state!==1) throw new Error('Token identity or canonical bytes mismatch');
  return value;
}
/** Canonical public account transport bytes; transaction packet limits are separate. */
export function decodeAccountBase64(value: string): Uint8Array {
  const invalid = (): never => { throw new Error('Missing or invalid returned account'); };
  // An anchored repeated-group regex can exhaust the JS stack at the admitted 1 MiB size.
  if (typeof value !== 'string' || value.length > 1_398_104 || value.length % 4 !== 0 || /[^A-Za-z0-9+/=]/.test(value)) invalid();
  let binary: string;
  try { binary = atob(value); } catch { return invalid(); }
  if (binary.length > 1_048_576 || btoa(binary) !== value) invalid();
  return Uint8Array.from(binary, c => c.charCodeAt(0));
}
export function rpcAccount(key: Address, value: {owner:string;data:[string,string];executable?:boolean}|null): WireAccount {
  if(!value || typeof value.data?.[0]!=='string' || value.data[0].length>16_384 || value.data[1]!=='base64' || !/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value.data[0])) throw new Error('Missing or invalid returned account');
  return {address:key,owner:address(value.owner),data:decodeAccountBase64(value.data[0]),executable:value.executable};
}

export type DevnetAccount = WireAccount & Readonly<{ executable: boolean; lamports: bigint; space?: number }>;
/** One finalized batch supplied by the caller's admitted observation port. */
export type DevnetAccountSnapshot = Readonly<{
  commitment: 'finalized'; contextSlot: number; genesisHash: string; abiSha256: string; deploymentSlot: bigint;
  program: DevnetAccount; programData: DevnetAccount; config: DevnetAccount; mint: DevnetAccount; referralVault: DevnetAccount;
}>;
/** Current local bytes use the same bounded single-bank observation shape. */
export type LocalRehearsalAccountSnapshot = DevnetAccountSnapshot;
const currentDevnetAdmission: unique symbol = Symbol('Current devnet accounts');
export type AdmittedDevnetAccounts = Readonly<{
  contextSlot: number; canonicalIdentity: string; accountFingerprint: string; [currentDevnetAdmission]: true;
}>;
const currentLocalRehearsalAdmission: unique symbol = Symbol('Current local rehearsal accounts');
export type AdmittedLocalRehearsalAccounts = Readonly<{
  contextSlot: number; canonicalIdentity: string; accountFingerprint: string; [currentLocalRehearsalAdmission]: true;
}>;
type AccountProof = { profile: LifecycleProfile; config: WireAccount; mint: WireAccount };
const currentAccountProofs = new WeakMap<object, AccountProof>();
const currentLocalAccountProofs = new WeakMap<object, AccountProof>();
/** Confirmed observations admit quote construction only, never finalized feedback. */
export type ConfirmedQuoteAccountSnapshot = Omit<LocalRehearsalAccountSnapshot, 'commitment'> & Readonly<{commitment:'confirmed'}>;
const currentLocalQuoteAdmission: unique symbol = Symbol('Confirmed local quote accounts');
export type AdmittedLocalRehearsalQuoteAccounts = Readonly<{
  contextSlot:number; canonicalIdentity:string; accountFingerprint:string; commitment:'confirmed'; [currentLocalQuoteAdmission]:true;
}>;
const currentLocalQuoteProofs = new WeakMap<object, AccountProof>();
const currentDevnetQuoteAdmission: unique symbol = Symbol('Confirmed devnet quote accounts');
export type AdmittedDevnetQuoteAccounts = Readonly<{
  contextSlot:number; canonicalIdentity:string; accountFingerprint:string; commitment:'confirmed'; [currentDevnetQuoteAdmission]:true;
}>;
const currentDevnetQuoteProofs = new WeakMap<object, AccountProof>();
const loader3 = address('BPFLoaderUpgradeab1e11111111111111111111111');
const u64Max = (1n << 64n) - 1n;
const equalBytes = (a: ReadonlyUint8Array, b: ReadonlyUint8Array) => a.length === b.length && a.every((value, index) => value === b[index]);
function refuseAdmission(): never { throw new Error('Devnet account admission refused'); }
function exactData(value: unknown, required: readonly string[], optional: readonly string[] = []): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) refuseAdmission();
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) refuseAdmission();
  const descriptors = Object.getOwnPropertyDescriptors(value), keys = Reflect.ownKeys(descriptors);
  if (keys.some(key => typeof key !== 'string' || ![...required, ...optional].includes(key)) || required.some(key => !Object.hasOwn(descriptors, key))) refuseAdmission();
  return Object.fromEntries(keys.map(key => {
    const descriptor = descriptors[key as string];
    if (!descriptor || !('value' in descriptor) || !descriptor.enumerable) refuseAdmission();
    return [key, descriptor.value];
  }));
}
function copyAccount(value: unknown): DevnetAccount {
  const row = exactData(value, ['address', 'owner', 'data', 'executable', 'lamports'], ['space']);
  if (typeof row.address !== 'string' || typeof row.owner !== 'string' || typeof row.executable !== 'boolean' || typeof row.lamports !== 'bigint' || row.lamports <= 0n || row.lamports > u64Max || !(row.data instanceof Uint8Array)) refuseAdmission();
  const encoder = getAddressEncoder(), decoder = getAddressDecoder();
  const accountAddress = address(row.address), owner = address(row.owner);
  if (decoder.decode(encoder.encode(accountAddress)) !== row.address || decoder.decode(encoder.encode(owner)) !== row.owner) refuseAdmission();
  // Intrinsic typed-array access rejects proxies and does not invoke a custom iterator.
  const byteLength = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), 'byteLength')!.get!.call(row.data) as number;
  if (byteLength > 1_048_576 || byteLength === 0 || (Object.hasOwn(row, 'space') && (typeof row.space !== 'number' || row.space !== byteLength))) refuseAdmission();
  const data = new Uint8Array(byteLength); Uint8Array.prototype.set.call(data, row.data);
  return { address: accountAddress, owner, data, executable: row.executable, lamports: row.lamports, ...(Object.hasOwn(row, 'space') ? { space: row.space as number } : {}) };
}

/**
 * Validate current account bytes, conditional on the caller's single-bank source.
 * This proves neither complete genesis history nor deployment/mint lifetime.
 */
async function validateCurrentAccounts(selected: LifecycleProfile, observation: DevnetAccountSnapshot|ConfirmedQuoteAccountSnapshot, domain: string, expectedCommitment: 'confirmed'|'finalized' = 'finalized') {
  const observed = exactData(observation, ['commitment', 'contextSlot', 'genesisHash', 'abiSha256', 'deploymentSlot', 'program', 'programData', 'config', 'mint', 'referralVault']);
  if (observed.commitment !== expectedCommitment || !Number.isSafeInteger(observed.contextSlot) || (observed.contextSlot as number) <= 0 || observed.genesisHash !== selected.expectedGenesisHash || observed.abiSha256 !== selected.abiSha256 || typeof observed.deploymentSlot !== 'bigint' || (selected.mode === 'local-rehearsal' ? observed.deploymentSlot !== 0n : observed.deploymentSlot <= 0n) || observed.deploymentSlot > BigInt(observed.contextSlot as number) || observed.deploymentSlot > u64Max || selected.elfByteLength < 64) refuseAdmission();
  // Capture every byte before asynchronous PDA/hash work.
  const program = copyAccount(observed.program), pd = copyAccount(observed.programData), configRow = copyAccount(observed.config), mintRow = copyAccount(observed.mint), referral = copyAccount(observed.referralVault);
  const programAddress = address(selected.programAddress);
  const [[programData], [configAddress, configBump], [referralVault, referralVaultBump]] = await Promise.all([
    getProgramDerivedAddress({ programAddress: loader3, seeds: [getAddressEncoder().encode(programAddress)] }),
    findConfigPda({ programAddress }), findReferralVaultPda({ programAddress }),
  ]);
  if (selected.configAddress !== configAddress || selected.referralVault !== referralVault || program.address !== programAddress || program.owner !== loader3 || !program.executable || program.data.length !== 36 || pd.address !== programData) refuseAdmission();
  const p = new DataView(program.data.buffer, program.data.byteOffset, program.data.byteLength);
  if (p.getUint32(0, true) !== 2 || getAddressDecoder().decode(program.data.slice(4)) !== programData) refuseAdmission();
  if (pd.owner !== loader3 || pd.executable || pd.data.length !== 45 + selected.elfByteLength) refuseAdmission();
  const pdView = new DataView(pd.data.buffer, pd.data.byteOffset, pd.data.byteLength);
  const authorityBytes = selected.upgradeAuthority === null ? new Uint8Array(32) : getAddressEncoder().encode(address(selected.upgradeAuthority));
  if (pdView.getUint32(0, true) !== 3 || pdView.getBigUint64(4, true) !== observed.deploymentSlot || pd.data[12] !== (selected.upgradeAuthority === null ? 0 : 1) || !equalBytes(pd.data.slice(13, 45), authorityBytes) || !equalBytes(pd.data.slice(45, 52), new Uint8Array([0x7f, 69, 76, 70, 2, 1, 1])) || await fingerprint(new Uint8Array(pd.data.slice(45))) !== selected.elfSha256) refuseAdmission();
  owned(configRow, configAddress, programAddress); const config = getConfigDecoder().decode(configRow.data);
  if (config.version !== 1 || config.bump !== configBump || config.seq <= 0n || config.reserved.some(value => value !== 0) || config.koraPaymentDestination !== '11111111111111111111111111111111' || config.maxNetworkFeeMicro !== 0n || config.admin !== selected.roles.admin || config.creatorAuthority !== selected.roles.creatorAuthority || config.resolverAuthority !== selected.roles.resolverAuthority || config.pauserAuthority !== selected.roles.pauserAuthority || config.treasuryDestination !== selected.treasuryDestination || config.usdcMint !== selected.mintAddress || config.referralVault !== referralVault || config.referralVaultBump !== referralVaultBump) refuseAdmission();
  owned(mintRow, address(selected.mintAddress), TOKEN_PROGRAM_ADDRESS); const mintCodec = getMintCodec(), mint = mintCodec.decode(mintRow.data);
  if (mintRow.data.length !== 82 || !canonicalClassicSplBytes(mintRow.data, mintCodec.encode(mint)) || !mint.isInitialized || mint.decimals !== 6 || mint.supply !== 1_000_000_000n || mint.mintAuthority.__option !== 'None' || mint.freezeAuthority.__option !== 'None') refuseAdmission();
  const token = tokenAccount(referral, referralVault, address(selected.mintAddress), configAddress);
  if (referral.data.length !== 165 || token.delegate.__option !== 'None' || token.isNative.__option !== 'None' || token.delegatedAmount !== 0n || token.closeAuthority.__option !== 'None') refuseAdmission();
  const rows = [program, pd, configRow, mintRow, referral];
  const hashes = await Promise.all(rows.map(row => fingerprint(new Uint8Array(row.data))));
  const accountFingerprint = await fingerprint(new TextEncoder().encode(JSON.stringify([domain, selected.canonicalIdentity, observed.deploymentSlot.toString(), ...rows.map((row, index) => [row.address, row.owner, row.executable, hashes[index]])])));
  return { contextSlot: observed.contextSlot as number, canonicalIdentity: selected.canonicalIdentity, accountFingerprint, config: configRow, mint: mintRow };
}

/** Current devnet account proof, conditional on the caller's single-bank source. */
export async function admitDevnetAccounts(profile: DevnetProfile, observation: DevnetAccountSnapshot): Promise<AdmittedDevnetAccounts> {
  try {
    const selected = requireDevnetProfile(profile);
    const { config, mint, ...identity } = await validateCurrentAccounts(selected, observation, 'flashpoint-current-devnet-accounts/v1');
    const proof = Object.freeze({ ...identity, [currentDevnetAdmission]: true as const });
    currentAccountProofs.set(proof, { profile: selected, config, mint });
    return proof;
  } catch { refuseAdmission(); }
}

/**
 * Current local bytes only: zero deployment slot and the actual authority option.
 * The caller's single-bank source remains a premise, not a history/origin proof.
 */
export async function admitLocalRehearsalAccounts(profile: LocalRehearsalProfile, observation: LocalRehearsalAccountSnapshot): Promise<AdmittedLocalRehearsalAccounts> {
  try {
    const selected = requireLocalRehearsalProfile(profile);
    const { config, mint, ...identity } = await validateCurrentAccounts(selected, observation, 'flashpoint-current-local-rehearsal-accounts/v1');
    const proof = Object.freeze({ ...identity, [currentLocalRehearsalAdmission]: true as const });
    currentLocalAccountProofs.set(proof, { profile: selected, config, mint });
    return proof;
  } catch { throw new Error('Local rehearsal account admission refused'); }
}

/** The same account checks with a separate commitment domain and private identity. */
export async function admitLocalRehearsalQuoteAccounts(profile:LocalRehearsalProfile, observation:ConfirmedQuoteAccountSnapshot):Promise<AdmittedLocalRehearsalQuoteAccounts> {
  try {
    const selected=requireLocalRehearsalProfile(profile);
    const {config,mint,...identity}=await validateCurrentAccounts(selected,observation,'flashpoint-confirmed-local-rehearsal-quote-accounts/v1', 'confirmed');
    const proof=Object.freeze({...identity,commitment:'confirmed' as const,[currentLocalQuoteAdmission]:true as const});
    currentLocalQuoteProofs.set(proof,{profile:selected,config,mint});return proof;
  } catch { throw new Error('Confirmed local quote account admission refused'); }
}

/** Confirmed devnet bytes admit a quote only, with no finalized or origin claim. */
export async function admitDevnetQuoteAccounts(profile:DevnetProfile, observation:ConfirmedQuoteAccountSnapshot):Promise<AdmittedDevnetQuoteAccounts> {
  try {
    const selected=requireDevnetProfile(profile);
    const {config,mint,...identity}=await validateCurrentAccounts(selected,observation,'flashpoint-confirmed-devnet-quote-accounts/v1','confirmed');
    const proof=Object.freeze({...identity,commitment:'confirmed' as const,[currentDevnetQuoteAdmission]:true as const});
    currentDevnetQuoteProofs.set(proof,{profile:selected,config,mint});return proof;
  } catch { throw new Error('Confirmed devnet quote account admission refused'); }
}

function requireCurrentAccounts(proof: unknown, selected: LifecycleProfile, proofs: WeakMap<object, AccountProof>, minimum: number, config?: WireAccount, mint?: WireAccount): void {
  if (proof === null || typeof proof !== 'object') refuseAdmission();
  const admitted = proofs.get(proof);
  if (!admitted || admitted.profile !== selected || !Number.isSafeInteger(minimum) || minimum < 0 || (proof as { contextSlot: number }).contextSlot < minimum || Boolean(config) !== Boolean(mint)) refuseAdmission();
  if (config && mint) {
    owned(config, admitted.config.address, admitted.config.owner); owned(mint, admitted.mint.address, admitted.mint.owner);
    if (!equalBytes(config.data, admitted.config.data) || !equalBytes(mint.data, admitted.mint.data)) refuseAdmission();
  }
}

/** Require private proof identity and bind an optional quote's exact current bytes. */
export function requireDevnetAccounts(proof: unknown, profile: DevnetProfile, minimum: number, config?: WireAccount, mint?: WireAccount): AdmittedDevnetAccounts {
  try {
    requireCurrentAccounts(proof, requireDevnetProfile(profile), currentAccountProofs, minimum, config, mint);
    return proof as AdmittedDevnetAccounts;
  } catch { refuseAdmission(); }
}

/** Require the original confirmed devnet proof, profile and exact current quote bytes. */
export function requireDevnetQuoteAccounts(proof:unknown,profile:DevnetProfile,minimum:number,config?:WireAccount,mint?:WireAccount):AdmittedDevnetQuoteAccounts {
  try {
    requireCurrentAccounts(proof,requireDevnetProfile(profile),currentDevnetQuoteProofs,minimum,config,mint);
    return proof as AdmittedDevnetQuoteAccounts;
  } catch { throw new Error('Confirmed devnet quote account admission refused'); }
}

/** Quote identity cannot be substituted into either finalized account factory. */
export function requireLocalRehearsalQuoteAccounts(proof:unknown,profile:LocalRehearsalProfile,minimum:number,config?:WireAccount,mint?:WireAccount):AdmittedLocalRehearsalQuoteAccounts {
  try {
    requireCurrentAccounts(proof,requireLocalRehearsalProfile(profile),currentLocalQuoteProofs,minimum,config,mint);
    return proof as AdmittedLocalRehearsalQuoteAccounts;
  } catch { throw new Error('Confirmed local quote account admission refused'); }
}

/** Require the separate local private identity and exact quote Config/mint bytes. */
export function requireLocalRehearsalAccounts(proof: unknown, profile: LocalRehearsalProfile, minimum: number, config?: WireAccount, mint?: WireAccount): AdmittedLocalRehearsalAccounts {
  try {
    requireCurrentAccounts(proof, requireLocalRehearsalProfile(profile), currentLocalAccountProofs, minimum, config, mint);
    return proof as AdmittedLocalRehearsalAccounts;
  } catch { throw new Error('Local rehearsal account admission refused'); }
}
