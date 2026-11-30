/** FP-005 CP6 B1: Node-owned signing guard and synthetic behavioral controls.
 * No browser, pipe, signer, auth admission, or joined runner starts on import.
 * Synthetic terminals prove mechanisms only, never signature math/provenance.
 * Actual auth, signing, and joined execution require later admitted units.
 */
import assert from 'node:assert/strict';
import { Buffer } from 'node:buffer';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { copy } from '../../src/copy.ts';

export type SigningOp = 'sign_message' | 'sign_transaction';
export type BindingSource = Readonly<{
  browser: object; context: object; page: object; mainFrame: object;
}>;
export type TrustedBinding = BindingSource & Readonly<{
  origin: string; navigationGeneration: string; documentNonce: string;
  walletEpoch: string; wallet: string;
}>;
export type BridgePins = Readonly<{
  instance: string; candidateSha256: string; elfSha256: string;
  genesis: string; program: string; origin: string; knownWallets: readonly string[];
}>;
export type SigningEnvelope = Readonly<{
  schema: string; instance: string; request_id: string; op: SigningOp;
  candidate_sha256: string; elf_sha256: string; genesis: string; program: string;
  wallet: string; navigation_generation: string; document_nonce: string;
  wallet_epoch: string; payload_base64: string;
}>;
/** This API stays Node-owned; no issuance function is exposed to a browser. */
export type SigningPermit = Readonly<object>;
export type SigningResult =
  | Readonly<{ kind: 'signed'; requestId: string; signature: Uint8Array }>
  | Readonly<{ kind: 'refused'; requestId: string; reason: string }>;
export type SigningGuardOptions = Readonly<{
  pins: BridgePins;
  getTrustedBinding: () => TrustedBinding;
  /** Later owned-pipe adapter supplies actual terminals. Tests use synthetic ones. */
  signer: (request: SigningEnvelope, payload: Uint8Array) => Promise<unknown>;
}>;
export type SigningGuard = Readonly<{
  issuePermit: (source: BindingSource, op: SigningOp, payload: Uint8Array) => SigningPermit;
  dispatch: (source: BindingSource, wire: Uint8Array, permit: SigningPermit) => Promise<SigningResult>;
  /** SOURCE_ONLY: callable refusal until genuine behavioral RED; B1 retains the only ID owner. */
  dispatchOwned: (source: BindingSource, op: SigningOp, payload: Uint8Array, permit: SigningPermit) => Promise<SigningResult>;
}>;

type PureCase = Readonly<{ id: string; breaks: string; run: () => Promise<void> }>;
const controls: PureCase[] = [];
function control(id: string, breaks: string, run: () => Promise<void>) {
  controls.push({ id, breaks, run });
}
function source(): BindingSource {
  return { browser: {}, context: {}, page: {}, mainFrame: {} };
}
function fixture(signer?: SigningGuardOptions['signer']) {
  const refs = source();
  // Synthetic public addresses; exact canonical Rust-profile strings in joined use.
  const pins: BridgePins = {
    instance: '11'.repeat(32), candidateSha256: '22'.repeat(32),
    elfSha256: '33'.repeat(32), genesis: '11111111111111111111111111111111',
    program: '2Z8hfCkiDfxSsJ4Zw2Z19MBUNM7kPJcP4L35xfjbppWU',
    origin: 'http://127.0.0.1:4175',
    knownWallets: ['11111111111111111111111111111111', 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA'],
  };
  let trusted: TrustedBinding = {
    ...refs, origin: pins.origin, navigationGeneration: '1',
    documentNonce: '44'.repeat(32), walletEpoch: '1', wallet: pins.knownWallets[0]!,
  };
  const calls: { request: SigningEnvelope; payload: number[] }[] = [];
  const guard = createSigningGuard({
    pins, getTrustedBinding: () => trusted,
    signer: async (request, payload) => {
      calls.push({ request, payload: Array.from(payload) });
      return signer ? signer(request, payload) : signed(request);
    },
  });
  function row(changes: Partial<SigningEnvelope> = {}): SigningEnvelope {
    // Ordered literal fields are an independent test vector, not a guard encoder.
    return {
      schema: 'fp005-ram-wallet/v1', instance: pins.instance, request_id: '1',
      op: 'sign_message', candidate_sha256: pins.candidateSha256,
      elf_sha256: pins.elfSha256, genesis: pins.genesis, program: pins.program,
      wallet: trusted.wallet, navigation_generation: trusted.navigationGeneration,
      document_nonce: trusted.documentNonce, wallet_epoch: trusted.walletEpoch,
      payload_base64: 'AQID', ...changes,
    };
  }
  return {
    refs, pins, guard, calls, row,
    current: () => trusted,
    change: (changes: Partial<TrustedBinding>) => { trusted = { ...trusted, ...changes }; },
  };
}
function wire(row: object): Uint8Array {
  return Buffer.from(JSON.stringify(row) + '\n', 'utf8');
}
function signed(request: SigningEnvelope): unknown {
  return {
    instance: request.instance, request_id: request.request_id, op: request.op,
    kind: 'signed', signature_base64: Buffer.alloc(64, 7).toString('base64'),
  };
}
function refused(request: SigningEnvelope): unknown {
  return {
    instance: request.instance, request_id: request.request_id, op: request.op,
    kind: 'refused', reason: 'synthetic owned terminal refusal',
  };
}
function deferred() {
  let release!: (reply: unknown) => void;
  let fail!: (error: Error) => void;
  const promise = new Promise<unknown>((yes, no) => { release = yes; fail = no; });
  return { promise, release, fail };
}
function observe<T>(promise: Promise<T>) {
  let state: { kind: 'pending' } | { kind: 'value'; value: T } | { kind: 'error'; error: unknown } = { kind: 'pending' };
  const settled = promise.then(value => { state = { kind: 'value', value }; }, error => { state = { kind: 'error', error }; });
  return { state: () => state, settled };
}
async function microtasks() { for (let i = 0; i < 8; i++) await Promise.resolve(); }
async function denied(f: ReturnType<typeof fixture>, bytes: Uint8Array, permit: SigningPermit, refs = f.refs) {
  const before = f.calls.length;
  await assert.rejects(f.guard.dispatch(refs, bytes, permit));
  assert.equal(f.calls.length, before, 'refusal must precede any signer call');
}
function permit(f: ReturnType<typeof fixture>, op: SigningOp = 'sign_message', payload = Uint8Array.of(1, 2, 3)) {
  return f.guard.issuePermit(f.refs, op, payload);
}

for (const op of ['sign_message', 'sign_transaction'] as const) {
  control('valid-' + op, 'rejecting a canonical permitted operation or changing payload', async () => {
    const f = fixture(), p = permit(f, op), result = await f.guard.dispatch(f.refs, wire(f.row({ op })), p);
    assert.equal(result.kind, 'signed');
    if (result.kind !== 'signed') assert.fail('signed terminal required');
    assert.equal(result.requestId, '1');
    assert.deepEqual(Array.from(result.signature), Array(64).fill(7));
    assert.equal(f.calls.length, 1);
    assert.deepEqual(f.calls[0]!.payload, [1, 2, 3]);
  });
}
control('deferred-once-overlap-reserved-before-await', 'reserving busy/ID after signer await permits a second call', async () => {
  const d = deferred(), f = fixture(() => d.promise), first = observe(f.guard.dispatch(f.refs, wire(f.row()), permit(f)));
  let second: ReturnType<typeof observe<SigningResult>> | undefined;
  try {
    assert.equal(f.calls.length, 1, 'signer starts once before await');
    second = observe(f.guard.dispatch(f.refs, wire(f.row({ request_id: '2' })), permit(f)));
    await microtasks();
    assert.equal(second.state().kind, 'error', 'overlap must refuse without awaiting signer');
    assert.equal(f.calls.length, 1);
  } finally {
    d.release(signed(f.row()));
    await first.settled;
    if (second) await second.settled;
  }
  assert.equal(first.state().kind, 'value');
});
control('permit-clone-identity', 'accepting copied permit properties instead of private identity', async () => {
  const f = fixture(), p = permit(f);
  await denied(f, wire(f.row()), { ...p });
});
control('permit-forged-identity', 'accepting an empty forged permit', async () => {
  const f = fixture(); await denied(f, wire(f.row()), {});
});
control('permit-foreign-owner', 'sharing permit identity between guard owners', async () => {
  const f = fixture(), other = fixture(); await denied(f, wire(f.row()), permit(other));
});
for (const ref of ['browser', 'context', 'page', 'mainFrame'] as const) {
  control('foreign-source-' + ref, 'checking only value equality of trusted ' + ref, async () => {
    const f = fixture(); await denied(f, wire(f.row()), permit(f), { ...f.refs, [ref]: {} });
  });
}
const pinTampering: [string, Partial<SigningEnvelope>][] = [
  ['schema', { schema: 'fp005-ram-wallet/v2' }],
  ['instance', { instance: 'aa'.repeat(32) }],
  ['candidate', { candidate_sha256: 'aa'.repeat(32) }],
  ['elf', { elf_sha256: 'aa'.repeat(32) }],
  ['genesis', { genesis: 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA' }],
  ['program', { program: '11111111111111111111111111111111' }],
  ['wallet', { wallet: 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA' }],
  ['unknown-wallet', { wallet: 'SysvarC1ock11111111111111111111111111111111' }],
  ['address-syntax', { wallet: '0'.repeat(32) }],
  ['address-short-alias', { genesis: '1111' }],
  ['navigation', { navigation_generation: '2' }],
  ['document', { document_nonce: 'aa'.repeat(32) }],
  ['wallet-epoch', { wallet_epoch: '2' }],
  ['payload', { payload_base64: 'AQIE' }],
  ['operation', { op: 'sign_transaction' }],
  ['uppercase-digest', { candidate_sha256: 'AB'.repeat(32) }],
  ['short-nonce', { document_nonce: '44' }],
];
for (const [name, changes] of pinTampering) {
  control('envelope-' + name, 'signing an envelope whose ' + name + ' is not independently pinned', async () => {
    const f = fixture(); await denied(f, wire(f.row(changes)), permit(f));
  });
}
for (const [name, changes] of [
  ['origin', { origin: 'http://localhost:4175' }],
  ['navigation', { navigationGeneration: '2' }],
  ['realm', { documentNonce: 'aa'.repeat(32) }],
  ['wallet-epoch', { walletEpoch: '2' }],
  ['wallet', { wallet: 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA' }],
  ['browser', { browser: {} }],
  ['context', { context: {} }],
  ['page', { page: {} }],
  ['mainFrame', { mainFrame: {} }],
] as [string, Partial<TrustedBinding>][]) {
  control('trusted-preawait-' + name, 'ignoring current trusted ' + name + ' at dispatch', async () => {
    const f = fixture(), p = permit(f), bytes = wire(f.row()); f.change(changes);
    await denied(f, bytes, p);
  });
  control('trusted-postawait-' + name, 'returning a signature after trusted ' + name + ' changes', async () => {
    const d = deferred(), f = fixture(() => d.promise), row = f.row();
    const pending = observe(f.guard.dispatch(f.refs, wire(row), permit(f)));
    f.change(changes); d.release(signed(row)); await pending.settled;
    assert.equal(pending.state().kind, 'error', 'late result must be rejected');
    assert.equal(f.calls.length, 1);
  });
}
control('permit-clones-input-payload', 'holding the caller mutable buffer rather than a snapshot', async () => {
  const f = fixture(), payload = Uint8Array.of(1, 2, 3), p = permit(f, 'sign_message', payload);
  payload[0] = 255;
  await f.guard.dispatch(f.refs, wire(f.row()), p);
  assert.deepEqual(f.calls[0]!.payload, [1, 2, 3]);
});
control('invalid-request-does-not-consume-permit-id', 'burning a permit/ID before validation accepts the request', async () => {
  const f = fixture(), p = permit(f);
  await denied(f, wire(f.row({ candidate_sha256: 'aa'.repeat(32) })), p);
  const result = await f.guard.dispatch(f.refs, wire(f.row()), p);
  assert.equal(result.kind, 'signed'); assert.equal(result.requestId, '1'); assert.equal(f.calls.length, 1);
});
control('known-refusal-burns-id-permit-next-fresh', 'reusing a refused permit/ID or retaining busy after known terminal', async () => {
  const f = fixture(async row => row.request_id === '1' ? refused(row) : signed(row)), p = permit(f);
  const result = await f.guard.dispatch(f.refs, wire(f.row()), p);
  assert.equal(result.kind, 'refused');
  await denied(f, wire(f.row()), p);
  await denied(f, wire(f.row({ request_id: '2' })), p);
  const next = await f.guard.dispatch(f.refs, wire(f.row({ request_id: '2' })), permit(f));
  assert.equal(next.kind, 'signed'); assert.equal(f.calls.length, 2);
});
control('signed-terminal-burns-permit', 'allowing a settled permit to authorize another request', async () => {
  const f = fixture(), p = permit(f); await f.guard.dispatch(f.refs, wire(f.row()), p);
  await denied(f, wire(f.row({ request_id: '2' })), p);
});
control('replayed-id-after-terminal', 'resetting IDs after ordinary known settlement', async () => {
  const f = fixture(); await f.guard.dispatch(f.refs, wire(f.row()), permit(f));
  await denied(f, wire(f.row()), permit(f));
});
control('reload-preserves-id-sequence', 'resetting instance-global IDs at a new realm', async () => {
  const f = fixture(); await f.guard.dispatch(f.refs, wire(f.row()), permit(f));
  f.change({ navigationGeneration: '2', documentNonce: '55'.repeat(32), walletEpoch: '2' });
  await denied(f, wire(f.row()), permit(f));
  const result = await f.guard.dispatch(f.refs, wire(f.row({ request_id: '2' })), permit(f));
  assert.equal(result.kind, 'signed'); assert.equal(f.calls.length, 2);
});
control('reload-preserves-busy-rejects-late-then-fresh', 'reload releases busy or returns old realm result', async () => {
  const d = deferred(), f = fixture(row => row.request_id === '1' ? d.promise : Promise.resolve(signed(row))), row = f.row();
  const first = observe(f.guard.dispatch(f.refs, wire(row), permit(f)));
  let overlap: ReturnType<typeof observe<SigningResult>> | undefined;
  try {
    f.change({ navigationGeneration: '2', documentNonce: '55'.repeat(32), walletEpoch: '2' });
    overlap = observe(f.guard.dispatch(f.refs, wire(f.row({ request_id: '2' })), permit(f)));
    await microtasks(); assert.equal(overlap.state().kind, 'error'); assert.equal(f.calls.length, 1);
  } finally {
    d.release(signed(row)); await first.settled; if (overlap) await overlap.settled;
  }
  assert.equal(first.state().kind, 'error');
  const result = await f.guard.dispatch(f.refs, wire(f.row({ request_id: '2' })), permit(f));
  assert.equal(result.kind, 'signed'); assert.equal(f.calls.length, 2);
});
for (const [name, terminal] of [
  ['ordinary-throw', async () => { throw Error('synthetic transport lost'); }],
  ['timeout-throw', async () => { throw Error('synthetic timeout with unknown terminal'); }],
  ['unknown', async () => ({ kind: 'UNKNOWN' })],
  ['malformed', async () => ({ kind: 'signed' })],
  ['wrong-id', async (row: SigningEnvelope) => ({ ...(signed(row) as object), request_id: '2' })],
  ['wrong-instance', async (row: SigningEnvelope) => ({ ...(signed(row) as object), instance: 'aa'.repeat(32) })],
  ['wrong-op', async (row: SigningEnvelope) => ({ ...(signed(row) as object), op: 'sign_transaction' })],
  ['signature-short', async (row: SigningEnvelope) => ({ ...(signed(row) as object), signature_base64: 'AQID' })],
  ['signature-alias', async (row: SigningEnvelope) => ({ ...(signed(row) as object), signature_base64: Buffer.alloc(64, 7).toString('base64').slice(0, -2) })],
] as [string, SigningGuardOptions['signer']][]) {
  control('unknown-keeps-busy-' + name, 'releasing busy without a matching known owned terminal: ' + name, async () => {
    const f = fixture(terminal), p = permit(f);
    await assert.rejects(f.guard.dispatch(f.refs, wire(f.row()), p));
    assert.equal(f.calls.length, 1);
    await denied(f, wire(f.row({ request_id: '2' })), permit(f));
    await denied(f, wire(f.row()), p);
  });
}
for (const id of ['01', '0', '-1', '18446744073709551616', '2']) {
  control('request-id-' + id, 'accepting noncanonical, zero, overflow, or skipped request ID', async () => {
    const f = fixture(); await denied(f, wire(f.row({ request_id: id })), permit(f));
  });
}
const malformed: [string, (row: SigningEnvelope) => Uint8Array][] = [
  ['duplicate-key', row => Buffer.from(JSON.stringify(row).replace('"request_id":"1"', '"request_id":"1","request_id":"1"') + '\n')],
  ['escape-key-alias', row => Buffer.from(JSON.stringify(row).replace('"schema"', '"\\u0073chema"') + '\n')],
  ['escape-value-alias', row => Buffer.from(JSON.stringify(row).replace('fp005-ram-wallet/v1', 'fp005-ram-wallet\\/v1') + '\n')],
  ['crlf', row => Buffer.from(JSON.stringify(row) + '\r\n')],
  ['no-lf', row => Buffer.from(JSON.stringify(row))],
  ['extra-line', row => Buffer.from(JSON.stringify(row) + '\n{}\n')],
  ['extra-field', row => wire({ ...row, extra: 'value' })],
  ['nonstring-field', row => wire({ ...row, request_id: 1 })],
  ['reordered-fields', row => wire({ instance: row.instance, schema: row.schema, ...Object.fromEntries(Object.entries(row).filter(([key]) => key !== 'instance' && key !== 'schema')) })],
  ['whitespace', row => Buffer.from(' ' + JSON.stringify(row) + '\n')],
  ['over8192', row => wire({ ...row, payload_base64: 'A'.repeat(8192) })],
  ['noncanonical-base64-padbits', row => wire({ ...row, payload_base64: 'AR==' })],
  ['base64-unpadded', row => wire({ ...row, payload_base64: 'AQI' })],
  ['base64-whitespace', row => wire({ ...row, payload_base64: 'AQ ID' })],
  ['base64-url-alphabet', row => wire({ ...row, payload_base64: '_w==' })],
  ['invalid-utf8', row => Buffer.concat([Buffer.from([255]), Buffer.from(JSON.stringify(row) + '\n')])],
  ['utf8-bom', row => Buffer.concat([Buffer.from([239, 187, 191]), Buffer.from(JSON.stringify(row) + '\n')])],
];
for (const [name, change] of malformed) {
  control('canonical-wire-' + name, 'accepting alternate/malformed canonical envelope: ' + name, async () => {
    const f = fixture(); await denied(f, change(f.row()), permit(f));
  });
}
for (const [op, limit] of [['sign_message', 4096], ['sign_transaction', 1232]] as const) {
  control('payload-limit-accept-' + op, 'rejecting an exact-limit payload allowed by its operation', async () => {
    const f = fixture(), bytes = new Uint8Array(limit).fill(1);
    const result = await f.guard.dispatch(f.refs, wire(f.row({ op, payload_base64: Buffer.from(bytes).toString('base64') })), permit(f, op, bytes));
    assert.equal(result.kind, 'signed'); assert.equal(f.calls.length, 1); assert.equal(f.calls[0]!.payload.length, limit);
  });
  control('payload-limit-refuse-' + op, 'signing a payload one byte beyond the operation bound', async () => {
    const f = fixture(), bytes = new Uint8Array(limit + 1).fill(1);
    const row = f.row({ op, payload_base64: Buffer.from(bytes).toString('base64') });
    const before = f.calls.length;
    await assert.rejects(async () => f.guard.dispatch(f.refs, wire(row), permit(f, op, bytes)));
    assert.equal(f.calls.length, before);
  });
}

async function runPureGuards(): Promise<void> {
  let failed = 0;
  for (const test of controls) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([test.run(), new Promise<never>((_, no) => {
        timer = setTimeout(() => no(Error('pure control exceeded 100ms')), 100);
      })]);
      process.stdout.write('PASS ' + test.id + '\n');
    } catch (error) {
      failed++;
      process.stdout.write('FAIL ' + test.id + ': ' + String(error) + '\n');
    } finally { if (timer !== undefined) clearTimeout(timer); }
  }
  process.stdout.write(JSON.stringify({
    schema: 'fp005.cp6-b1.pure-controls/v1', evidence_class: 'simulated',
    baseline: 'new-feature-NON_ADMITTED-scaffold', n: controls.length,
    failed, actual_signing_n: 0, joined_n: 0,
  }) + '\n');
  if (failed) process.exitCode = 1;
}

/** The later joined runner is a separate serial unit, never a scaffold fallback. */
export function startJoinedRunner(): never {
  throw Error('FP-005 joined runner NON_ADMITTED: later serial units required');
}

const envelopeFields = [
  'schema', 'instance', 'request_id', 'op', 'candidate_sha256', 'elf_sha256',
  'genesis', 'program', 'wallet', 'navigation_generation', 'document_nonce',
  'wallet_epoch', 'payload_base64',
] as const;
const referenceFields = ['browser', 'context', 'page', 'mainFrame'] as const;
const bindingFields = [...referenceFields, 'origin', 'navigationGeneration', 'documentNonce', 'walletEpoch', 'wallet'] as const;
const hex64 = /^[0-9a-f]{64}$/;
// Syntax plus equality to independently supplied Rust-profile pins; no second
// address codec or browser-supplied address admission is introduced here.
const addressSyntax = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/;
const maxU64 = 18446744073709551615n;

function requireGuard(condition: unknown, reason: string): asserts condition {
  if (!condition) throw Error('FP-005 signing guard: ' + reason);
}
function canonicalU64(value: unknown): value is string {
  return typeof value === 'string' && /^[1-9][0-9]{0,19}$/.test(value) && BigInt(value) <= maxU64;
}
function decodeBase64(value: string, limit: number): Uint8Array {
  requireGuard(/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value), 'base64 syntax');
  const bytes = Buffer.from(value, 'base64');
  requireGuard(bytes.length <= limit && bytes.toString('base64') === value, 'base64 canonical form or size');
  return Uint8Array.from(bytes);
}
function parseEnvelope(wireBytes: Uint8Array): SigningEnvelope {
  requireGuard(wireBytes instanceof Uint8Array && wireBytes.byteLength <= 8192, 'wire size/type');
  // ignoreBOM=true preserves a BOM for the canonical comparison to reject.
  const text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(wireBytes);
  requireGuard(text.endsWith('\n') && text.indexOf('\n') === text.length - 1, 'single LF');
  const parsed: unknown = JSON.parse(text.slice(0, -1));
  requireGuard(parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed), 'envelope object');
  const record = parsed as Record<string, unknown>, keys = Object.keys(record);
  requireGuard(keys.length === envelopeFields.length && keys.every((key, i) => key === envelopeFields[i]), 'ordered closed fields');
  requireGuard(envelopeFields.every(key => typeof record[key] === 'string'), 'string fields');
  // Re-serialization rejects duplicate keys, escape aliases, whitespace, CRLF,
  // and any alternate spelling even when JSON.parse maps it to the same value.
  requireGuard(JSON.stringify(record) + '\n' === text, 'canonical JSON');
  requireGuard(record.schema === 'fp005-ram-wallet/v1', 'schema');
  requireGuard(record.op === 'sign_message' || record.op === 'sign_transaction', 'operation');
  requireGuard(['instance', 'candidate_sha256', 'elf_sha256', 'document_nonce'].every(key => hex64.test(record[key] as string)), 'hex pins');
  requireGuard(canonicalU64(record.request_id) && canonicalU64(record.navigation_generation) && canonicalU64(record.wallet_epoch), 'u64 fields');
  requireGuard(['genesis', 'program', 'wallet'].every(key => addressSyntax.test(record[key] as string)), 'address syntax');
  return Object.freeze(record) as SigningEnvelope;
}

/** Node-private capability owner. Its busy/sequence state survives new realms.
 * Only a matching known terminal releases busy; transport uncertainty poisons
 * this instance until a later owned-channel closure mechanism is admitted.
 */
export function createSigningGuard(options: SigningGuardOptions): SigningGuard {
  const pins = Object.freeze({ ...options.pins, knownWallets: Object.freeze([...options.pins.knownWallets]) });
  const getTrustedBinding = options.getTrustedBinding, signer = options.signer;
  requireGuard([pins.instance, pins.candidateSha256, pins.elfSha256].every(value => hex64.test(value)), 'owner hex pins');
  requireGuard([pins.genesis, pins.program, ...pins.knownWallets].every(value => addressSyntax.test(value)) && pins.knownWallets.length > 0, 'owner address pins');
  requireGuard(typeof pins.origin === 'string' && new URL(pins.origin).origin === pins.origin, 'literal owner origin');
  type PermitState = Readonly<{ binding: TrustedBinding; op: SigningOp; payload: Uint8Array }>;
  const permits = new WeakMap<object, PermitState>();
  let nextId = 1n, busy = false;
  function trusted(source: BindingSource): TrustedBinding {
    const observed = getTrustedBinding();
    // Copy only the closed trusted fields before validating this observation.
    const current = Object.freeze(Object.fromEntries(bindingFields.map(key => [key, observed[key]]))) as TrustedBinding;
    requireGuard(referenceFields.every(key => current[key] !== null && typeof current[key] === 'object' && source[key] === current[key]), 'trusted source references');
    requireGuard(current.origin === pins.origin && hex64.test(current.documentNonce) && canonicalU64(current.navigationGeneration) && canonicalU64(current.walletEpoch), 'trusted origin/epochs');
    requireGuard(addressSyntax.test(current.wallet) && pins.knownWallets.includes(current.wallet), 'trusted wallet');
    return current;
  }
  function sameBinding(a: TrustedBinding, b: TrustedBinding): boolean {
    return bindingFields.every(key => a[key] === b[key]);
  }
  const guard: SigningGuard = Object.freeze({
    issuePermit: (source: BindingSource, op: SigningOp, payload: Uint8Array) => {
      requireGuard(op === 'sign_message' || op === 'sign_transaction', 'permit operation');
      requireGuard(payload instanceof Uint8Array && payload.byteLength <= (op === 'sign_message' ? 4096 : 1232), 'permit payload size/type');
      const issued = Object.freeze({});
      permits.set(issued, Object.freeze({ binding: trusted(source), op, payload: Uint8Array.from(payload) }));
      return issued;
    },
    dispatchOwned: async (source: BindingSource, op: SigningOp, payload: Uint8Array, issued: SigningPermit): Promise<SigningResult> => {
      requireGuard(op === 'sign_message' || op === 'sign_transaction', 'owned operation');
      requireGuard(payload instanceof Uint8Array && payload.byteLength <= (op === 'sign_message' ? 4096 : 1232), 'owned payload');
      const current = trusted(source), cloned = Uint8Array.from(payload);
      // The same dispatch reserves the same private nextId synchronously.
      const request: SigningEnvelope = { schema: 'fp005-ram-wallet/v1', instance: pins.instance,
        request_id: nextId.toString(), op, candidate_sha256: pins.candidateSha256,
        elf_sha256: pins.elfSha256, genesis: pins.genesis, program: pins.program,
        wallet: current.wallet, navigation_generation: current.navigationGeneration,
        document_nonce: current.documentNonce, wallet_epoch: current.walletEpoch,
        payload_base64: Buffer.from(cloned).toString('base64') };
      return guard.dispatch(source, wire(request), issued);
    },
    dispatch: async (source: BindingSource, bytes: Uint8Array, issued: SigningPermit): Promise<SigningResult> => {
      requireGuard(!busy, 'request already in flight or terminal unknown');
      const capability = permits.get(issued);
      requireGuard(capability !== undefined, 'private unconsumed permit');
      const current = trusted(source);
      requireGuard(sameBinding(current, capability.binding), 'permit binding changed');
      const request = parseEnvelope(bytes);
      requireGuard(request.instance === pins.instance && request.candidate_sha256 === pins.candidateSha256 && request.elf_sha256 === pins.elfSha256 && request.genesis === pins.genesis && request.program === pins.program, 'independent owner pins');
      requireGuard(request.wallet === current.wallet && request.navigation_generation === current.navigationGeneration && request.document_nonce === current.documentNonce && request.wallet_epoch === current.walletEpoch, 'current wallet/realm');
      requireGuard(request.op === capability.op && BigInt(request.request_id) === nextId && nextId <= maxU64, 'permit operation or strict next ID');
      const payload = decodeBase64(request.payload_base64, request.op === 'sign_message' ? 4096 : 1232);
      requireGuard(Buffer.from(payload).equals(Buffer.from(capability.payload)), 'permit payload');
      // No await or caller callback between successful validation and ownership.
      permits.delete(issued);
      nextId++;
      busy = true;
      const reply: unknown = await signer(request, Uint8Array.from(payload));
      requireGuard(reply !== null && typeof reply === 'object' && !Array.isArray(reply), 'known terminal object');
      const terminal = reply as Record<string, unknown>;
      const terminalFields = terminal.kind === 'signed'
        ? ['instance', 'request_id', 'op', 'kind', 'signature_base64']
        : ['instance', 'request_id', 'op', 'kind', 'reason'];
      requireGuard(Object.keys(terminal).length === 5 && terminalFields.every(key => Object.hasOwn(terminal, key)), 'closed owned terminal fields');
      requireGuard(terminal.instance === request.instance && terminal.request_id === request.request_id && terminal.op === request.op, 'matching terminal identity');
      let result: SigningResult;
      if (terminal.kind === 'signed') {
        requireGuard(typeof terminal.signature_base64 === 'string', 'signed terminal shape');
        const signature = decodeBase64(terminal.signature_base64, 64);
        requireGuard(signature.byteLength === 64, 'signature length');
        result = Object.freeze({ kind: 'signed', requestId: request.request_id, signature });
      } else {
        requireGuard(terminal.kind === 'refused' && typeof terminal.reason === 'string', 'refusal terminal shape');
        result = Object.freeze({ kind: 'refused', requestId: request.request_id, reason: terminal.reason });
      }
      // A proved terminal consumes ID/permit even if its result is now stale.
      busy = false;
      requireGuard(sameBinding(trusted(source), capability.binding), 'late trusted binding changed');
      return result;
    },
  });
  return guard;
}

/** B2 source preparation only. These ports belong to a private Node caller.
 * A later real adapter supplies genuine HTTP identities; simulated controls
 * below do not establish an actual issuer, browser, or signing provenance.
 */
export type AuthCapturePort = Readonly<{
  source: BindingSource; request: object; response: object; responseRequest: object;
  /** Snapshot from the private Node Request observer, never a Page payload. */
  binding: TrustedBinding;
  requestUrl: string; requestMethod: string; requestContentType: string | null;
  requestBody: Uint8Array; responseContentType: string | null;
  responseContentLength: string | null; responseStatus: number;
  responseType: string; redirected: boolean; complete: boolean; success: boolean;
  /** Public challenge bytes only; never verify/logout, bearer or cookies. */
  readPublicBody: () => Promise<Uint8Array>;
}>;
export type AuthCaptureOptions = Readonly<{
  pins: BridgePins; apiOrigin: string; getTrustedBinding: () => TrustedBinding;
  guard: SigningGuard; now: () => bigint;
}>;
export type AuthCapturePermit = Readonly<{ permit: SigningPermit; message: Uint8Array; challengeId?: string }>;
export type AuthCaptureOwner = Readonly<{
  capture: (port: AuthCapturePort) => Promise<AuthCapturePermit>;
  observations: () => Readonly<{ parserReplayN: number; issuedN: number }>;
}>;

type AuthCase = Readonly<{ id: string; breaks: string; run: () => Promise<void> }>;
const authControls: AuthCase[] = [];
function authControl(id: string, breaks: string, run: () => Promise<void>) {
  authControls.push({ id, breaks, run });
}

// One literal public challenge from clients/ts/tests/auth.test.ts:9-16.
// This is a static golden vector, never a runtime canonical-message builder.
const goldenAuth = Object.freeze({
  schema_version: 1,
  challenge_id: 'abababababababababababababababababababababababababababababababab',
  wallet: '4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi',
  domain: '127.0.0.1:4173', audience: 'flashpoint-local-wallet-auth-v1',
  origin: 'http://127.0.0.1:4173',
  genesis: 'YMN9Qj5jPNp7j14VPcML1B6xGgcPWVZUGLFU3Mnyfaf',
  program: 'cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQPizuN',
  issued_at: '1000', expires_at: '1300', resources: Object.freeze(['profile', 'privacy', 'x']),
  message: 'Flashpoint local wallet authentication v1\nDomain: 127.0.0.1:4173\nAudience: flashpoint-local-wallet-auth-v1\nOrigin: http://127.0.0.1:4173\nGenesis: YMN9Qj5jPNp7j14VPcML1B6xGgcPWVZUGLFU3Mnyfaf\nProgram: cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQPizuN\nWallet: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\nNonce: abababababababababababababababababababababababababababababababab\nIssued-At: 1000\nExpires-At: 1300\nResources: profile privacy x\nThis signature authorizes local profile access, not spending or withdrawal.\n',
});
const goldenAuthBytes = () => Buffer.from(JSON.stringify(goldenAuth), 'utf8');
function authFixture() {
  const refs = source();
  const pins: BridgePins = {
    instance: '11'.repeat(32), candidateSha256: '22'.repeat(32), elfSha256: '33'.repeat(32),
    origin: goldenAuth.origin, genesis: goldenAuth.genesis, program: goldenAuth.program,
    knownWallets: [goldenAuth.wallet, '11111111111111111111111111111111'],
  };
  let binding: TrustedBinding = {
    ...refs, origin: pins.origin, navigationGeneration: '1', documentNonce: '44'.repeat(32),
    walletEpoch: '1', wallet: goldenAuth.wallet,
  };
  let clock = 1000n, body = goldenAuthBytes(), reads = 0;
  const calls: { request: SigningEnvelope; payload: Uint8Array }[] = [];
  const guard = createSigningGuard({ pins, getTrustedBinding: () => binding,
    signer: async (request, payload) => { calls.push({ request, payload }); return signed(request); },
  });
  const options: AuthCaptureOptions = {
    pins, apiOrigin: 'http://127.0.0.1:9911', guard,
    getTrustedBinding: () => binding, now: () => clock,
  };
  const owner = createAuthCaptureOwner(options), request = {}, response = {};
  const port: AuthCapturePort = {
    source: refs, request, response, responseRequest: request,
    binding: { ...binding },
    requestUrl: options.apiOrigin + '/v1/auth/challenge', requestMethod: 'POST',
    requestContentType: 'application/json', requestBody: Buffer.from(JSON.stringify({ wallet: goldenAuth.wallet })),
    responseContentType: 'application/json', responseContentLength: String(body.length),
    responseStatus: 200, responseType: 'basic', redirected: false, complete: true, success: true,
    readPublicBody: async () => { reads++; return Uint8Array.from(body); },
  };
  function row(payload = Buffer.from(goldenAuth.message), changes: Partial<SigningEnvelope> = {}): SigningEnvelope {
    return { schema: 'fp005-ram-wallet/v1', instance: pins.instance, request_id: '1', op: 'sign_message',
      candidate_sha256: pins.candidateSha256, elf_sha256: pins.elfSha256, genesis: pins.genesis, program: pins.program,
      wallet: goldenAuth.wallet, navigation_generation: binding.navigationGeneration,
      document_nonce: binding.documentNonce, wallet_epoch: binding.walletEpoch,
      payload_base64: Buffer.from(payload).toString('base64'), ...changes };
  }
  return { refs, pins, options, owner, port, calls, row, current: () => binding, reads: () => reads,
    change: (delta: Partial<TrustedBinding>) => { binding = { ...binding, ...delta }; },
    time: (value: bigint) => { clock = value; },
    body: (bytes: Uint8Array) => { body = Buffer.from(bytes); },
  };
}
type AuthFixture = ReturnType<typeof authFixture>;
async function authDenied(f: AuthFixture, port: AuthCapturePort, beforeRead = false) {
  await assert.rejects(f.owner.capture(port));
  assert.equal(f.owner.observations().issuedN, 0, 'rejection must issue no permit');
  assert.equal(f.calls.length, 0, 'rejection must call no signer');
  if (beforeRead) assert.equal(f.reads(), 0, 'metadata refusal must precede body read');
}
function responseBody(f: AuthFixture, bytes: Uint8Array): AuthCapturePort {
  f.body(bytes); return { ...f.port, responseContentLength: String(bytes.byteLength) };
}

authControl('auth-exact-capture-private-permit-single-parser-replay', 'browser JSON or a second HTTP/parser fetch admits a permit', async () => {
  const f = authFixture(), result = await f.owner.capture(f.port);
  assert.deepEqual(result.message, Uint8Array.from(Buffer.from(goldenAuth.message)));
  assert.equal(f.reads(), 1); assert.deepEqual(f.owner.observations(), { parserReplayN: 1, issuedN: 1 });
  assert.equal(f.calls.length, 0);
  assert.equal((await f.options.guard.dispatch(f.refs, wire(f.row()), result.permit)).kind, 'signed');
});

const authPortRefusals: readonly [string, Partial<AuthCapturePort>][] = [
  ['auth-method-get', { requestMethod: 'GET' }],
  ['auth-endpoint-verify', { requestUrl: 'http://127.0.0.1:9911/v1/auth/verify' }],
  ['auth-endpoint-logout', { requestUrl: 'http://127.0.0.1:9911/v1/auth/logout' }],
  ['auth-endpoint-query', { requestUrl: 'http://127.0.0.1:9911/v1/auth/challenge?x=1' }],
  ['auth-endpoint-origin-alias', { requestUrl: 'http://localhost:9911/v1/auth/challenge' }],
  ['auth-request-wallet', { requestBody: Buffer.from('{"wallet":"11111111111111111111111111111111"}') }],
  ['auth-request-extra-field', { requestBody: Buffer.from(JSON.stringify({ wallet: goldenAuth.wallet, extra: true })) }],
  ['auth-request-duplicate-wallet', { requestBody: Buffer.from('{"wallet":"' + goldenAuth.wallet + '","wallet":"' + goldenAuth.wallet + '"}') }],
  ['auth-request-content-type', { requestContentType: 'text/plain' }],
  ['auth-request-response-identity', { responseRequest: {} }],
  ['auth-response-incomplete', { complete: false }],
  ['auth-response-failed', { success: false }],
  ['auth-response-status', { responseStatus: 401 }],
  ['auth-response-unknown', { responseType: 'opaque' }],
  ['auth-response-redirected', { redirected: true }],
  ['auth-response-content-type', { responseContentType: 'text/plain' }],
  ['auth-response-length-missing', { responseContentLength: null }],
  ['auth-response-length-alias', { responseContentLength: '01' }],
  ['auth-response-length-over-cap', { responseContentLength: '16385' }],
];
for (const [id, delta] of authPortRefusals) {
  authControl(id, 'admitting unsupported HTTP identity/metadata/request before public-body read', async () => {
    const f = authFixture(); await authDenied(f, { ...f.port, ...delta }, true);
  });
}
const authBindingCases: readonly [string, Partial<TrustedBinding>][] = [
  ['origin', { origin: 'http://localhost:4173' }], ['navigation', { navigationGeneration: '2' }],
  ['document', { documentNonce: 'aa'.repeat(32) }], ['wallet-epoch', { walletEpoch: '2' }],
  ['wallet', { wallet: '11111111111111111111111111111111' }],
  ['browser', { browser: {} }], ['context', { context: {} }], ['page', { page: {} }], ['main-frame', { mainFrame: {} }],
];
for (const [name, delta] of authBindingCases) {
  authControl('auth-preawait-binding-' + name, 'accepting a capture from a stale trusted realm', async () => {
    const f = authFixture(); f.change(delta); await authDenied(f, f.port, true);
  });
  authControl('auth-postawait-binding-' + name, 'issuing a permit after a trusted realm changes', async () => {
    const f = authFixture(), d = deferred();
    const pending = observe(f.owner.capture({ ...f.port, readPublicBody: async () => { await d.promise; return goldenAuthBytes(); } }));
    await microtasks(); f.change(delta); d.release(undefined); await pending.settled;
    assert.equal(pending.state().kind, 'error'); assert.equal(f.owner.observations().issuedN, 0); assert.equal(f.calls.length, 0);
  });
}
authControl('auth-foreign-source-main-frame', 'accepting a supplied frame distinct from the trusted Node frame', async () => {
  const f = authFixture(); await authDenied(f, { ...f.port, source: { ...f.refs, mainFrame: {} } }, true);
});
for (const [id, key, value] of [
  ['auth-pin-origin', 'origin', 'http://127.0.0.1:4174'],
  ['auth-pin-genesis', 'genesis', '11111111111111111111111111111111'],
  ['auth-pin-program', 'program', '11111111111111111111111111111111'],
] as const) {
  authControl(id, 'using response identity instead of the independent policy pins', async () => {
    const f = authFixture(), owner = createAuthCaptureOwner({ ...f.options, pins: { ...f.pins, [key]: value } });
    await assert.rejects(owner.capture(f.port)); assert.equal(owner.observations().issuedN, 0); assert.equal(f.calls.length, 0);
  });
}
const authBodyCases: readonly [string, () => Uint8Array][] = [
  ['auth-body-over-cap', () => Buffer.alloc(16385, 32)],
  ['auth-body-invalid-utf8', () => Uint8Array.of(0xc3, 0x28)],
  ['auth-body-bom', () => Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), goldenAuthBytes()])],
  ['auth-body-duplicate-wallet', () => Buffer.from(JSON.stringify(goldenAuth).slice(0, -1) + ',"wallet":"' + goldenAuth.wallet + '"}')],
  ['auth-body-escape-alias', () => Buffer.from(JSON.stringify(goldenAuth).replace('"wallet":', '"\\u0077allet":'))],
  ['auth-body-extra-dto-field', () => Buffer.from(JSON.stringify({ ...goldenAuth, extra: true }))],
];
for (const [id, bytes] of authBodyCases) {
  authControl(id, 'issuing a permit from noncanonical or unbounded captured public bytes', async () => {
    const f = authFixture(); await authDenied(f, responseBody(f, bytes()));
  });
}
authControl('auth-body-exact-declared-length', 'ignoring a declared/actual body mismatch', async () => {
  const f = authFixture(); await authDenied(f, { ...f.port, responseContentLength: String(goldenAuthBytes().length - 1) });
});
const authSdkCases: readonly [string, Record<string, unknown>][] = [
  ['auth-sdk-origin', { origin: 'http://127.0.0.1:4174' }],
  ['auth-sdk-genesis', { genesis: '11111111111111111111111111111111' }],
  ['auth-sdk-program', { program: '11111111111111111111111111111111' }],
  ['auth-sdk-wallet', { wallet: '11111111111111111111111111111111' }],
  ['auth-sdk-nonce', { challenge_id: 'cd'.repeat(32) }],
  ['auth-sdk-resources', { resources: ['profile', 'privacy', 'spend'] }],
  ['auth-sdk-expiry', { expires_at: '1301' }],
  ['auth-sdk-canonical-message', { message: goldenAuth.message + ' ' }],
];
for (const [id, delta] of authSdkCases) {
  authControl(id, 'bypassing the existing SDK challenge policy/canonical validator', async () => {
    const f = authFixture(); await authDenied(f, responseBody(f, Buffer.from(JSON.stringify({ ...goldenAuth, ...delta }))));
  });
}
authControl('auth-sdk-clock-after-response-await', 'checking only capture-start time instead of current auth time', async () => {
  const f = authFixture(); await authDenied(f, { ...f.port, readPublicBody: async () => { f.time(1300n); return goldenAuthBytes(); } });
});
authControl('auth-trusted-binding-cloned-before-await', 'retaining the mutable trusted observation across a body await', async () => {
  const f = authFixture(), d = deferred(), observed = f.current();
  const pending = observe(f.owner.capture({ ...f.port, readPublicBody: async () => { await d.promise; return goldenAuthBytes(); } }));
  (observed as { documentNonce: string }).documentNonce = 'aa'.repeat(32);
  d.release(undefined); await pending.settled;
  assert.equal(pending.state().kind, 'error'); assert.equal(f.owner.observations().issuedN, 0); assert.equal(f.calls.length, 0);
});
authControl('auth-request-once', 'issuing two permits for the same genuine Request identity', async () => {
  const f = authFixture(); await f.owner.capture(f.port); await assert.rejects(f.owner.capture(f.port));
  assert.equal(f.owner.observations().issuedN, 1); assert.equal(f.calls.length, 0);
});
authControl('auth-nonce-once-across-requests', 'issuing another permit for a used nonce with a fresh Request', async () => {
  const f = authFixture(); await f.owner.capture(f.port); const request = {};
  await assert.rejects(f.owner.capture({ ...f.port, request, response: {}, responseRequest: request }));
  assert.equal(f.owner.observations().issuedN, 1); assert.equal(f.calls.length, 0);
});
authControl('auth-overlap-request-and-nonce-reserved', 'reserving request/nonce only after the final await permits duplicate issuance', async () => {
  const f = authFixture();
  const results = await Promise.allSettled([f.owner.capture(f.port), f.owner.capture(f.port)]);
  assert.equal(results.filter(row => row.status === 'fulfilled').length, 1);
  assert.equal(f.owner.observations().issuedN, 1); assert.equal(f.calls.length, 0);
});
authControl('auth-overlap-nonce-with-distinct-requests', 'request identity alone permits overlapping copies of one nonce', async () => {
  const f = authFixture(), request = {};
  const results = await Promise.allSettled([f.owner.capture(f.port), f.owner.capture({ ...f.port, request, response: {}, responseRequest: request })]);
  assert.equal(results.filter(row => row.status === 'fulfilled').length, 1);
  assert.equal(f.owner.observations().issuedN, 1); assert.equal(f.calls.length, 0);
});
authControl('auth-malformed-rejection-no-grant-then-valid-capture', 'creating an issuance for a malformed DTO or poisoning a later public capture', async () => {
  const f = authFixture(); await authDenied(f, responseBody(f, Buffer.from(JSON.stringify({ ...goldenAuth, extra: true }))));
  f.body(goldenAuthBytes()); const accepted = await f.owner.capture(f.port);
  assert.deepEqual(accepted.message, Uint8Array.from(Buffer.from(goldenAuth.message))); assert.equal(f.owner.observations().issuedN, 1);
});
authControl('auth-request-buffer-cloned-before-await', 'letting the caller mutate a validated request during capture', async () => {
  const f = authFixture(), pending = f.owner.capture(f.port);
  f.port.requestBody.fill(0); const result = await pending;
  assert.deepEqual(result.message, Uint8Array.from(Buffer.from(goldenAuth.message)));
});
authControl('auth-public-body-cloned-before-parser-await', 'retaining a mutable captured response buffer in the private payload', async () => {
  const f = authFixture(), bytes = goldenAuthBytes();
  const pending = f.owner.capture({ ...f.port, readPublicBody: async () => bytes });
  await microtasks(); bytes.fill(0);
  const result = await pending;
  assert.deepEqual(result.message, Uint8Array.from(Buffer.from(goldenAuth.message)));
});
authControl('auth-pins-snapshotted-at-owner-creation', 'mutating the caller policy while the owned capture is pending', async () => {
  const f = authFixture(); (f.pins as { program: string }).program = '11111111111111111111111111111111';
  const result = await f.owner.capture(f.port); assert.deepEqual(result.message, Uint8Array.from(Buffer.from(goldenAuth.message)));
});
authControl('auth-returned-payload-copy-and-one-use-b1-permit', 'letting returned payload mutation change the private permit or reuse it', async () => {
  const f = authFixture(), result = await f.owner.capture(f.port); result.message.fill(0);
  const guard = f.options.guard;
  await assert.rejects(guard.dispatch(f.refs, wire(f.row(Buffer.from(result.message))), result.permit));
  assert.equal(f.calls.length, 0);
  assert.equal((await guard.dispatch(f.refs, wire(f.row()), result.permit)).kind, 'signed');
  assert.deepEqual(f.calls[0]!.payload, Uint8Array.from(Buffer.from(goldenAuth.message)));
  await assert.rejects(guard.dispatch(f.refs, wire(f.row()), result.permit)); assert.equal(f.calls.length, 1);
});

/** Private Node capture owner. Pure ports establish mechanism behavior only;
 * a genuine Request/Response adapter remains a later serial unit.
 */
export function createAuthCaptureOwner(options: AuthCaptureOptions): AuthCaptureOwner {
  const pins = Object.freeze({ ...options.pins, knownWallets: Object.freeze([...options.pins.knownWallets]) });
  const apiOrigin = options.apiOrigin, getTrustedBinding = options.getTrustedBinding;
  const guard = options.guard, now = options.now;
  let issuedN = 0, parserReplayN = 0;
  const requests = new WeakMap<object, object>(), nonces = new Map<string, object>();
  const challengeFields = ['schema_version', 'challenge_id', 'wallet', 'domain', 'audience',
    'origin', 'genesis', 'program', 'issued_at', 'expires_at', 'resources', 'message'];
  const jsonType = (value: string | null) => /^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(value ?? '');
  function literalLoopback(value: string) {
    const url = new URL(value);
    requireGuard(url.origin === value && url.protocol === 'http:' &&
      ['127.0.0.1', '[::1]', 'localhost'].includes(url.hostname), 'auth literal loopback origin');
  }
  literalLoopback(pins.origin); literalLoopback(apiOrigin);
  function binding(value: TrustedBinding): TrustedBinding {
    return Object.freeze(Object.fromEntries(bindingFields.map(key => [key, value[key]]))) as TrustedBinding;
  }
  function sameBinding(left: TrustedBinding, right: TrustedBinding) {
    return bindingFields.every(key => left[key] === right[key]);
  }
  function trusted(source: BindingSource, expected: TrustedBinding) {
    const current = binding(getTrustedBinding());
    requireGuard(referenceFields.every(key => current[key] !== null && typeof current[key] === 'object' &&
      source[key] === current[key]), 'auth trusted Node references');
    requireGuard(current.origin === pins.origin && hex64.test(current.documentNonce) &&
      canonicalU64(current.navigationGeneration) && canonicalU64(current.walletEpoch) &&
      pins.knownWallets.includes(current.wallet), 'auth trusted origin/wallet/epochs');
    requireGuard(sameBinding(current, expected), 'auth captured binding changed');
  }
  function canonicalObject(bytes: Uint8Array): Record<string, unknown> {
    const text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
    const value: unknown = JSON.parse(text);
    requireGuard(value !== null && typeof value === 'object' && !Array.isArray(value), 'auth JSON object');
    requireGuard(JSON.stringify(value) === text, 'auth canonical public JSON');
    return value as Record<string, unknown>;
  }
  return Object.freeze({
    capture: async (port: AuthCapturePort) => {
      // Copy every Node-owned observation used after the first await.
      const source = Object.freeze(Object.fromEntries(referenceFields.map(key => [key, port.source[key]]))) as BindingSource;
      const expected = binding(port.binding), request = port.request, response = port.response;
      const responseRequest = port.responseRequest, readPublicBody = port.readPublicBody;
      const url = port.requestUrl, method = port.requestMethod;
      const contentType = port.responseContentType, length = port.responseContentLength;
      trusted(source, expected);
      requireGuard(request !== null && typeof request === 'object' && response !== null && typeof response === 'object' &&
        responseRequest === request && !requests.has(request), 'auth genuine matching unused HTTP references');
      requireGuard(url === apiOrigin + '/v1/auth/challenge' && method === 'POST' &&
        jsonType(port.requestContentType), 'auth public challenge request route');
      requireGuard(port.requestBody instanceof Uint8Array && port.requestBody.byteLength <= 16384, 'auth bounded request bytes');
      const requestBytes = Uint8Array.from(port.requestBody), requestBody = canonicalObject(requestBytes);
      requireGuard(Object.keys(requestBody).length === 1 && Object.hasOwn(requestBody, 'wallet') &&
        requestBody.wallet === expected.wallet, 'auth closed current wallet request');
      const requestWallet = expected.wallet;
      requireGuard(port.complete === true && port.success === true && port.responseStatus === 200 &&
        ['basic', 'cors', 'default'].includes(port.responseType) && port.redirected === false, 'auth known complete successful response');
      requireGuard(jsonType(contentType) && typeof length === 'string' && /^(0|[1-9][0-9]*)$/.test(length) &&
        length.length <= 5 && BigInt(length) <= 16384n, 'auth declared public body bounds');
      requireGuard(typeof readPublicBody === 'function', 'auth public body reader');
      const read = await readPublicBody();
      requireGuard(read instanceof Uint8Array && read.byteLength <= 16384 && read.byteLength === Number(length), 'auth exact captured body length');
      const body = Uint8Array.from(read), value = canonicalObject(body);
      requireGuard(Object.keys(value).length === challengeFields.length && challengeFields.every(key => Object.hasOwn(value, key)), 'auth closed public challenge DTO');
      requireGuard(typeof value.challenge_id === 'string', 'auth nonce identity');
      trusted(source, expected);
      const nonce = value.challenge_id, reservation = Object.freeze({});
      requireGuard(!requests.has(request) && !nonces.has(nonce), 'auth request/nonce already reserved');
      // Both identities are reserved synchronously before the SDK import/parse
      // awaits. Failed validation releases only this invocation's reservation.
      requests.set(request, reservation); nonces.set(nonce, reservation);
      try {
        const { createWalletAuthClient } = await import('../../../../clients/ts/dist/src/index.js');
        let replayN = 0;
        const captureOnlyFetch: typeof fetch = async (input, init) => {
          requireGuard(replayN === 0 && input === url && init?.method === 'POST' && typeof init.body === 'string' &&
            Buffer.from(init.body).equals(Buffer.from(requestBytes)), 'auth single exact parser-only replay');
          replayN++; parserReplayN++;
          return new Response(Uint8Array.from(body), { status: 200,
            headers: { 'content-type': contentType!, 'content-length': length! } });
        };
        const client = createWalletAuthClient(apiOrigin, {
          origin: pins.origin, genesis: pins.genesis, program: pins.program, now,
        }, { fetch: captureOnlyFetch });
        // The SDK alone validates canonical message, scope, pins and current
        // auth time after its asynchronous captured-response read.
        const challenge = await client.challenge(requestWallet);
        requireGuard(replayN === 1, 'auth parser replay required');
        trusted(source, expected);
        const message = Uint8Array.from(Buffer.from(challenge.message, 'utf8'));
        const permit = guard.issuePermit(source, 'sign_message', message);
        issuedN++;
        return Object.freeze({ permit, message: Uint8Array.from(message), challengeId: challenge.challenge_id });
      } catch (error) {
        if (requests.get(request) === reservation) requests.delete(request);
        if (nonces.get(nonce) === reservation) nonces.delete(nonce);
        throw error;
      }
    },
    observations: () => Object.freeze({ parserReplayN, issuedN }),
  });
}
async function runPureAuth(): Promise<void> {
  // Warm only the explicit auth test path; importing this fixture stays inert.
  await import('../../../../clients/ts/dist/src/index.js');
  let failed = 0;
  for (const test of authControls) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([test.run(), new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(Error('auth control exceeded 100ms')), 100);
      })]);
      process.stdout.write('PASS ' + test.id + '\n');
    } catch (error) {
      failed++; process.stdout.write('FAIL ' + test.id + ': ' + String(error) + '\n');
    } finally { if (timer !== undefined) clearTimeout(timer); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-b2.pure-controls/v1', evidence_class: 'simulated',
    baseline: 'new-feature-NON_ADMITTED-scaffold', n: authControls.length, failed,
    actual_http_n: 0, actual_signing_n: 0, joined_n: 0 }) + '\n');
  if (failed) process.exitCode = 1;
}

// C1 controls preceded compiled behavioral RED. Synthetic ports prove channel
// mechanisms only; they do not establish issuer/browser/stdio-child provenance.
const channelControls: PureCase[] = [];
function channelControl(id: string, breaks: string, run: () => Promise<void>) {
  channelControls.push({ id, breaks, run });
}
channelControl('c1-request-roundtrip', 'canonical B1 thirteen-field request', async () => {
  const row = fixture().row();
  assert.deepEqual(decodeChannelRequest(wire(row)), row);
  assert.deepEqual(encodeChannelRequest(row), wire(row));
});
for (const kind of ['signed', 'refused'] as const) {
  channelControl('c1-terminal-' + kind, 'canonical matching five-field terminal', async () => {
    const row = fixture().row(), terminal = (kind === 'signed' ? signed(row) : refused(row)) as ChannelTerminal;
    assert.deepEqual(decodeChannelTerminal(wire(terminal), row), terminal);
    assert.deepEqual(encodeChannelTerminal(terminal), wire(terminal));
  });
}
for (const [name, bytes] of [
  ['one-byte', Buffer.from('public\n')], ['multibyte', Buffer.from('é🙂\n')],
  ['exact8192', Buffer.from('x'.repeat(8191) + '\n')],
] as const) {
  channelControl('c1-frame-' + name, 'generic frame every split including UTF8 boundaries', async () => {
    for (let split = 0; split <= bytes.length; split++) {
      const reader = createChannelFrameReader();
      const frames = [...reader.push(bytes.subarray(0, split)), ...reader.push(bytes.subarray(split))];
      assert.deepEqual(frames, [Uint8Array.from(bytes)]); reader.end();
      assert.equal(reader.retainedBytes(), 0);
    }
    const reader = createChannelFrameReader(); let frames: Uint8Array[] = [];
    for (const byte of bytes) frames = frames.concat(reader.push(Uint8Array.of(byte)));
    assert.deepEqual(frames, [Uint8Array.from(bytes)]); reader.end();
  });
}
for (const [name, bytes] of [
  ['over8192', Buffer.from('x'.repeat(8192) + '\n')], ['invalid-utf8', Uint8Array.of(255, 10)],
  ['bom', Buffer.from('\ufeff{}\n')], ['crlf', Buffer.from('{}\r\n')],
  ['two-frames', Buffer.from('{}\n{}\n')], ['truncated', Buffer.from('{}')],
  ['truncated-utf8', Uint8Array.of(0xf0, 0x9f)],
] as const) {
  channelControl('c1-frame-refuse-' + name, 'bounded fatal UTF8 single LF reader', async () => {
    const reader = createChannelFrameReader();
    assert.throws(() => { reader.push(bytes); reader.end(); });
    assert.ok(reader.retainedBytes() <= 8192);
    assert.throws(() => reader.push(Buffer.from('{}\n')), /poisoned/);
  });
}
for (const [name, change] of [
  ['schema', { schema: 'other' }], ['op', { op: 'buy' }], ['id-zero', { request_id: '0' }],
  ['id-alias', { request_id: '01' }], ['id-overflow', { request_id: '18446744073709551616' }],
  ['instance', { instance: 'GG'.repeat(32) }], ['candidate', { candidate_sha256: 'X' }],
  ['elf', { elf_sha256: 'X' }], ['genesis', { genesis: '0' }], ['program', { program: '0' }],
  ['wallet', { wallet: '0' }], ['navigation', { navigation_generation: '01' }],
  ['nonce', { document_nonce: 'X' }], ['epoch', { wallet_epoch: '0' }],
  ['base64', { payload_base64: 'AR==' }], ['base64-unpadded', { payload_base64: 'AQI' }],
  ['auth-size', { payload_base64: Buffer.alloc(4097).toString('base64') }],
  ['transaction-size', { op: 'sign_transaction', payload_base64: Buffer.alloc(1233).toString('base64') }],
] as const) {
  channelControl('c1-request-refuse-' + name, 'reuse B1 closed request codecs', async () => {
    assert.throws(() => decodeChannelRequest(wire({ ...fixture().row(), ...change })));
  });
}
for (const name of ['duplicate', 'reordered', 'escape', 'whitespace', 'type', 'extra']) {
  channelControl('c1-request-alias-' + name, 'raw canonical equality', async () => {
    const row = fixture().row(), raw = JSON.stringify(row);
    const { request_id, ...rest } = row;
    const changed = name === 'duplicate' ? raw.replace('{', '{"schema":"other",')
      : name === 'reordered' ? JSON.stringify({ request_id, ...rest })
      : name === 'escape' ? raw.replace('schema', '\\u0073chema')
      : name === 'whitespace' ? raw.replace('{', '{ ')
      : name === 'type' ? JSON.stringify({ ...row, request_id: 1 })
      : JSON.stringify({ ...row, extra: 'x' });
    assert.throws(() => decodeChannelRequest(Buffer.from(changed + '\n')));
  });
}
for (const name of ['instance', 'id', 'op', 'signature-short', 'signature-alias', 'reason-size', 'reason-dynamic', 'extra', 'duplicate', 'reordered', 'escape', 'whitespace']) {
  channelControl('c1-terminal-refuse-' + name, 'known canonical correlated static terminal', async () => {
    const row = fixture().row(); let reply: Record<string, unknown> = signed(row) as Record<string, unknown>;
    if (name === 'instance') reply.instance = '99'.repeat(32);
    if (name === 'id') reply.request_id = '2';
    if (name === 'op') reply.op = 'sign_transaction';
    if (name === 'signature-short') reply.signature_base64 = 'AQID';
    if (name === 'signature-alias') reply.signature_base64 = String(reply.signature_base64).slice(0, -2);
    if (name.startsWith('reason')) reply = { ...(refused(row) as object), reason: name === 'reason-size' ? 'x'.repeat(257) : 'exception with body' };
    if (name === 'extra') reply.body = 'public but forbidden';
    let raw = JSON.stringify(reply);
    if (name === 'duplicate') raw = raw.replace('{', '{"request_id":"1",');
    if (name === 'reordered') raw = JSON.stringify({ kind: reply.kind, ...reply });
    if (name === 'escape') raw = raw.replace('instance', '\\u0069nstance');
    if (name === 'whitespace') raw = ' ' + raw;
    assert.throws(() => decodeChannelTerminal(Buffer.from(raw + '\n'), row));
  });
}
function channelFixture(writeError = false) {
  const writes: Uint8Array[] = [];
  const transport = createPrivateSignerTransport({ write: async bytes => {
    writes.push(Uint8Array.from(bytes)); if (writeError) throw Error('synthetic write error');
  } });
  const f = fixture(transport.signer);
  return { ...f, transport, writes };
}
for (const kind of ['signed', 'refused'] as const) {
  channelControl('c1-transport-known-' + kind, 'B1 reserves before write and consumes known ID', async () => {
    const f = channelFixture(), row = f.row();
    const first = observe(f.guard.dispatch(f.refs, wire(row), permit(f)));
    await microtasks(); assert.equal(f.writes.length, 1);
    await assert.rejects(f.guard.dispatch(f.refs, wire(row), permit(f)));
    f.transport.receive(wire(kind === 'signed' ? signed(row) as object : refused(row) as object));
    await first.settled; assert.equal(first.state().kind, 'value');
    assert.equal(f.transport.state(), 'idle');
    const next = observe(f.guard.dispatch(f.refs, wire(f.row({ request_id: '2' })), permit(f)));
    await microtasks(); assert.equal(f.writes.length, 2);
    f.transport.receive(wire(refused(f.row({ request_id: '2' })) as object));
    await next.settled; assert.equal(next.state().kind, 'value');
  });
}
for (const event of ['write-error', 'cancel', 'timeout', 'eof', 'wrong', 'malformed', 'late', 'duplicate', 'unsolicited'] as const) {
  channelControl('c1-transport-poison-' + event, 'uncertainty never resets B1 or proves child absence', async () => {
    const f = channelFixture(event === 'write-error'), row = f.row();
    if (event === 'unsolicited') { assert.throws(() => f.transport.receive(wire(signed(row) as object))); }
    const pending = observe(f.guard.dispatch(f.refs, wire(row), permit(f))); await microtasks();
    if (event === 'cancel' || event === 'late') f.transport.cancel();
    if (event === 'timeout') f.transport.timeout();
    if (event === 'eof') f.transport.eof();
    if (event === 'wrong') assert.throws(() => f.transport.receive(wire(signed(f.row({ request_id: '2' })) as object)));
    if (event === 'malformed') assert.throws(() => f.transport.receive(Buffer.from('{\n')));
    if (event === 'duplicate') {
      f.transport.receive(wire(signed(row) as object)); await pending.settled;
      assert.throws(() => f.transport.receive(wire(signed(row) as object)));
    }
    if (event === 'late') assert.throws(() => f.transport.receive(wire(signed(row) as object)));
    assert.equal(f.transport.state(), 'poisoned');
    await assert.rejects(f.guard.dispatch(f.refs, wire(f.row({ request_id: '2' })), permit(f)));
    assert.equal('reset' in f.transport, false);
  });
}
channelControl('c1-b1-independent-pins', 'valid syntax wrong trusted pins never writes', async () => {
  for (const key of ['instance', 'candidate_sha256', 'elf_sha256', 'genesis', 'program', 'wallet', 'navigation_generation', 'document_nonce', 'wallet_epoch'] as const) {
    const f = channelFixture(); const row = f.row();
    const changed = ['genesis', 'program', 'wallet'].includes(key) ? f.pins.knownWallets[1]! : key.includes('generation') || key === 'wallet_epoch' ? '2' : '99'.repeat(32);
    await assert.rejects(f.guard.dispatch(f.refs, wire({ ...row, [key]: changed }), permit(f)));
    assert.equal(f.writes.length, 0);
  }
});
for (const [op, size] of [['sign_message', 4096], ['sign_transaction', 1232]] as const) {
  channelControl('c1-request-max-' + op, 'payload maximum and canonical u64 maximum accepted', async () => {
    const row = fixture().row({ op, request_id: '18446744073709551615', navigation_generation: '18446744073709551615',
      wallet_epoch: '18446744073709551615', payload_base64: Buffer.alloc(size).toString('base64') });
    assert.deepEqual(decodeChannelRequest(wire(row)), row);
  });
}
channelControl('c1-frame-bound-before-append', 'incomplete chunks cannot exceed retained bound', async () => {
  const reader = createChannelFrameReader(); assert.deepEqual(reader.push(Buffer.alloc(8191, 120)), []);
  assert.equal(reader.retainedBytes(), 8191); assert.throws(() => reader.push(Buffer.from('xx')));
  assert.ok(reader.retainedBytes() <= 8192);
});
channelControl('c1-write-await-reservation', 'B1 busy reserved before asynchronous transport write', async () => {
  const wait = deferred(); let writes = 0;
  const transport = createPrivateSignerTransport({ write: async _bytes => { writes++; await wait.promise; } });
  const f = fixture(transport.signer), pending = observe(f.guard.dispatch(f.refs, wire(f.row()), permit(f)));
  await microtasks(); assert.equal(writes, 1); assert.equal(pending.state().kind, 'pending');
  await assert.rejects(f.guard.dispatch(f.refs, wire(f.row()), permit(f))); assert.equal(writes, 1);
  wait.release(undefined); await microtasks(); transport.receive(wire(refused(f.row()) as object));
  await pending.settled; assert.equal(pending.state().kind, 'value');
});
channelControl('c1-invalid-frame-every-split', 'fatal UTF8 and canonical single LF independent of chunking', async () => {
  for (const bytes of [Uint8Array.of(255, 10), Uint8Array.of(0xf0, 0x9f), Buffer.from('\ufeff{}\n'),
    Buffer.from('{}\r\n'), Buffer.from('{}\n{}\n')]) {
    for (let split = 0; split <= bytes.length; split++) {
      const reader = createChannelFrameReader();
      assert.throws(() => { reader.push(bytes.subarray(0, split)); reader.push(bytes.subarray(split)); reader.end(); });
      assert.ok(reader.retainedBytes() <= 8192);
    }
  }
});

/** C1 pure public channel codecs. Existing B1 alone owns IDs, permits, busy
 * and browser binding admission; these functions grant no signing authority. */
type ChannelTerminal = Readonly<{
  instance: string; request_id: string; op: SigningOp; kind: 'signed'; signature_base64: string;
}> | Readonly<{
  instance: string; request_id: string; op: SigningOp; kind: 'refused'; reason: string;
}>;
// Reuse B1's exact request and payload codecs without another permit owner.
const channelRequestOwner = Object.freeze({ parse: parseEnvelope, fields: envelopeFields, base64: decodeBase64 });
const channelStaticReasons = ['needs_characterization', 'request_refused', 'non_admitted', 'synthetic owned terminal refusal'] as const;
export function encodeChannelRequest(request: SigningEnvelope): Uint8Array {
  const bytes = wire(request); decodeChannelRequest(bytes); return bytes;
}
export function decodeChannelRequest(bytes: Uint8Array): SigningEnvelope {
  const request = channelRequestOwner.parse(bytes);
  channelRequestOwner.base64(request.payload_base64, request.op === 'sign_message' ? 4096 : 1232);
  return request;
}
function parseChannelTerminal(bytes: Uint8Array): ChannelTerminal {
  requireGuard(bytes instanceof Uint8Array && bytes.byteLength <= 8192, 'terminal size/type');
  const text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
  requireGuard(text.endsWith('\n') && text.indexOf('\n') === text.length - 1, 'terminal single LF');
  const parsed: unknown = JSON.parse(text.slice(0, -1));
  requireGuard(parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed), 'terminal object');
  const row = parsed as Record<string, unknown>;
  const keys = ['instance', 'request_id', 'op', 'kind', row.kind === 'signed' ? 'signature_base64' : 'reason'];
  requireGuard(Object.keys(row).length === 5 && Object.keys(row).every((key, i) => key === keys[i]), 'terminal ordered closed fields');
  requireGuard(keys.every(key => typeof row[key] === 'string') && JSON.stringify(row) + '\n' === text, 'terminal canonical JSON');
  requireGuard(hex64.test(row.instance as string) && canonicalU64(row.request_id), 'terminal identity syntax');
  requireGuard(row.op === 'sign_message' || row.op === 'sign_transaction', 'terminal operation');
  if (row.kind === 'signed') {
    requireGuard(channelRequestOwner.base64(row.signature_base64 as string, 64).byteLength === 64, 'terminal signature64');
  } else {
    requireGuard(row.kind === 'refused' && Buffer.byteLength(row.reason as string, 'utf8') <= 256
      && channelStaticReasons.some(reason => reason === row.reason), 'terminal static refusal');
  }
  return Object.freeze(row) as ChannelTerminal;
}
export function encodeChannelTerminal(terminal: ChannelTerminal): Uint8Array {
  const bytes = wire(terminal); parseChannelTerminal(bytes); return bytes;
}
export function decodeChannelTerminal(bytes: Uint8Array, request: SigningEnvelope): ChannelTerminal {
  const terminal = parseChannelTerminal(bytes);
  requireGuard(terminal.instance === request.instance && terminal.request_id === request.request_id
    && terminal.op === request.op, 'terminal correlation');
  return terminal;
}
export type ChannelFrameReader = Readonly<{
  push: (chunk: Uint8Array) => Uint8Array[]; end: () => void; retainedBytes: () => number;
}>;
export function createChannelFrameReader(): ChannelFrameReader {
  const storage = new Uint8Array(8192);
  const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
  let size = 0, completed = false, poisoned = false, firstText = true;
  function fail(): never { poisoned = true; throw Error('FP-005 C1 poisoned frame'); }
  return Object.freeze({ push: (chunk: Uint8Array) => {
    if (poisoned) return fail();
    if (!(chunk instanceof Uint8Array) || chunk.byteLength > 8192 - size || (completed && chunk.byteLength > 0)) return fail();
    if (chunk.byteLength === 0) return [];
    const lf = chunk.indexOf(10);
    if (lf !== -1 && (lf !== chunk.byteLength - 1 || (lf > 0 ? chunk[lf - 1] : storage[size - 1]) === 13)) return fail();
    let text: string;
    try { text = decoder.decode(chunk, { stream: lf === -1 }); } catch { return fail(); }
    if (firstText && text.length > 0) {
      firstText = false; if (text.startsWith('\ufeff')) return fail();
    }
    // Check the complete byte bound before retaining any caller bytes.
    storage.set(chunk, size); size += chunk.byteLength;
    if (lf === -1) return [];
    const frame = storage.slice(0, size); size = 0; completed = true;
    return [frame];
  }, end: () => { if (poisoned || !completed) fail(); }, retainedBytes: () => size });
}
export type PrivateChannelPort = Readonly<{ write: (publicFrame: Uint8Array) => Promise<void> }>;
export type PrivateSignerTransport = Readonly<{
  signer: SigningGuardOptions['signer']; receive: (chunk: Uint8Array) => void;
  cancel: () => void; timeout: () => void; eof: () => void;
  state: () => 'idle' | 'awaiting' | 'poisoned';
}>;
/** Node-private signer callback seam: only B1 invokes signer after reservation.
 * No stdio child/startup, reset, second sequence owner or closure claim. */
export function createPrivateSignerTransport(port: PrivateChannelPort): PrivateSignerTransport {
  type Pending = { request: SigningEnvelope; reader: ChannelFrameReader; written: boolean;
    terminal?: ChannelTerminal; resolve: (terminal: ChannelTerminal) => void; reject: (error: Error) => void };
  let state: 'idle' | 'awaiting' | 'poisoned' = 'idle', pending: Pending | undefined;
  function poison(): Error {
    const error = Error('FP-005 C1 poisoned transport'); state = 'poisoned';
    pending?.reject(error); pending = undefined; return error;
  }
  function finish(owner: Pending) {
    if (pending === owner && state === 'awaiting' && owner.written && owner.terminal !== undefined) {
      pending = undefined; state = 'idle'; owner.resolve(owner.terminal);
    }
  }
  return Object.freeze({ signer: (request: SigningEnvelope, payload: Uint8Array): Promise<unknown> => {
    if (state !== 'idle') return Promise.reject(poison());
    let bytes: Uint8Array;
    try {
      bytes = encodeChannelRequest(request);
      requireGuard(Buffer.from(channelRequestOwner.base64(request.payload_base64, request.op === 'sign_message' ? 4096 : 1232))
        .equals(Buffer.from(payload)), 'transport payload correlation');
    } catch { return Promise.reject(poison()); }
    // B1 has already consumed its permit and reserved its ID/busy before entry.
    return new Promise((resolve, reject) => {
      const owner: Pending = { request, reader: createChannelFrameReader(), written: false, resolve, reject };
      pending = owner; state = 'awaiting';
      try {
        Promise.resolve(port.write(bytes)).then(() => { owner.written = true; finish(owner); }, () => poison());
      } catch { poison(); }
    });
  }, receive: (chunk: Uint8Array) => {
    const owner = pending;
    if (state !== 'awaiting' || owner === undefined || owner.terminal !== undefined) throw poison();
    try {
      for (const bytes of owner.reader.push(chunk)) {
        owner.reader.end(); owner.terminal = decodeChannelTerminal(bytes, owner.request);
      }
    } catch { throw poison(); }
    finish(owner);
  }, cancel: () => { poison(); }, timeout: () => { poison(); }, eof: () => { poison(); }, state: () => state });
}
async function runPureChannel(): Promise<void> {
  let failed = 0;
  for (const test of channelControls) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([test.run(), new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(Error('channel control exceeded 3000ms')), 3000);
      })]); process.stdout.write('PASS ' + test.id + '\n');
    } catch (error) { failed++; process.stdout.write('FAIL ' + test.id + ': ' + String(error) + '\n'); }
    finally { if (timer !== undefined) clearTimeout(timer); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-c1.pure-controls/v1', evidence_class: 'simulated',
    baseline: 'new-feature-NON_ADMITTED-scaffold', n: channelControls.length, failed,
    actual_stdio_child_n: 0, actual_browser_n: 0, actual_signing_n: 0, joined_n: 0 }) + '\n');
  if (failed) process.exitCode = 1;
}


// B3 independent synthetic controls are SOURCE_ONLY: NOT_RUN, no admission.
// They specify intended behavior before the callable refusal scaffold below.
const browserControls: PureCase[] = [];
function browserControl(id: string, breaks: string, run: () => Promise<void>) {
  browserControls.push({ id, breaks, run });
}
function browserFixture() {
  const auth = authFixture(), refs = auth.refs;
  const context: NativeBrowserContext = Object.assign(refs.context, { browser: () => refs.browser });
  const page: NativeBrowserPage = Object.assign(refs.page, { context: () => context, mainFrame: () => refs.mainFrame });
  const selected = { browser: refs.browser, context, page, mainFrame: refs.mainFrame };
  const native: NativeBrowserBindingSource = { context, page, frame: refs.mainFrame };
  const events: string[] = [], captures: AuthCapturePort[] = [], installs: string[] = [];
  let finish: () => Promise<Error | null> = async () => null;
  let read: () => Promise<Uint8Array> = async () => Uint8Array.from(goldenAuthBytes());
  let install: () => Promise<void> = async () => {};
  const accounts: readonly BrowserPublicAccount[] = [
    Object.freeze({ address: goldenAuth.wallet, publicKey: Uint8Array.from(Array(32).fill(1)),
      chains: [('solana:' + goldenAuth.genesis) as `solana:${string}`], features: ['solana:signMessage', 'solana:signTransaction'] as const, label: 'operator' }),
    Object.freeze({ address: '11111111111111111111111111111111', publicKey: new Uint8Array(32),
      chains: [('solana:' + goldenAuth.genesis) as `solana:${string}`], features: ['solana:signMessage', 'solana:signTransaction'] as const, label: 'buyer' }),
  ];
  const headers = Object.create(null) as Record<string, string>;
  headers['content-type'] = 'application/json'; headers['content-length'] = String(goldenAuthBytes().length);
  // Only the public challenge projection may touch these objects.
  for (const key of ['authorization', 'cookie', 'set-cookie']) Object.defineProperty(headers, key,
    { enumerable: true, get: () => { throw Error('private header touched'); } });
  let requestBodyReads = 0;
  const requestBytes = Buffer.from('{"wallet":"4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi"}');
  const requestHeaders = Object.create(null) as Record<string, string>;
  requestHeaders['content-type'] = 'application/json';
  Object.defineProperty(requestHeaders, 'authorization', { enumerable: true,
    get: () => { throw Error('private request header touched'); } });
  const request: BrowserChallengeRequest = {
    url: () => 'http://127.0.0.1:9911/v1/auth/challenge', method: () => 'POST',
    frame: () => refs.mainFrame, serviceWorker: () => null,
    headers: () => requestHeaders,
    postDataBuffer: () => { requestBodyReads++; return requestBytes; },
    redirectedFrom: () => null, redirectedTo: () => null,
  };
  const response: BrowserChallengeResponse = {
    request: () => request, status: () => 200, ok: () => true, fromServiceWorker: () => false,
    headers: () => headers,
    finished: async () => { events.push('finished'); return finish(); },
    body: async () => { events.push('body'); return read(); },
  };
  const options: BrowserWalletAdapterOptions = {
    selected, pins: auth.pins, apiOrigin: 'http://127.0.0.1:9911',
    getTrustedBinding: auth.current, guard: auth.options.guard,
    captureOwner: { capture: async port => { captures.push(port); return auth.owner.capture(port); },
      observations: auth.owner.observations },
    accounts, channel: { cancel: () => { events.push('channel-cancel'); },
      timeout: () => { events.push('channel-timeout'); }, eof: () => { events.push('channel-eof'); } },
    newDocumentNonce: () => '66'.repeat(32),
    commitDocumentNonce: nonce => { events.push('commit-nonce'); auth.change({ documentNonce: nonce }); },
    installCurrentRealm: async (_source, nonce) => { installs.push(nonce); await install(); },
    invalidateNodeRealm: () => { auth.change({ navigationGeneration: '2' }); },
    commitWallet: account => { events.push('wallet-epoch'); auth.change({ wallet: account.address, walletEpoch: '2' }); },
    // An existing Kit codec is injected later; this synthetic port never decodes.
    packetCodec: { signLegacy: async () => { throw Error('synthetic codec not configured'); } },
  };
  const adapter = createBrowserWalletAdapter(options);
  const input: BrowserSignMessageInput = { account: accounts[0]!, message: Buffer.from(goldenAuth.message) };
  return { auth, refs, native, selected, options, adapter, accounts, request, response, input,
    events, captures, installs, headers, requestBytes, requestBodyReads: () => requestBodyReads,
    finish: (value: typeof finish) => { finish = value; }, read: (value: typeof read) => { read = value; },
    install: (value: typeof install) => { install = value; },
  };
}
type BrowserFixture = ReturnType<typeof browserFixture>;
async function browserPrepared(f: BrowserFixture) {
  await f.adapter.installRealm(f.native);
  f.adapter.observeChallengeRequest(f.request);
}
async function browserRefusal(f: BrowserFixture, invoke: () => unknown | Promise<unknown>) {
  const before = f.auth.calls.length;
  await assert.rejects(async () => { await invoke(); });
  assert.equal(f.auth.calls.length, before, 'no signer call on refused browser input');
}
for (const kind of ['signed', 'refused'] as const) {
  browserControl('b3-owned-next-id-' + kind, 'B1 alone advances ID after each known terminal', async () => {
    const f = fixture(row => Promise.resolve(kind === 'signed' ? signed(row) : refused(row)));
    for (const id of ['1', '2']) {
      const result = await f.guard.dispatchOwned(f.refs, 'sign_message', Uint8Array.of(1, 2, 3), permit(f));
      assert.equal(result.kind, kind); assert.equal(result.requestId, id);
    }
    assert.deepEqual(f.calls.map(call => call.request.request_id), ['1', '2']);
    assert.deepEqual(f.calls[0]!.request, f.row());
  });
}
browserControl('b3-owned-reservation-before-await', 'single private B1 reservation before signer await; overlap refuses', async () => {
  const d = deferred(), f = fixture(() => d.promise);
  const first = observe(f.guard.dispatchOwned(f.refs, 'sign_message', Uint8Array.of(1, 2, 3), permit(f)));
  try {
    assert.equal(f.calls.length, 1);
    await assert.rejects(f.guard.dispatchOwned(f.refs, 'sign_message', Uint8Array.of(1, 2, 3), permit(f)));
    assert.equal(f.calls.length, 1);
  } finally { d.release(signed(f.row())); await first.settled; }
  assert.equal(first.state().kind, 'value');
});
for (const terminal of ['foreign', 'eof', 'unknown'] as const) {
  browserControl('b3-owned-poison-' + terminal, 'uncertain terminal never reissues or resets B1 ID', async () => {
    const f = fixture(async row => { if (terminal === 'eof') throw Error('synthetic EOF');
      return terminal === 'foreign' ? { ...signed(row) as object, request_id: '2' } : {}; });
    await assert.rejects(f.guard.dispatchOwned(f.refs, 'sign_message', Uint8Array.of(1, 2, 3), permit(f)));
    await assert.rejects(f.guard.dispatchOwned(f.refs, 'sign_message', Uint8Array.of(1, 2, 3), permit(f)));
    assert.equal(f.calls.length, 1, 'first failed signer attempt poisons this owner');
  });
}
browserControl('b3-old-dispatch-unchanged', 'existing B1 entry remains the same owner and same envelope', async () => {
  const f = fixture(); const result = await f.guard.dispatch(f.refs, wire(f.row()), permit(f));
  assert.equal(result.requestId, '1'); assert.equal(f.calls.length, 1);
});
browserControl('b3-native-source-map', 'real BindingSource has frame, never browser/mainFrame supplied by Page', async () => {
  const f = browserFixture(); assert.deepEqual(f.adapter.mapBinding(f.native), f.refs);
});
for (const field of ['context', 'page', 'frame'] as const) {
  browserControl('b3-foreign-' + field, 'independently selected root rejects foreign native references', async () => {
    const f = browserFixture(); assert.throws(() => f.adapter.mapBinding({ ...f.native, [field]: {} } as NativeBrowserBindingSource));
    assert.equal(f.auth.calls.length, 0);
  });
}
browserControl('b3-foreign-root-browser', 'context browser ownership checked independently', async () => {
  const f = browserFixture(); Object.assign(f.selected.context, { browser: () => ({}) });
  assert.throws(() => f.adapter.mapBinding(f.native));
});
browserControl('b3-node-nonce-current-realm', 'Node generates and commits nonce before current realm install', async () => {
  const f = browserFixture(); await f.adapter.installRealm(f.native);
  assert.deepEqual(f.installs, ['66'.repeat(32)]); assert.equal(f.auth.current().documentNonce, '66'.repeat(32));
  assert.equal(f.events[0], 'commit-nonce');
});
for (const order of ['response-first', 'callback-first', 'callback-before-request'] as const) {
  browserControl('b3-capture-order-' + order, 'same Request-keyed deferred handles causal arrival orders', async () => {
    const f = browserFixture(); await f.adapter.installRealm(f.native);
    if (order !== 'callback-before-request') f.adapter.observeChallengeRequest(f.request);
    let pending: ReturnType<typeof observe<readonly BrowserSignMessageOutput[]>> | undefined;
    if (order !== 'response-first') {
      pending = observe(f.adapter.signMessage(f.native, f.input)); await microtasks();
      assert.equal(pending.state().kind, 'pending'); assert.equal(f.auth.calls.length, 0);
    }
    if (order === 'callback-before-request') f.adapter.observeChallengeRequest(f.request);
    await f.adapter.observeChallengeResponse(f.response);
    const result = pending ? (await pending.settled, pending.state()) :
      { kind: 'value' as const, value: await f.adapter.signMessage(f.native, f.input) };
    assert.equal(result.kind, 'value'); if (result.kind !== 'value') assert.fail('capture must settle');
    assert.equal(result.value.length, 1); assert.deepEqual(result.value[0]!.signedMessage, f.input.message);
    assert.deepEqual(result.value[0]!.signature, Uint8Array.from(Array(64).fill(7)));
    assert.equal(result.value[0]!.signatureType, 'ed25519');
    assert.deepEqual(f.events, ['commit-nonce', 'finished', 'body']);
    assert.equal(f.captures.length, 1); assert.equal(f.captures[0]!.responseRequest, f.request);
    assert.equal(f.captures[0]!.responseType, 'cors', 'derived from configured distinct origins, never FetchResponse.type');
    assert.equal(f.captures[0]!.complete, true); assert.equal(f.captures[0]!.redirected, false);
  });
}
const requestRejections: readonly (readonly [string, Partial<BrowserChallengeRequest>])[] = [
  ['get', { method: () => 'GET' }], ['verify', { url: () => 'http://127.0.0.1:9911/v1/auth/verify' }],
  ['logout', { url: () => 'http://127.0.0.1:9911/v1/auth/logout' }],
  ['foreign-origin', { url: () => 'http://127.0.0.1:9912/v1/auth/challenge' }],
  ['alias-origin', { url: () => 'http://localhost:9911/v1/auth/challenge' }],
  ['subframe', { frame: () => ({}) }], ['service-worker', { serviceWorker: () => ({}) }],
  ['redirect-from', { redirectedFrom: () => ({}) as BrowserChallengeRequest }],
  ['redirect-to', { redirectedTo: () => ({}) as BrowserChallengeRequest }],
  ['wrong-type', { headers: () => ({ 'content-type': 'text/plain' }) }],
  ['extra-body', { postDataBuffer: () => Buffer.from('{"wallet":"x","request_id":"1"}') }],
  ['absent-body', { postDataBuffer: () => null }], ['oversize-body', { postDataBuffer: () => new Uint8Array(16385) }],
];
for (const [id, delta] of requestRejections) browserControl('b3-request-' + id,
  'classification precedes deferred/public projection; never captures a private route', async () => {
    const f = browserFixture(); await f.adapter.installRealm(f.native);
    assert.throws(() => f.adapter.observeChallengeRequest({ ...f.request, ...delta }));
    assert.equal(f.captures.length, 0); assert.equal(f.auth.calls.length, 0); assert.equal(f.events.includes('body'), false);
    if (!['extra-body', 'absent-body', 'oversize-body'].includes(id)) assert.equal(f.requestBodyReads(), 0, 'classification precedes body projection');
  });
const responseRejections: readonly (readonly [string, Partial<BrowserChallengeResponse>])[] = [
  ['foreign-request', { request: () => ({}) as BrowserChallengeRequest }], ['status', { status: () => 201 }],
  ['not-ok', { ok: () => false }], ['service-worker', { fromServiceWorker: () => true }],
  ['content-type', { headers: () => ({ 'content-type': 'text/html', 'content-length': '5' }) }],
  ['absent-length', { headers: () => ({ 'content-type': 'application/json' }) }],
  ['aliased-length', { headers: () => ({ 'content-type': 'application/json', 'content-length': '01' }) }],
  ['overlength', { headers: () => ({ 'content-type': 'application/json', 'content-length': '16385' }) }],
];
for (const [id, delta] of responseRejections) browserControl('b3-response-' + id,
  'correlated complete public response metadata refuses before body allocation', async () => {
    const f = browserFixture(); await browserPrepared(f);
    await browserRefusal(f, () => f.adapter.observeChallengeResponse({ ...f.response, ...delta }));
    assert.equal(f.events.includes('body'), false); assert.equal(f.captures.length, 0);
  });
for (const phase of ['finish-error', 'finish-reject', 'short-body', 'long-body', 'read-reject'] as const) {
  browserControl('b3-response-' + phase, 'successful finish and exact declared length precede B2 permit', async () => {
    const f = browserFixture(); await browserPrepared(f);
    if (phase === 'finish-error') f.finish(async () => Error('synthetic finish'));
    if (phase === 'finish-reject') f.finish(async () => { throw Error('synthetic finish rejection'); });
    if (phase === 'short-body') f.read(async () => goldenAuthBytes().subarray(1));
    if (phase === 'long-body') f.read(async () => Buffer.concat([goldenAuthBytes(), Buffer.from(' ')]));
    if (phase === 'read-reject') f.read(async () => { throw Error('synthetic body rejection'); });
    await browserRefusal(f, () => f.adapter.observeChallengeResponse(f.response));
    assert.equal(f.auth.owner.observations().issuedN, 0);
    if (phase.startsWith('finish')) assert.equal(f.events.includes('body'), false);
  });
}
for (const id of ['duplicate-request', 'duplicate-response', 'ambiguous-wallet', 'duplicate-nonce'] as const) {
  browserControl('b3-correlation-' + id, 'no latest challenge fallback or duplicate permit issuance', async () => {
    const f = browserFixture(); await browserPrepared(f);
    if (id === 'duplicate-request') assert.throws(() => f.adapter.observeChallengeRequest(f.request));
    if (id === 'ambiguous-wallet') assert.throws(() => f.adapter.observeChallengeRequest({ ...f.request }));
    if (id === 'duplicate-response' || id === 'duplicate-nonce') {
      await f.adapter.observeChallengeResponse(f.response);
      if (id === 'duplicate-response') await browserRefusal(f, () => f.adapter.observeChallengeResponse(f.response));
      else {
        await f.adapter.signMessage(f.native, f.input);
        const next = { ...f.request }; f.adapter.observeChallengeRequest(next);
        await browserRefusal(f, () => f.adapter.observeChallengeResponse({ ...f.response, request: () => next }));
      }
    }
  });
}
const realmInvalidations = ['navigation', 'failed-navigation', 'reload', 'pageshow', 'bfcache', 'history', 'hash', 'wallet-switch'] as const;
for (const reason of realmInvalidations) {
  for (const awaitAt of ['install', 'finished', 'body', 'capture', 'signer'] as const) {
    browserControl('b3-invalidate-' + reason + '-' + awaitAt,
      'trusted realm snapshots around each awaited port prevent stale results', async () => {
        const f = browserFixture(), d = deferred();
        if (awaitAt === 'install') f.install(async () => { await d.promise; });
        if (awaitAt === 'finished') f.finish(async () => { await d.promise; return null; });
        if (awaitAt === 'body') f.read(async () => { await d.promise; return goldenAuthBytes(); });
        // Independent deferred ports observe the same private trusted binding.
        const opts = awaitAt === 'capture' ? { ...f.options, captureOwner: { ...f.options.captureOwner,
          capture: async (port: AuthCapturePort) => { await d.promise; return f.auth.owner.capture(port); } } } : f.options;
        const signerGuard = awaitAt === 'signer' ? createSigningGuard({ pins: f.auth.pins,
          getTrustedBinding: f.auth.current, signer: async request => { await d.promise; return signed(request); } }) : opts.guard;
        const adapter = createBrowserWalletAdapter({ ...opts, guard: signerGuard,
          captureOwner: awaitAt === 'signer' ? createAuthCaptureOwner({ ...f.auth.options, guard: signerGuard }) : opts.captureOwner });
        let pending: ReturnType<typeof observe<unknown>>;
        if (awaitAt === 'install') pending = observe(adapter.installRealm(f.native));
        else {
          await adapter.installRealm(f.native); adapter.observeChallengeRequest(f.request);
          if (awaitAt === 'signer') { await adapter.observeChallengeResponse(f.response); pending = observe(adapter.signMessage(f.native, f.input)); }
          else pending = observe(adapter.observeChallengeResponse(f.response));
        }
        await microtasks(); assert.equal(pending.state().kind, 'pending');
        if (reason === 'wallet-switch') adapter.switchAccount(f.accounts[1]!); else adapter.invalidate(reason);
        d.release(null); await pending.settled; assert.equal(pending.state().kind, 'error');
        await browserRefusal(f, () => adapter.signMessage(f.native, f.input));
      });
  }
}
for (const id of ['zero-input', 'two-input', 'foreign-account', 'account-alias', 'changed-message', 'oversize-message', 'wrong-byte-type'] as const) {
  browserControl('b3-message-' + id, 'exact one current account reference and exact B2 cloned bytes', async () => {
    const f = browserFixture(); await browserPrepared(f); await f.adapter.observeChallengeResponse(f.response);
    const input = id === 'foreign-account' ? { ...f.input, account: f.accounts[1]! } :
      id === 'account-alias' ? { ...f.input, account: { ...f.accounts[0]! } } :
      id === 'changed-message' ? { ...f.input, message: Uint8Array.of(1) } :
      id === 'oversize-message' ? { ...f.input, message: new Uint8Array(4097) } :
      id === 'wrong-byte-type' ? { ...f.input, message: [1, 2, 3] as unknown as Uint8Array } : f.input;
    const inputs = id === 'zero-input' ? [] : id === 'two-input' ? [input, input] : [input];
    await browserRefusal(f, () => f.adapter.signMessage(f.native, ...inputs));
  });
}
for (const loadOrder of ['wallet-first', 'app-first'] as const) {
  browserControl('b3-registration-' + loadOrder, 'native register-wallet/app-ready api.register(wallet) both orders', async () => {
    const f = browserFixture(), registered: BrowserStandardWallet[] = [];
    let ready: ((api: BrowserRegistrationAPI) => void) | undefined;
    let announce: ((api: BrowserRegistrationAPI) => void) | undefined;
    const api: BrowserRegistrationAPI = { register: (...wallets) => { registered.push(...wallets); return () => {}; } };
    const realm: BrowserRegistrationRealm = {
      onAppReady: callback => { ready = callback; return () => { ready = undefined; }; },
      announceRegisterWallet: callback => { announce = callback; if (loadOrder === 'app-first') callback(api); },
    };
    f.adapter.registerRealm(realm);
    if (loadOrder === 'wallet-first') { assert.ok(ready); ready(api); }
    assert.ok(announce); assert.equal(registered.length, 1);
    const wallet = registered[0]!; assert.equal(wallet.version, '1.0.0');
    assert.deepEqual(wallet.chains, ['solana:' + goldenAuth.genesis]);
    assert.deepEqual(Object.keys(wallet.features).sort(), ['solana:signMessage', 'solana:signTransaction', 'standard:connect', 'standard:disconnect', 'standard:events']);
    assert.deepEqual(wallet.features['solana:signTransaction'].supportedTransactionVersions, ['legacy']);
    for (const feature of Object.values(wallet.features)) assert.equal(feature.version, '1.0.0');
    const connected = await wallet.features['standard:connect'].connect();
    assert.equal(connected.accounts[0], f.accounts[0]);
    wallet.features['standard:events'].on('change', () => { f.events.push('change-event');
      assert.equal(f.auth.current().walletEpoch, '2'); assert.equal(f.auth.current().wallet, f.accounts[1]!.address); });
    f.adapter.switchAccount(f.accounts[1]!);
    assert.deepEqual(f.events.slice(-2), ['wallet-epoch', 'change-event']);
  });
}
for (const reason of ['cancel', 'eof', 'timeout', 'late-cancel', 'unknown-terminal'] as const) {
  browserControl('b3-terminal-' + reason, 'callback terminal uncertainty blocks reuse and late results', async () => {
    const f = browserFixture(); await browserPrepared(f);
    const callback = observe(f.adapter.signMessage(f.native, f.input));
    await microtasks(); assert.equal(callback.state().kind, 'pending');
    f.adapter.cancel(reason); await callback.settled; assert.equal(callback.state().kind, 'error');
    await browserRefusal(f, () => f.adapter.observeChallengeResponse(f.response));
    await browserRefusal(f, () => f.adapter.signMessage(f.native, f.input));
  });
}
browserControl('b3-clone-original-message', 'original callback/Request bytes never alias post-await caller mutation', async () => {
  const f = browserFixture(); await browserPrepared(f);
  const bytes = Uint8Array.from(f.input.message), saved = Uint8Array.from(bytes);
  const pending = observe(f.adapter.signMessage(f.native, { ...f.input, message: bytes }));
  bytes.fill(0); await f.adapter.observeChallengeResponse(f.response); await pending.settled;
  const result = pending.state(); assert.equal(result.kind, 'value'); if (result.kind !== 'value') assert.fail('signed output');
  assert.deepEqual(result.value[0]!.signedMessage, saved);
});
browserControl('b3-legacy-kit-parity-consumer', 'existing Kit codec preserves message and installs one actual64 signature; no new decoder', async () => {
  // Public literal legacy message: header, payer key, recent blockhash, zero instructions.
  // No signature offset is used: existing Kit codecs alone handle the packet.
  const kit = await import('@solana/kit');
  const payer = kit.address(goldenAuth.wallet);
  const message = Uint8Array.from([1, 0, 0, 1, ...Array(32).fill(1), ...Array(32).fill(2), 0]);
  const unsigned = Uint8Array.from(kit.getTransactionEncoder().encode({
    messageBytes: message as never, signatures: { [payer]: null } }));
  const signature = Uint8Array.from(Array(64).fill(7));
  const codec = createBrowserLegacyPacketCodec();
  const output = await codec.signLegacy(unsigned, goldenAuth.wallet, signature);
  const decoded = kit.getTransactionDecoder().decode(output);
  assert.deepEqual(Uint8Array.from(decoded.messageBytes), message);
  assert.deepEqual(Object.keys(decoded.signatures), [goldenAuth.wallet]);
  assert.deepEqual(Uint8Array.from(decoded.signatures[payer]!), signature);
  assert.deepEqual(Uint8Array.from(kit.getTransactionEncoder().encode(decoded)), output);
});
for (const op of ['buy', 'claim'] as const) browserControl('b3-n2b-' + op + '-non-admitted',
  'no transaction permit from public browser callback before separately admitted N2B', async () => {
    const f = browserFixture(); await f.adapter.installRealm(f.native);
    await assert.rejects(f.adapter.signTransaction(f.native, { account: f.accounts[0]!, chain: ('solana:' + goldenAuth.genesis) as `solana:${string}`,
      transaction: Uint8Array.of(op === 'buy' ? 1 : 2, 0, 0) }), /NON_ADMITTED/);
    assert.equal(f.auth.calls.length, 0);
  });

browserControl('b3-safe-construction-no-port-calls', 'safe import/construction never installs browser, network, pipe or signing', async () => {
  const f = browserFixture(); let calls = 0;
  const touched = (): never => { calls++; throw Error('construction touched a port'); };
  const adapter = createBrowserWalletAdapter({ ...f.options, getTrustedBinding: touched,
    newDocumentNonce: touched, installCurrentRealm: touched, commitDocumentNonce: touched,
    invalidateNodeRealm: touched, commitWallet: touched,
    captureOwner: { capture: touched, observations: touched } });
  assert.equal(typeof adapter.signMessage, 'function'); assert.equal(calls, 0);
  assert.equal(f.auth.calls.length, 0);
});
browserControl('b3-public-header-projection-only', 'headers projection accesses content fields only after exact challenge classification', async () => {
  const f = browserFixture(); await browserPrepared(f); await f.adapter.observeChallengeResponse(f.response);
  assert.equal(f.captures.length, 1); assert.equal(f.events.filter(value => value === 'body').length, 1);
  assert.equal(f.captures[0]!.responseContentType, 'application/json');
  assert.equal(f.captures[0]!.responseContentLength, String(goldenAuthBytes().length));
});
browserControl('b3-finish-precedes-body-and-capture', 'response.finished() success must complete before whole-buffer body read', async () => {
  const f = browserFixture(), d = deferred(); f.finish(async () => { await d.promise; return null; });
  await browserPrepared(f); const response = observe(f.adapter.observeChallengeResponse(f.response));
  await microtasks(); assert.equal(response.state().kind, 'pending');
  assert.equal(f.events.includes('body'), false); assert.equal(f.captures.length, 0);
  d.release(null); await response.settled; assert.equal(response.state().kind, 'value');
  assert.deepEqual(f.events, ['commit-nonce', 'finished', 'body']);
});
browserControl('b3-known-terminal-releases-next-callback', 'next challenge consumes next B1 ID, never callback-owned IDs', async () => {
  const f = browserFixture(); await browserPrepared(f); await f.adapter.observeChallengeResponse(f.response);
  await f.adapter.signMessage(f.native, f.input);
  // Independently edited golden challenge/nonce, not a canonical-message builder.
  const nextPublic = JSON.parse(goldenAuthBytes().toString()) as Record<string, unknown>;
  nextPublic.challenge_id = 'cd'.repeat(32);
  nextPublic.message = goldenAuth.message.replace('ab'.repeat(32), 'cd'.repeat(32));
  const body = Buffer.from(JSON.stringify(nextPublic));
  const next = { ...f.request }; f.adapter.observeChallengeRequest(next);
  await f.adapter.observeChallengeResponse({ ...f.response, request: () => next,
    headers: () => ({ 'content-type': 'application/json', 'content-length': String(body.length) }),
    body: async () => body });
  await f.adapter.signMessage(f.native, { ...f.input, message: Buffer.from(nextPublic.message as string) });
  assert.deepEqual(f.auth.calls.map(call => call.request.request_id), ['1', '2']);
});
browserControl('b3-late-cancel-after-signer-await', 'cancellation during actual terminal await never releases stale signed bytes or permits reuse', async () => {
  const f = browserFixture(), d = deferred();
  const guard = createSigningGuard({ pins: f.auth.pins, getTrustedBinding: f.auth.current,
    signer: async request => { f.events.push('signer'); await d.promise; return signed(request); } });
  const owner = createAuthCaptureOwner({ ...f.auth.options, guard });
  const adapter = createBrowserWalletAdapter({ ...f.options, guard, captureOwner: owner });
  await adapter.installRealm(f.native); adapter.observeChallengeRequest(f.request);
  await adapter.observeChallengeResponse(f.response);
  const pending = observe(adapter.signMessage(f.native, f.input)); await microtasks();
  assert.equal(pending.state().kind, 'pending'); assert.equal(f.events.includes('signer'), true);
  adapter.cancel('late-cancel'); assert.equal(f.events.includes('channel-cancel'), true);
  d.release(null); await pending.settled;
  assert.equal(pending.state().kind, 'error');
  await assert.rejects(adapter.signMessage(f.native, f.input));
});
browserControl('b3-disconnect-clears-public-accounts', 'native StandardDisconnect emits account removal and prevents signing', async () => {
  const f = browserFixture(), wallet = f.adapter.wallet();
  let changes = 0; wallet.features['standard:events'].on('change', properties => {
    changes++; assert.deepEqual(properties.accounts, []);
  });
  await wallet.features['standard:connect'].connect();
  await wallet.features['standard:disconnect'].disconnect();
  assert.deepEqual(wallet.accounts, []); assert.equal(changes, 1);
  await browserRefusal(f, () => wallet.features['solana:signMessage'].signMessage(f.input));
});
for (const id of ['wrong-chain', 'absent-chain', 'v0', 'oversize', 'zero-input', 'two-input', 'foreign-account'] as const) {
  browserControl('b3-transaction-' + id, 'legacy-only exact-current account/chain/bounds and no public N2B issuance', async () => {
    const f = browserFixture(); await f.adapter.installRealm(f.native);
    const input: BrowserSignTransactionInput = { account: id === 'foreign-account' ? f.accounts[1]! : f.accounts[0]!,
      chain: id === 'absent-chain' ? undefined : id === 'wrong-chain' ? 'solana:foreign' : `solana:${goldenAuth.genesis}`,
      transaction: id === 'oversize' ? new Uint8Array(1233) : Uint8Array.of(id === 'v0' ? 128 : 1) };
    const inputs = id === 'zero-input' ? [] : id === 'two-input' ? [input, input] : [input];
    await browserRefusal(f, () => f.adapter.signTransaction(f.native, ...inputs));
  });
}
for (const id of ['signature63', 'signature65', 'wrong-payer', 'oversize-packet', 'already-signed'] as const) {
  browserControl('b3-kit-refuse-' + id, 'existing Kit consumer accepts exactly one null signature slot for the matching payer', async () => {
    const kit = await import('@solana/kit'), codec = createBrowserLegacyPacketCodec();
    const payer = kit.address(goldenAuth.wallet);
    const message = Uint8Array.from([1, 0, 0, 1, ...Array(32).fill(1), ...Array(32).fill(2), 0]);
    const signature = Uint8Array.from(Array(id === 'signature63' ? 63 : id === 'signature65' ? 65 : 64).fill(7));
    const packet = id === 'oversize-packet' ? new Uint8Array(1233) : Uint8Array.from(kit.getTransactionEncoder().encode({
      messageBytes: message as never, signatures: { [payer]: id === 'already-signed' ? signature as never : null } }));
    await assert.rejects(codec.signLegacy(packet, id === 'wrong-payer' ? '11111111111111111111111111111111' : goldenAuth.wallet, signature));
  });
}


browserControl('b3-clone-request-body-at-observer', 'public Request wallet bytes copied synchronously before response awaits', async () => {
  const f = browserFixture(); await browserPrepared(f);
  const expected = Buffer.from('{"wallet":"4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi"}');
  f.requestBytes.fill(0); await f.adapter.observeChallengeResponse(f.response);
  assert.equal(f.captures.length, 1); assert.deepEqual(f.captures[0]!.requestBody, Uint8Array.from(expected));
  const result = await f.adapter.signMessage(f.native, f.input);
  assert.deepEqual(result[0]!.signedMessage, f.input.message);
});

async function runPureBrowser(): Promise<void> {
  let failed = 0;
  for (const test of browserControls) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try { await Promise.race([test.run(), new Promise<never>((_, no) => {
      timer = setTimeout(() => no(Error('browser control exceeded bounded synthetic wait')),
        test.id === 'b3-legacy-kit-parity-consumer' ? 3000 : 100);
    })]); process.stdout.write('PASS ' + test.id + '\n'); }
    catch (error) { failed++; process.stdout.write('FAIL ' + test.id + ': ' + String(error) + '\n'); }
    finally { if (timer !== undefined) clearTimeout(timer); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-b3.pure-controls/v1', evidence_class: 'simulated',
    baseline: 'SOURCE_ONLY_NON_ADMITTED_scaffold', n: browserControls.length, failed,
    actual_browser_n: 0, actual_network_n: 0, actual_signing_n: 0, joined_n: 0 }) + '\n');
  if (failed) process.exitCode = 1;
}


/** B3 SOURCE_ONLY ports. Native Playwright BindingSource supplies exactly these
 * three references. Node independently selects browser/context/page/mainFrame;
 * mapBinding must compare them before adding browser/mainFrame to B1 source.
 * No Page payload can select root references, nonce, epoch or request ID.
 */
export type NativeBrowserContext = Readonly<{ browser: () => object | null }>;
export type NativeBrowserPage = Readonly<{ context: () => NativeBrowserContext; mainFrame: () => object }>;
export type NativeBrowserBindingSource = Readonly<{
  context: NativeBrowserContext; page: NativeBrowserPage; frame: object;
}>;
export type BrowserSelectedRoot = Readonly<{
  browser: object; context: NativeBrowserContext; page: NativeBrowserPage; mainFrame: object;
}>;
/** Structural subset of the actual Request API, not a synthetic Fetch override.
 * Classify exact POST URL/mainFrame/no SW first, then read only the public
 * closed wallet body and content-type projection from headers(). Never spread
 * headers or read authorization/cookie/verify/logout/private request data.
 */
export type BrowserChallengeRequest = Readonly<{
  url: () => string; method: () => string; frame: () => object;
  serviceWorker: () => object | null;
  headers: () => Readonly<Record<string, string>>;
  postDataBuffer: () => Uint8Array | null;
  redirectedFrom: () => BrowserChallengeRequest | null;
  redirectedTo: () => BrowserChallengeRequest | null;
}>;
/** Whole-buffer body() is bounded by an owned issuer and exact declared length,
 * not streaming containment for arbitrary hostile HTTP. responseType for B2
 * is derived from configured origins and successful actual network; Playwright
 * has no FetchResponse.type observation here. complete derives from finished().
 */
export type BrowserChallengeResponse = Readonly<{
  request: () => BrowserChallengeRequest; status: () => number; ok: () => boolean;
  fromServiceWorker: () => boolean;
  headers: () => Readonly<Record<string, string>>;
  finished: () => Promise<Error | null>; body: () => Promise<Uint8Array>;
}>;
import type { WalletAccount, WalletIcon, IdentifierArray } from '@wallet-standard/base';
import type { SolanaSignTransactionInput } from '@solana/wallet-standard-features';
export type BrowserPublicAccount = WalletAccount;
export type BrowserSignMessageInput = Readonly<{ account: BrowserPublicAccount; message: Uint8Array }>;
export type BrowserSignMessageOutput = Readonly<{
  signedMessage: Uint8Array; signature: Uint8Array; signatureType: 'ed25519';
}>;
export type BrowserSignTransactionInput = SolanaSignTransactionInput;
export type BrowserSignTransactionOutput = Readonly<{ signedTransaction: Uint8Array }>;
export type BrowserStandardWallet = Readonly<{
  version: '1.0.0'; name: string; icon: WalletIcon;
  chains: IdentifierArray; accounts: readonly BrowserPublicAccount[];
  features: Readonly<{
    'standard:connect': Readonly<{ version: '1.0.0';
      connect: (options?: Readonly<{ silent?: boolean }>) => Promise<Readonly<{ accounts: readonly BrowserPublicAccount[] }>> }>;
    'standard:disconnect': Readonly<{ version: '1.0.0'; disconnect: () => Promise<void> }>;
    'standard:events': Readonly<{ version: '1.0.0';
      on: (event: 'change', callback: (properties: Readonly<{ accounts?: readonly BrowserPublicAccount[] }>) => void) => () => void }>;
    'solana:signMessage': Readonly<{ version: '1.0.0';
      signMessage: (...inputs: readonly BrowserSignMessageInput[]) => Promise<readonly BrowserSignMessageOutput[]> }>;
    'solana:signTransaction': Readonly<{ version: '1.0.0'; supportedTransactionVersions: readonly ['legacy'];
      signTransaction: (...inputs: readonly BrowserSignTransactionInput[]) => Promise<readonly BrowserSignTransactionOutput[]> }>;
  }>;
}>;
export type BrowserRegistrationAPI = Readonly<{
  register: (...wallets: readonly BrowserStandardWallet[]) => () => void;
}>;
/** Actual realm bridges standard wallet-standard:app-ready and
 * wallet-standard:register-wallet events, both carrying the registration API.
 * No absent registration helper dependency or hidden application port.
 */
export type BrowserRegistrationRealm = Readonly<{
  onAppReady: (callback: (api: BrowserRegistrationAPI) => void) => () => void;
  announceRegisterWallet: (callback: (api: BrowserRegistrationAPI) => void) => void;
}>;
export type BrowserRealmInvalidation = 'navigation' | 'failed-navigation' | 'reload' | 'pageshow' | 'bfcache' | 'history' | 'hash';
export type BrowserAdapterCancellation = 'cancel' | 'eof' | 'timeout' | 'late-cancel' | 'unknown-terminal';
/** Future consumer of the existing Kit decoder/encoder. No new unsigned decoder,
 * byte offsets, key generation, signing, submission or permit issuer.
 */
export type BrowserLegacyPacketCodec = Readonly<{
  signLegacy: (unsignedPacket: Uint8Array, wallet: string, actualSignature: Uint8Array) => Promise<Uint8Array>;
}>;
export type BrowserWalletAdapterOptions = Readonly<{
  selected: BrowserSelectedRoot; pins: BridgePins; apiOrigin: string;
  getTrustedBinding: () => TrustedBinding; guard: SigningGuard; captureOwner: AuthCaptureOwner;
  accounts: readonly BrowserPublicAccount[]; packetCodec: BrowserLegacyPacketCodec;
  /** Cancellation delegates to the existing C1 owner, never a second transport. */
  channel: Pick<PrivateSignerTransport, 'cancel' | 'timeout' | 'eof'>;
  /** Private retained owner hooks; absent hooks retain the old refusal path. */
  awaitRootAuthResult?: (capture: AuthCapturePermit) => Promise<SigningResult>;
  captureTransaction?: (source: BindingSource, packet: Uint8Array, permit: SigningPermit) => Promise<SigningResult>;
  transactionDone?: (actual: SigningResult) => Promise<void>;
  /** FP-080 diagnostic only: the last challenge capture step reached (closed names). */
  captureStage?: (stage: 'request' | 'response' | 'finished' | 'body' | 'sdk') => void;
  /** Root-owned Node nonce generation/commit and current realm installation. */
  newDocumentNonce: () => string; commitDocumentNonce: (nonce: string) => void;
  installCurrentRealm: (source: NativeBrowserBindingSource, nonce: string) => Promise<void>;
  invalidateNodeRealm: (reason: BrowserRealmInvalidation) => void;
  /** Root commits Node wallet epoch before actual StandardEvents change. */
  commitWallet: (account: BrowserPublicAccount) => void;
}>;
export type BrowserWalletAdapter = Readonly<{
  mapBinding: (source: NativeBrowserBindingSource) => BindingSource;
  installRealm: (source: NativeBrowserBindingSource) => Promise<void>;
  /** Synchronous Request-keyed deferred reservation must precede every await. */
  observeChallengeRequest: (request: BrowserChallengeRequest) => void;
  observeChallengeResponse: (response: BrowserChallengeResponse) => Promise<void>;
  selectedAuthCapture: () => Promise<AuthCapturePermit>;
  signMessage: (source: NativeBrowserBindingSource, ...inputs: readonly BrowserSignMessageInput[]) => Promise<readonly BrowserSignMessageOutput[]>;
  /** Remains NON_ADMITTED until separately admitted N2B kernel/public capture. */
  signTransaction: (source: NativeBrowserBindingSource, ...inputs: readonly BrowserSignTransactionInput[]) => Promise<readonly BrowserSignTransactionOutput[]>;
  invalidate: (reason: BrowserRealmInvalidation) => void;
  switchAccount: (account: BrowserPublicAccount) => void;
  cancel: (reason: BrowserAdapterCancellation) => void;
  registerRealm: (realm: BrowserRegistrationRealm) => void;
  wallet: () => BrowserStandardWallet;
}>;
/** Callable refusal scaffold only. Source does not prove any policy or identity.
 * Do not replace these refusals before compiled genuine behavioral RED. Every
 * intended positive path refuses, including registration and current install.
 * Construction/import calls no port and allocates no browser/network/crypto.
 */
export function createBrowserWalletAdapter(options: BrowserWalletAdapterOptions): BrowserWalletAdapter {
  const reached = (stage: 'request' | 'response' | 'finished' | 'body' | 'sdk') => { try { options.captureStage?.(stage); } catch { /* diagnostic only */ } };
  // Construction only copies public selections; it invokes no runtime port.
  const selected = Object.freeze({ ...options.selected }), pins = Object.freeze({ ...options.pins });
  const apiOrigin = options.apiOrigin, accounts = Object.freeze([...options.accounts]);
  const listeners = new Set<(properties: Readonly<{ accounts?: readonly BrowserPublicAccount[] }>) => void>();
  let currentAccount = accounts[0], connected = true, installed = false, poisoned = false, callbackBusy = false;
  let realmBinding: TrustedBinding | undefined;
  type Capture = { request: BrowserChallengeRequest; source: BindingSource; binding: TrustedBinding;
    body: Uint8Array; type: string; responseStarted: boolean; consumed: boolean;
    promise: Promise<AuthCapturePermit>; resolve: (value: AuthCapturePermit) => void; reject: (error: Error) => void };
  let selectedCaptureTaken = false;
  const requestStates = new WeakMap<object, Capture>();
  let active: Capture | undefined;
  function pending<T>() {
    let yes!: (value: T) => void, no!: (error: Error) => void;
    const promise = new Promise<T>((resolve, reject) => { yes = resolve; no = reject; });
    // Retain rejection for consumers while preventing an unattended observer rejection.
    void promise.catch(() => {});
    return { promise, yes, no };
  }
  let nextRequest = pending<Capture>();
  const same = (a: TrustedBinding, b: TrustedBinding) => bindingFields.every(key => a[key] === b[key]);
  const jsonType = (s: string | undefined) => /^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(s ?? '');
  function mapBinding(source: NativeBrowserBindingSource): BindingSource {
    requireGuard(source.context === selected.context && source.page === selected.page && source.frame === selected.mainFrame,
      'browser selected native references');
    requireGuard(selected.context.browser() === selected.browser && selected.page.context() === selected.context &&
      selected.page.mainFrame() === selected.mainFrame, 'browser selected root ownership');
    return Object.freeze({ browser: selected.browser, context: selected.context, page: selected.page, mainFrame: selected.mainFrame });
  }
  const native = () => ({ context: selected.context, page: selected.page, frame: selected.mainFrame });
  function snapshot(): TrustedBinding {
    const refs = mapBinding(native()), value = options.getTrustedBinding();
    const observed = Object.freeze(Object.fromEntries(bindingFields.map(key => [key, value[key]]))) as TrustedBinding;
    requireGuard(referenceFields.every(key => observed[key] === refs[key]) && observed.origin === pins.origin &&
      hex64.test(observed.documentNonce) && canonicalU64(observed.navigationGeneration) && canonicalU64(observed.walletEpoch) &&
      pins.knownWallets.includes(observed.wallet) && currentAccount?.address === observed.wallet, 'browser trusted Node binding');
    return observed;
  }
  function live(expected?: TrustedBinding): TrustedBinding {
    requireGuard(installed && !poisoned && connected, 'browser realm not admitted');
    const actual = snapshot();
    requireGuard(realmBinding !== undefined && same(actual, realmBinding) && (!expected || same(actual, expected)), 'browser stale realm');
    return actual;
  }
  function invalidatePending(error: Error) {
    installed = false; active?.reject(error); nextRequest.no(error);
  }
  function validateRequest(request: BrowserChallengeRequest) {
    requireGuard(request.url() === apiOrigin + '/v1/auth/challenge' && request.method() === 'POST' &&
      request.frame() === selected.mainFrame && request.serviceWorker() === null &&
      request.redirectedFrom() === null && request.redirectedTo() === null, 'browser public challenge classification');
  }
  function exactInput<T extends { account: BrowserPublicAccount }>(inputs: readonly T[]): T {
    requireGuard(inputs.length === 1 && inputs[0]?.account === currentAccount, 'browser one current account reference');
    return inputs[0]!;
  }
  const adapter: BrowserWalletAdapter = Object.freeze({
    mapBinding,
    installRealm: async source => {
      requireGuard(!poisoned && !callbackBusy && !active, 'browser installation during unresolved operation');
      mapBinding(source); snapshot(); installed = false;
      const nonce = options.newDocumentNonce(); requireGuard(hex64.test(nonce), 'browser Node document nonce');
      options.commitDocumentNonce(nonce);
      const expected = snapshot(); requireGuard(expected.documentNonce === nonce, 'browser committed document nonce');
      try {
        await options.installCurrentRealm(source, nonce);
        requireGuard(!poisoned && same(snapshot(), expected), 'browser install binding changed');
        realmBinding = expected; installed = true; nextRequest = pending<Capture>();
      } catch (error) { invalidatePending(Error('browser installation failed')); throw error; }
    },
    observeChallengeRequest: request => {
      const expected = live(); validateRequest(request);
      requireGuard(!requestStates.has(request) && !active, 'browser duplicate or ambiguous challenge');
      const type = request.headers()['content-type']; requireGuard(jsonType(type), 'browser public request content type');
      const raw = request.postDataBuffer();
      requireGuard(raw instanceof Uint8Array && raw.byteLength <= 16384, 'browser public request body bound');
      const body = Uint8Array.from(raw), text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(body);
      const value: unknown = JSON.parse(text);
      requireGuard(value !== null && typeof value === 'object' && !Array.isArray(value) &&
        Object.keys(value).length === 1 && Object.hasOwn(value, 'wallet') &&
        (value as Record<string, unknown>).wallet === expected.wallet && JSON.stringify(value) === text, 'browser closed current wallet body');
      const deferred = pending<AuthCapturePermit>();
      const state: Capture = { request, source: mapBinding(native()), binding: expected, body, type: type!,
        responseStarted: false, consumed: false, promise: deferred.promise, resolve: deferred.yes, reject: deferred.no };
      // Reserve by actual Request identity before any response/body/signing await.
      requestStates.set(request, state); active = state; selectedCaptureTaken = false; nextRequest.yes(state);
      reached('request');
    },
    observeChallengeResponse: async response => {
      let state: Capture | undefined;
      try {
        const expected = live(), request = response.request(); state = requestStates.get(request);
        requireGuard(state !== undefined && state === active && !state.responseStarted && !state.consumed &&
          same(state.binding, expected), 'browser exact unconsumed Request response');
        validateRequest(request);
        requireGuard(response.status() === 200 && response.ok() === true && response.fromServiceWorker() === false,
          'browser successful network response');
        const headers = response.headers(), type = headers['content-type'], length = headers['content-length'];
        requireGuard(jsonType(type) && typeof length === 'string' && /^(0|[1-9][0-9]*)$/.test(length) &&
          length.length <= 5 && BigInt(length) <= 16384n, 'browser public response metadata bound');
        state.responseStarted = true;
        live(expected); reached('response');
        const finish = await response.finished(); live(expected); validateRequest(request);
        requireGuard(finish === null, 'browser successful response finish'); reached('finished');
        const raw = await response.body(); live(expected); validateRequest(request); reached('body');
        requireGuard(raw instanceof Uint8Array && raw.byteLength === Number(length) && raw.byteLength <= 16384,
          'browser exact declared body length');
        const body = Uint8Array.from(raw);
        const capture = await options.captureOwner.capture({ source: state.source, request,
          response, responseRequest: request, binding: state.binding,
          requestUrl: apiOrigin + '/v1/auth/challenge', requestMethod: 'POST', requestContentType: state.type,
          requestBody: Uint8Array.from(state.body), responseContentType: type!, responseContentLength: length,
          responseStatus: 200, responseType: pins.origin === apiOrigin ? 'basic' : 'cors',
          redirected: false, complete: true, success: true, readPublicBody: async () => Uint8Array.from(body) });
        live(expected); validateRequest(request); reached('sdk'); state.resolve(capture);
      } catch (error) {
        const refusal = error instanceof Error ? error : Error('browser capture failed');
        state?.reject(refusal); invalidatePending(refusal); throw error;
      }
    },
    selectedAuthCapture: async () => {
      const expected = live(), state = active ?? await nextRequest.promise;
      live(expected); requireGuard(state === active && !selectedCaptureTaken, 'Actual selected auth capture'); selectedCaptureTaken = true;
      const capture = await state.promise; live(expected); return capture;
    },
    signMessage: async (source, ...inputs) => {
      mapBinding(source); const expected = live(), input = exactInput(inputs);
      requireGuard(input.message instanceof Uint8Array && input.message.byteLength <= 4096 && !callbackBusy,
        'browser bounded single message callback');
      const message = Uint8Array.from(input.message); callbackBusy = true;
      try {
        // With no Request yet, wait on the one private next-Request reservation,
        // never choose a latest response or a browser-provided identifier.
        const state = active ?? await nextRequest.promise;
        live(expected); requireGuard(state === active && !state.consumed, 'browser current challenge callback');
        const capture = await state.promise; live(expected);
        requireGuard(Buffer.from(message).equals(Buffer.from(capture.message)), 'browser exact captured auth message');
        state.consumed = true;
        const terminal = options.awaitRootAuthResult ? await options.awaitRootAuthResult(capture)
          : await options.guard.dispatchOwned(mapBinding(source), 'sign_message', message, capture.permit);
        live(expected); requireGuard(terminal.kind === 'signed', 'browser known signer refusal');
        return Object.freeze([Object.freeze({ signedMessage: Buffer.isBuffer(input.message) ? Buffer.from(message) : Uint8Array.from(message),
          signature: Uint8Array.from(terminal.signature), signatureType: 'ed25519' as const })]);
      } finally {
        callbackBusy = false;
        if (active?.consumed) { active = undefined; nextRequest = pending<Capture>(); }
      }
    },
    signTransaction: async (source, ...inputs) => {
      mapBinding(source); live(); const input = exactInput(inputs);
      requireGuard(input.chain === 'solana:' + pins.genesis && input.transaction instanceof Uint8Array &&
        input.transaction.byteLength > 0 && input.transaction.byteLength <= 1232, 'browser transaction input bounds/chain');
      if (!options.captureTransaction || !options.transactionDone)
        throw Error('FP-005 B3 Buy/Claim NON_ADMITTED: separate N2B kernel and actual public capture required');
      const expected = live(); requireGuard(!callbackBusy, 'One actual transaction callback'); callbackBusy = true;
      try {
        const packet = Uint8Array.from(input.transaction), sourceBinding = mapBinding(source);
        const permit = options.guard.issuePermit(sourceBinding, 'sign_transaction', packet);
        const returned = await options.captureTransaction(sourceBinding, packet, permit); live(expected);
        if (returned.kind !== 'signed') { await options.transactionDone(returned); throw Error('Known Root transaction refusal'); }
        const signedTransaction = await options.packetCodec.signLegacy(packet, expected.wallet, returned.signature); live(expected);
        await options.transactionDone(returned); live(expected);
        return Object.freeze([Object.freeze({ signedTransaction })]);
      } finally { callbackBusy = false; }
    },
    invalidate: reason => {
      invalidatePending(Error('browser realm invalidated: ' + reason)); options.invalidateNodeRealm(reason);
    },
    switchAccount: account => {
      requireGuard(accounts.includes(account), 'browser independently selected public account');
      invalidatePending(Error('browser wallet switch')); options.commitWallet(account); currentAccount = account;
      for (const listener of listeners) listener(Object.freeze({ accounts: Object.freeze([account]) }));
    },
    cancel: reason => {
      poisoned = true; invalidatePending(Error('browser channel uncertain: ' + reason));
      if (reason === 'eof') options.channel.eof();
      else if (reason === 'timeout') options.channel.timeout();
      else options.channel.cancel();
    },
    registerRealm: realm => {
      const registered = new WeakSet<object>();
      const register = (api: BrowserRegistrationAPI) => {
        if (!registered.has(api)) { registered.add(api); api.register(standardWallet); }
      };
      realm.onAppReady(register); realm.announceRegisterWallet(register);
    },
    wallet: () => standardWallet,
  });
  const standardWallet: BrowserStandardWallet = Object.freeze({
    version: '1.0.0', name: 'Flashpoint local RAM wallet', icon: 'data:image/svg+xml;base64,PHN2Zy8+' as WalletIcon,
    chains: Object.freeze(['solana:' + pins.genesis]) as IdentifierArray,
    get accounts() { return connected && currentAccount ? Object.freeze([currentAccount]) : Object.freeze([]); },
    features: Object.freeze({
      'standard:connect': Object.freeze({ version: '1.0.0' as const,
        connect: async () => { requireGuard(!poisoned, 'browser wallet poisoned'); connected = true;
          return Object.freeze({ accounts: standardWallet.accounts }); } }),
      'standard:disconnect': Object.freeze({ version: '1.0.0' as const, disconnect: async () => {
        connected = false; invalidatePending(Error('browser wallet disconnected'));
        for (const listener of listeners) listener(Object.freeze({ accounts: Object.freeze([]) }));
      } }),
      'standard:events': Object.freeze({ version: '1.0.0' as const,
        on: (_event: 'change', callback: (properties: Readonly<{ accounts?: readonly BrowserPublicAccount[] }>) => void) => {
          listeners.add(callback); return () => { listeners.delete(callback); };
        } }),
      'solana:signMessage': Object.freeze({ version: '1.0.0' as const,
        signMessage: async (...inputs: readonly BrowserSignMessageInput[]) => adapter.signMessage(native(), ...inputs) }),
      'solana:signTransaction': Object.freeze({ version: '1.0.0' as const, supportedTransactionVersions: Object.freeze(['legacy'] as const),
        signTransaction: async (...inputs: readonly BrowserSignTransactionInput[]) => adapter.signTransaction(native(), ...inputs) }),
    }),
  });
  return adapter;
}
export function createBrowserLegacyPacketCodec(): BrowserLegacyPacketCodec {
  return Object.freeze({ signLegacy: async (packet, wallet, actualSignature) => {
    requireGuard(packet instanceof Uint8Array && packet.byteLength > 0 && packet.byteLength <= 1232 &&
      actualSignature instanceof Uint8Array && actualSignature.byteLength === 64, 'browser Kit packet/signature bounds');
    const bytes = Uint8Array.from(packet), signature = Uint8Array.from(actualSignature);
    const kit = await import('@solana/kit'), payer = kit.address(wallet);
    const tx = kit.getTransactionDecoder().decode(bytes);
    requireGuard(Buffer.from(kit.getTransactionEncoder().encode(tx)).equals(Buffer.from(bytes)), 'browser Kit canonical packet');
    const message = kit.getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
    requireGuard(message.version === 'legacy' && message.header.numSignerAccounts === 1 &&
      message.staticAccounts[0] === payer && Object.keys(tx.signatures).length === 1 && tx.signatures[payer] === null &&
      Buffer.from(kit.getCompiledTransactionMessageEncoder().encode(message)).equals(Buffer.from(tx.messageBytes)),
      'browser Kit single unsigned matching legacy payer');
    const signed = { ...tx, signatures: { [payer]: signature as never } };
    const output = Uint8Array.from(kit.getTransactionEncoder().encode(signed));
    requireGuard(output.byteLength <= 1232 && Buffer.from(kit.getTransactionDecoder().decode(output).messageBytes)
      .equals(Buffer.from(tx.messageBytes)), 'browser Kit unchanged message');
    return output;
  } });
}

// These controls are synthetic; they prove callback order, never native custody.
browserControl('b3-retained-transaction-waits-root-no-early-crypto', 'actual callback keeps one B1 permit while Root admits before crypto', async () => {
  const f = browserFixture(), armed = deferred();
  let captureN = 0, codecN = 0, doneN = 0, actualResult: SigningResult | undefined;
  const packet = Uint8Array.of(1, 2, 3);
  const adapter = createBrowserWalletAdapter({ ...f.options,
    captureTransaction: async (source, original, selectedPermit) => {
      captureN++; assert.deepEqual(original, packet); await armed.promise;
      const result = await f.options.guard.dispatchOwned(source, 'sign_transaction', original, selectedPermit);
      actualResult = result; return result;
    },
    packetCodec: { signLegacy: async (original, wallet, signature) => {
      codecN++; assert.equal(wallet, f.accounts[0]!.address); assert.deepEqual(original, packet);
      assert.equal(signature.byteLength, 64); return Uint8Array.of(7, 8, 9);
    } },
    transactionDone: async result => { doneN++; assert.equal(result, actualResult); },
  });
  await adapter.installRealm(f.native);
  const pending = observe(adapter.signTransaction(f.native, { account: f.accounts[0]!, transaction: packet, chain: 'solana:' + f.options.pins.genesis as `solana:${string}` }));
  await microtasks(); assert.equal(captureN, 1); assert.equal(f.auth.calls.length, 0); assert.equal(codecN, 0); assert.equal(doneN, 0);
  await assert.rejects(adapter.signTransaction(f.native, { account: f.accounts[0]!, transaction: packet, chain: 'solana:' + f.options.pins.genesis as `solana:${string}` }));
  armed.release(undefined); await pending.settled;
  assert.equal(pending.state().kind, 'value'); assert.equal(f.auth.calls.length, 1); assert.equal(codecN, 1); assert.equal(doneN, 1);
  assert.equal(f.auth.calls[0]!.request.op, 'sign_transaction'); assert.equal(f.auth.calls[0]!.request.request_id, '1');
});
browserControl('b3-retained-transaction-stale-root-wait-refused', 'document change while Root is admitting cannot reach C1 or packet restoration', async () => {
  const f = browserFixture(), armed = deferred(); let codecN = 0, doneN = 0;
  const adapter = createBrowserWalletAdapter({ ...f.options,
    captureTransaction: async (source, packet, selectedPermit) => { await armed.promise;
      return f.options.guard.dispatchOwned(source, 'sign_transaction', packet, selectedPermit); },
    packetCodec: { signLegacy: async () => { codecN++; return Uint8Array.of(7); } },
    transactionDone: async () => { doneN++; },
  });
  await adapter.installRealm(f.native);
  const pending = observe(adapter.signTransaction(f.native, { account: f.accounts[0]!, transaction: Uint8Array.of(1), chain: 'solana:' + f.options.pins.genesis as `solana:${string}` }));
  await microtasks(); f.auth.change({ documentNonce: '99'.repeat(32) }); armed.release(undefined); await pending.settled;
  assert.equal(pending.state().kind, 'error'); assert.equal(f.auth.calls.length, 0); assert.equal(codecN, 0); assert.equal(doneN, 0);
});

// BEGIN FP005 C2 SOURCE ONLY (inverse removes this complete block).
// Independent controls FIRST. No compiled RED/GREEN has been run for C2.
const publicControlCases: PureCase[] = [];
function publicControlCase(id: string, breaks: string, run: () => Promise<void>) {
  publicControlCases.push({ id, breaks, run });
}
// Literal ordered public projection deliberately independent of C2 codecs.
function c2Projection() {
  return { schema: 'fp005-public-control/v1' as const, phase: 'bootstrap' as const,
    instance: '11'.repeat(32), root_nonce: '55'.repeat(32), candidate_sha256: '22'.repeat(32),
    elf_sha256: '33'.repeat(32), genesis: '11111111111111111111111111111111',
    program: '2Z8hfCkiDfxSsJ4Zw2Z19MBUNM7kPJcP4L35xfjbppWU',
    admin: '11111111111111111111111111111111', buyer: 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA',
    web_url: 'http://127.0.0.1:4173', api_url: 'http://127.0.0.1:8787', rpc_url: 'http://127.0.0.1:8899' };
}
const c2GoldenContext = '36214ae87370c870ffe19bf42b0ad8018f8a1b7e00844fca99cb5e8fb0f0ffd6';
const c2GoldenMessage = 'RlAwMDUgQzIgcHVibGljIHN5bnRoZXRpYyBieXRlcw==';
const c2GoldenMessageDigest = '3b3fd0a527a206a3f4bb0cdc7ba5b1d486030b315f256491b2d7f112622058e0';
function c2RawRow(phase: PublicControlPhase): Record<string, string> {
  if (phase === 'bootstrap') return { ...c2Projection(), context_sha256: c2GoldenContext };
  const common = { schema: 'fp005-public-control/v1', phase, instance: '11'.repeat(32),
    root_nonce: '55'.repeat(32), context_sha256: c2GoldenContext };
  if (phase === 'close' || phase === 'closed') return common;
  const fences = { ...common, navigation_generation: '1', document_nonce: '44'.repeat(32),
    wallet_epoch: '1', wallet: '11111111111111111111111111111111' };
  if (phase === 'auth_ready' || phase === 'auth_armed') return { ...fences,
    challenge_id: 'public-challenge-1', message_sha256: c2GoldenMessageDigest, message_base64: c2GoldenMessage };
  if (phase === 'step_done') return { ...fences, request_id: '1', terminal_kind: 'signed' };
  return fences;
}
function c2Frame(phase: PublicControlPhase): PublicControlFrame {
  return c2RawRow(phase) as unknown as PublicControlFrame;
}
function c2NodeFixture(deferTerminal = false) {
  const f = fixture(); f.change({ origin: 'http://127.0.0.1:4173' });
  const pins: BridgePins = { ...f.pins, origin: 'http://127.0.0.1:4173' };
  let captureN = 0, owner!: PublicControlOwner;
  const requests: SigningEnvelope[] = [], terminals: ChannelTerminal[] = [];
  const transport = createPrivateSignerTransport({ write: async bytes => {
    // Explicit SYNTHETIC peer: only actual emitted canonical C1 requests get replies.
    const request = decodeChannelRequest(bytes); requests.push(request);
    assert.equal(request.payload_base64, c2GoldenMessage);
    assert.deepEqual(Array.from(Buffer.from(request.payload_base64, 'base64')),
      Array.from(Buffer.from('FP005 C2 public synthetic bytes')));
    if (!deferTerminal) transport.receive(wire(signed(request) as object));
  } });
  const guard = createSigningGuard({ pins, getTrustedBinding: f.current,
    signer: async (request, payload) => {
      f.calls.push({ request, payload: Array.from(payload) });
      owner.signingRequest(request, payload);
      const terminal = await transport.signer(request, payload) as ChannelTerminal;
      // C1 resolved only after its correlated terminal AND write completion.
      terminals.push(terminal); owner.knownTerminal(request, terminal); return terminal;
    } });
  owner = createPublicControlOwner({ pins, guard, getTrustedBinding: f.current,
    webUrl: 'http://127.0.0.1:4173', apiUrl: 'http://127.0.0.1:8787', rpcUrl: 'http://127.0.0.1:8899',
    // Explicit synthetic private capture, not issuer admission or auth policy.
    captureSelectedAuth: async () => { captureN++;
      const message = Buffer.from(c2GoldenMessage, 'base64');
      return { challengeId: 'public-challenge-1', capture: { message,
        permit: guard.issuePermit(f.refs, 'sign_message', message) } }; } });
  return { f: { ...f, pins, guard }, owner, guard, pins, transport, requests, terminals, captureN: () => captureN,
    replyActual: () => { const request = requests[requests.length - 1]!;
      transport.receive(wire(signed(request) as object)); } };
}
for (const phase of ['bootstrap', 'ready', 'drive_auth', 'auth_ready', 'auth_armed', 'step_done', 'close', 'closed'] as const) {
  publicControlCase('c2-canonical-' + phase, 'closed ordered string fields and independent wire', async () => {
    const bytes = wire(c2RawRow(phase));
    assert.deepEqual(decodePublicControl(bytes), c2Frame(phase));
    assert.deepEqual(encodePublicControl(c2Frame(phase)), bytes);
  });
}
publicControlCase('c2-context-projection-no-self-hash', 'explicit projection excludes own digest and document identity', async () => {
  assert.equal(publicControlContextDigest(c2Projection()), c2GoldenContext);
  assert.ok(!('context_sha256' in c2Projection()) && !('document_nonce' in c2Projection()));
});
for (const [name, mutation] of [
  ['unknown-field', (x: Record<string, unknown>) => ({ ...x, bearer: 'public-fake' })],
  ['missing-field', (x: Record<string, unknown>) => { delete x.root_nonce; return x; }],
  ['wrong-order', (x: Record<string, unknown>) => Object.fromEntries(Object.entries(x).reverse())],
  ['numeric-field', (x: Record<string, unknown>) => ({ ...x, root_nonce: 1 })],
  ['null-field', (x: Record<string, unknown>) => ({ ...x, instance: null })],
  ['array-field', (x: Record<string, unknown>) => ({ ...x, phase: [] })],
  ['unknown-phase', (x: Record<string, unknown>) => ({ ...x, phase: 'buy' })],
  ['wrong-schema', (x: Record<string, unknown>) => ({ ...x, schema: 'fp005-ram-wallet/v1' })],
] as const) {
  publicControlCase('c2-canonical-refuse-' + name, 'strict closed schema before any private port', async () => {
    assert.throws(() => decodePublicControl(wire(mutation({ ...c2RawRow('ready') }))), /canonical|phase|schema/i);
  });
}
for (const [id, bytes] of [
  ['spaces', Buffer.from(JSON.stringify(c2RawRow('ready'), null, 1) + '\n')],
  ['duplicate', Buffer.from(JSON.stringify(c2RawRow('ready')).replace('{', '{"schema":"fp005-public-control/v1",') + '\n')],
  ['escape-alias', Buffer.from(JSON.stringify(c2RawRow('ready')).replace('ready', '\\u0072eady') + '\n')],
  ['bom', Buffer.from('\ufeff' + JSON.stringify(c2RawRow('ready')) + '\n')],
  ['crlf', Buffer.from(JSON.stringify(c2RawRow('ready')) + '\r\n')],
  ['utf8', Uint8Array.of(255, 10)], ['no-lf', Buffer.from('{}')],
  ['two-lf', Buffer.from('{}\n{}\n')], ['over8192', Buffer.from('x'.repeat(8192) + '\n')],
] as const) publicControlCase('c2-wire-refuse-' + id, 'canonical raw framing and aliases', async () => {
  assert.throws(() => decodePublicControl(bytes), /canonical|frame/i);
});
for (const phase of ['ready', 'auth_ready', 'step_done'] as const) {
  publicControlCase('c2-frame-fixed-chunks-' + phase, 'one existing C1 reader; UTF8 split/fixed <=1024 bytes', async () => {
    const bytes = wire(c2RawRow(phase));
    for (let split = 0; split <= bytes.length; split++) {
      const reader = createChannelFrameReader(); const frames: Uint8Array[] = [];
      for (const piece of [bytes.subarray(0, split), bytes.subarray(split)])
        for (let offset = 0; offset < piece.length; offset += 1024) frames.push(...reader.push(piece.subarray(offset, offset + 1024)));
      reader.end(); assert.equal(frames.length, 1); assert.deepEqual(Array.from(frames[0]!), Array.from(bytes));
    }
  });
}
publicControlCase('c2-coalesced-terminal-close-is-unsafe', 'separate writes can coalesce; require Node step_done ACK', async () => {
  const reader = createChannelFrameReader();
  assert.throws(() => reader.push(Buffer.concat([wire(signed(fixture().row()) as object), wire(c2RawRow('close'))])), /poisoned/);
});
publicControlCase('c2-owned-input-coalesced-public', 'adjacent public controls survive a single physical read', async () => {
  const first = wire(c2RawRow('ready')), second = wire(c2RawRow('close'));
  let reads = 0;
  const input = createOwnedChannelReadFrame(async () => { reads++; return Buffer.concat([first, second]); }, () => {});
  assert.deepEqual(Array.from(await input()), Array.from(first));
  assert.equal(input.retainedBytes(), second.length);
  assert.deepEqual(Array.from(await input()), Array.from(second));
  assert.equal(input.retainedBytes(), 0); assert.equal(reads, 1);
});
publicControlCase('c2-owned-input-complete-partial-next', 'next frame partial bytes remain until the next physical read', async () => {
  const first = wire(c2RawRow('close')), second = wire(c2RawRow('ready'));
  const pieces = [Buffer.concat([first, second.subarray(0, 17)]), second.subarray(17)];
  let reads = 0;
  const input = createOwnedChannelReadFrame(async () => pieces[reads++]!, () => {});
  assert.deepEqual(Array.from(await input()), Array.from(first)); assert.equal(reads, 1);
  assert.equal(input.retainedBytes(), 17);
  assert.deepEqual(Array.from(await input()), Array.from(second)); assert.equal(reads, 2);
});
publicControlCase('c2-owned-input-utf8-every-split', 'unchanged fatal UTF8 frame owner receives exact fragments', async () => {
  const first = Buffer.from('é🙂\n'), second = Buffer.from('{}\n'), all = Buffer.concat([first, second]);
  for (let split = 1; split < all.length; split++) {
    const pieces = [all.subarray(0, split), all.subarray(split)]; let reads = 0;
    const input = createOwnedChannelReadFrame(async () => pieces[reads++]!, () => {});
    assert.deepEqual(Array.from(await input()), Array.from(first));
    assert.deepEqual(Array.from(await input()), Array.from(second)); assert.equal(input.retainedBytes(), 0);
  }
});
publicControlCase('c2-owned-input-exact8192-then-public', '8192-byte frame and next control do not share a parser instance', async () => {
  const first = Buffer.from('x'.repeat(8191) + '\n'), second = Buffer.from('{}\n'), all = Buffer.concat([first, second]);
  const pieces: Uint8Array[] = []; for (let offset = 0; offset < all.length; offset += 1024) pieces.push(all.subarray(offset, offset + 1024));
  let reads = 0;
  const input = createOwnedChannelReadFrame(async () => pieces[reads++]!, () => {});
  assert.deepEqual(Array.from(await input()), Array.from(first));
  assert.deepEqual(Array.from(await input()), Array.from(second)); assert.equal(reads, 9);
});
publicControlCase('c2-owned-input-invalid-framing-eof', 'BOM CRLF fatal UTF8 partial EOF and over8192 stay poisoned', async () => {
  for (const bytes of [Buffer.from('\ufeff{}\n'), Buffer.from('{}\r\n'), Uint8Array.of(255, 10), Buffer.from('{}'), Buffer.from('x'.repeat(8192) + '\n')]) {
    let offset = 0;
    const input = createOwnedChannelReadFrame(async () => { const piece = bytes.subarray(offset, offset + 1024); offset += piece.length; return piece; }, () => {});
    await assert.rejects(input()); await assert.rejects(input(), /poisoned/); assert.ok(input.retainedBytes() <= 1024);
  }
});
publicControlCase('c2-owned-input-raw-chunk-cap', 'physical input over1024 refuses before retention', async () => {
  const input = createOwnedChannelReadFrame(async () => Buffer.alloc(1025), () => {});
  await assert.rejects(input(), /chunk bound/); assert.equal(input.retainedBytes(), 0);
});
publicControlCase('c2-owned-input-private-pending-refused', 'buffered public or private bytes cannot precede private dispatch', async () => {
  const first = wire(c2RawRow('close')), terminal = wire(signed(fixture().row()) as object);
  const input = createOwnedChannelReadFrame(async () => Buffer.concat([first, terminal]), () => {});
  assert.deepEqual(Array.from(await input()), Array.from(first));
  assert.throws(input.beforePrivateTerminal, /private pending tail/);
  await assert.rejects(input(true), /poisoned/);
});
publicControlCase('c2-owned-input-private-coalesced-refused', 'private terminal plus next control remains forbidden', async () => {
  const terminal = wire(signed(fixture().row()) as object), next = wire(c2RawRow('close'));
  const input = createOwnedChannelReadFrame(async () => Buffer.concat([terminal, next]), () => {});
  input.beforePrivateTerminal(); await assert.rejects(input(true), /private trailing tail|poisoned/);
});
publicControlCase('c2-owned-input-private-exact-c1', 'an exact isolated terminal still goes only to existing C1 correlation', async () => {
  const request = fixture().row(), terminal = wire(signed(request) as object); let offset = 0;
  const input = createOwnedChannelReadFrame(async () => { const piece = terminal.subarray(offset, offset + 17); offset += piece.length; return piece; }, () => {});
  input.beforePrivateTerminal(); const actual = await input(true);
  assert.deepEqual(decodeChannelTerminal(actual, request), signed(request)); assert.equal(input.retainedBytes(), 0);
});
publicControlCase('c2-owned-input-overlap-poisons', 'a second physical reader cannot consume the first reader buffer', async () => {
  const wait = deferred();
  const input = createOwnedChannelReadFrame(async () => { await wait.promise; return Buffer.from('{}\n'); }, () => {});
  const pending = observe(input()); await microtasks(); await assert.rejects(input(), /overlapping/);
  wait.release(undefined); await pending.settled; assert.equal(pending.state().kind, 'error');
});
publicControlCase('c2-owned-input-original-deadline', 'same outer deadline fences buffered reads and private handoff', async () => {
  let expired = false;
  const input = createOwnedChannelReadFrame(async () => Buffer.from('{}\n{}\n'), () => { if (expired) throw Error('synthetic deadline'); });
  assert.deepEqual(Array.from(await input()), Array.from(Buffer.from('{}\n'))); expired = true;
  await assert.rejects(input(), /deadline/); assert.throws(input.beforePrivateTerminal);
});
for (const [field, value] of [
  ['candidate_sha256', '99'.repeat(32)], ['elf_sha256', '99'.repeat(32)], ['genesis', '0'],
  ['program', '0'], ['admin', '0'], ['buyer', '0'], ['instance', '99'.repeat(32)],
  ['root_nonce', 'GG'.repeat(32)], ['context_sha256', '99'.repeat(32)],
  ['web_url', 'http://127.0.0.1:4173/'], ['api_url', 'http://localhost:8787'],
  ['rpc_url', 'http://127.0.0.1:8899/' ], ['web_url', 'x'.repeat(257)],
] as const) publicControlCase('c2-bootstrap-refuse-' + field + '-' + value.length, 'Root literal pins/URLs/context only', async () => {
  const f = c2NodeFixture(); assert.throws(() => f.owner.bootstrap({ ...c2Frame('bootstrap'), [field]: value } as PublicBootstrap), /pins|context|nonce|limit/i);
  assert.equal(f.captureN(), 0); assert.equal(f.f.calls.length, 0);
});
publicControlCase('c2-node-current-ready-no-bootstrap-document-claim', 'Node current fences are observed after bootstrap', async () => {
  const f = c2NodeFixture(); assert.deepEqual(f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap), c2Frame('ready'));
  assert.equal(f.captureN(), 0);
});
publicControlCase('c2-root-selected-drive-auth-private-b2-owner', 'only selected drive prepares existing private B2 permit', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
  assert.deepEqual(await f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth), c2Frame('auth_ready'));
  assert.equal(f.captureN(), 1); assert.equal(f.f.calls.length, 0);
});
for (const [field, value] of [
  ['root_nonce', '66'.repeat(32)], ['context_sha256', '99'.repeat(32)], ['instance', '99'.repeat(32)],
  ['navigation_generation', '2'], ['navigation_generation', '01'], ['navigation_generation', '18446744073709551616'],
  ['document_nonce', '66'.repeat(32)], ['wallet_epoch', '2'], ['wallet', 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA'],
] as const) publicControlCase('c2-drive-refuse-' + field + '-' + value.length, 'current Node fences and Root correlation, no private call', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
  await assert.rejects(f.owner.driveAuth({ ...c2Frame('drive_auth'), [field]: value } as PublicDriveAuth), /pins|nonce|context|fences/i);
  assert.equal(f.captureN(), 0);
});
for (const [field, value] of [
  ['challenge_id', 'forged'], ['message_sha256', '99'.repeat(32)], ['message_base64', 'AQID'],
  ['message_base64', 'AR=='], ['message_base64', Buffer.alloc(4097).toString('base64')],
] as const) publicControlCase('c2-arm-refuse-' + field + '-' + value.length + (value === 'AR==' ? '-alias' : ''), 'exact captured bytes/digest/identity; Root expectation installed first', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
  await f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth);
  assert.throws(() => f.owner.armAuth({ ...c2Frame('auth_armed'), [field]: value } as PublicAuthArmed), /digest|bytes|challenge|limit/i);
  assert.equal(f.f.calls.length, 0);
});
publicControlCase('c2-auth-size-exact4096', 'opaque exact maximum canonical auth bytes, no policy duplication', async () => {
  const row = { ...c2RawRow('auth_ready'), message_base64: Buffer.alloc(4096).toString('base64'), message_sha256: '00'.repeat(32) };
  // Codec validates digest syntax; Root admission owns exact digest equality.
  assert.equal((decodePublicControl(wire(row)) as PublicAuthReady).message_base64, row.message_base64);
});
publicControlCase('c2-terminal-requires-step-done-before-close', 'C1 known terminal precedes Node ACK and Root close', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
  await f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth); f.owner.armAuth(c2Frame('auth_armed') as PublicAuthArmed);
  const result = await f.owner.dispatchArmedAuth();
  assert.equal(result.kind, 'signed'); assert.equal(result.requestId, '1');
  if (result.kind !== 'signed') assert.fail('signed result required');
  assert.deepEqual(Array.from(result.signature), Array(64).fill(7));
  assert.equal(f.requests.length, 1); assert.equal(f.requests[0]!.payload_base64, c2GoldenMessage);
  assert.deepEqual(f.f.calls[0]!.payload, Array.from(Buffer.from('FP005 C2 public synthetic bytes')));
  assert.throws(() => f.owner.close(c2Frame('close') as PublicClose), /phase|ack/i);
  assert.deepEqual(f.owner.stepDone(result), c2Frame('step_done'));
  assert.deepEqual(f.owner.close(c2Frame('close') as PublicClose), c2Frame('closed'));
});
for (const event of ['eof', 'timeout', 'late', 'unknown', 'overflow', 'write', 'cancel', 'residue'] as const) {
  publicControlCase('c2-poison-permanent-' + event, 'uncertainty is permanent, no corrected replay/reset', async () => {
    const f = c2NodeFixture(); f.owner.uncertain(event); assert.equal(f.owner.state(), 'poisoned');
    assert.throws(() => f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap), /poisoned/i);
    assert.equal(f.captureN(), 0); assert.equal(f.f.calls.length, 0);
  });
}
publicControlCase('c2-closed-late-eof-is-poisoned', 'closed frame alone never proves native wait/group absence', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
  f.owner.close(c2Frame('close') as PublicClose); f.owner.uncertain('late'); assert.equal(f.owner.state(), 'poisoned');
});
publicControlCase('c2-reforged-drive-replay-never-reissues', 'one-use Root nonce correlation is not a second signing ID', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
  await f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth);
  await assert.rejects(f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth), /phase|replay/i);
  assert.equal(f.captureN(), 1); assert.equal(f.f.calls.length, 0);
});
publicControlCase('c2-early-arm-and-close-refuse', 'no signing request or Root close while auth_ready awaits arm/terminal/ACK', async () => {
  for (const phase of ['before-ready', 'before-drive', 'before-terminal'] as const) {
    const f = c2NodeFixture();
    if (phase !== 'before-ready') f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
    if (phase === 'before-terminal') await f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth);
    assert.throws(() => phase === 'before-terminal' ? f.owner.close(c2Frame('close') as PublicClose)
      : f.owner.armAuth(c2Frame('auth_armed') as PublicAuthArmed), /phase/i);
  }
});
async function runPurePublicControl(): Promise<void> {
  let failed = 0;
  for (const test of publicControlCases) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try { await Promise.race([test.run(), new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(Error('public control exceeded 3000ms')), 3000);
    })]); process.stdout.write('PASS ' + test.id + '\n'); }
    catch (error) { failed++; process.stdout.write('FAIL ' + test.id + ': ' + String(error) + '\n'); }
    finally { if (timer !== undefined) clearTimeout(timer); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-c2.pure-controls/v1', evidence_class: 'simulated',
    n: publicControlCases.length, failed, actual_child_n: 0, actual_issuer_n: 0, actual_browser_n: 0, main_n: 0, normal_n: 0 }) + '\n');
  if (failed) process.exitCode = 1;
}
// Prepared existing pure-control cases; source/synthetic n, actual browser n=0.
publicControlCase('c5-deferred-bootstrap-does-not-issue-ready', 'same C2 owner awaits actual refs', async () => {
  const f = c2NodeFixture(); f.owner.beginBrowserBootstrap(c2Frame('bootstrap') as PublicBootstrap);
  assert.equal(f.owner.state(), 'await_browser_refs');
  assert.equal(f.requests.length, 0);
  await assert.rejects(f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth), /phase/);
  assert.equal(f.owner.state(), 'poisoned');
});
publicControlCase('c5-ready-transition-one-use', 'synthetic state control only, no retained native capability', async () => {
  const f = c2NodeFixture(); f.owner.beginBrowserBootstrap(c2Frame('bootstrap') as PublicBootstrap);
  assert.deepEqual(f.owner.browserReferencesReady(), c2Frame('ready'));
  assert.throws(() => f.owner.browserReferencesReady(), /phase|replay/);
});
publicControlCase('c5-buy-market-closed-phase', 'buy navigation has exact C5 keys; claim keeps ordinary market phase', async () => {
  const row: PublicBrowserControl = { schema: 'fp005-public-control/v1', phase: 'open_buy_market',
    instance: '11'.repeat(32), root_nonce: '22'.repeat(32), context_sha256: '33'.repeat(32),
    census_nonce: '44'.repeat(32), pid: '42', market_id: '55'.repeat(32) };
  const ordered = decodePublicControl(encodeRetainedControl(row));
  assert.deepEqual(ordered, retainedControlFrame(row));
  assert.deepEqual(Object.keys(ordered), c2Keys('open_buy_market'));
  for (const patch of [{ market_id: undefined }, { action_kind: 'buy' }, { phase: 'open_buy_market_unknown' }])
    assert.throws(() => decodePublicControl(wire({ ...ordered, ...patch })), /canonical|phase|C5/i);
});

publicControlCase('c5-finite-browser-codec-and-no-absence-wait', 'physical wait domain is closed', async () => {
  const row = { schema: 'fp005-public-control/v1' as const, phase: 'browser_closed' as const,
    instance: '11'.repeat(32), root_nonce: '22'.repeat(32), context_sha256: '33'.repeat(32),
    census_nonce: '44'.repeat(32), pid: '42', wait_kind: 'captured-child-exit-close' as const };
  assert.deepEqual(decodePublicControl(encodePublicControl(row)), row);
  for (const patch of [{ wait_kind: 'pid-absent' }, { pid: '042' }, { native_owned: 'true' }]) {
    assert.throws(() => decodePublicControl(wire({ ...row, ...patch })), /canonical|C5/);
  }
});

// C2 scaffold is appended only after the independent controls above.

/** C2 SOURCE_ONLY public control types. No browser issuance API, queue, second
 * signing reader/ID/counter/reset or permissive auth producer. Actual B3/N2B GREEN
 * plus new runtime admission and compiled behavioral RED precede enforcement. */
export type PublicControlPhase = 'bootstrap' | 'ready' | 'drive_auth' | 'auth_ready' | 'auth_armed' | 'step_done' | 'close' | 'closed' | PublicBrowserControl['phase'];
export type PublicBootstrapProjection = Readonly<{
  schema: 'fp005-public-control/v1'; phase: 'bootstrap'; instance: string; root_nonce: string;
  candidate_sha256: string; elf_sha256: string; genesis: string; program: string; admin: string; buyer: string;
  web_url: string; api_url: string; rpc_url: string;
}>;
/** Explicit projection above excludes digest and actual document identity;
 * canonical ordered JSON+LF SHA is a public correlation check, never auth proof. */
export type PublicBootstrap = PublicBootstrapProjection & Readonly<{ context_sha256: string }>;
export type PublicControlHeader = Readonly<{
  schema: 'fp005-public-control/v1'; instance: string; root_nonce: string; context_sha256: string;
}>;
export type PublicCurrentFences = Readonly<{
  navigation_generation: string; document_nonce: string; wallet_epoch: string; wallet: string;
}>;
export type PublicReady = PublicControlHeader & PublicCurrentFences & Readonly<{ phase: 'ready' }>;
export type PublicDriveAuth = PublicControlHeader & PublicCurrentFences & Readonly<{ phase: 'drive_auth' }>;
export type PublicAuthBytes = Readonly<{ challenge_id: string; message_sha256: string; message_base64: string }>;
export type PublicAuthReady = PublicControlHeader & PublicCurrentFences & PublicAuthBytes & Readonly<{ phase: 'auth_ready' }>;
export type PublicAuthArmed = PublicControlHeader & PublicCurrentFences & PublicAuthBytes & Readonly<{ phase: 'auth_armed' }>;
export type PublicStepDone = PublicControlHeader & PublicCurrentFences & Readonly<{
  phase: 'step_done'; request_id: string; terminal_kind: 'signed' | 'refused';
}>;
export type PublicClose = PublicControlHeader & Readonly<{ phase: 'close' }>;
export type PublicClosed = PublicControlHeader & Readonly<{ phase: 'closed' }>;
export type PublicControlFrame = PublicBootstrap | PublicReady | PublicDriveAuth | PublicAuthReady | PublicAuthArmed | PublicStepDone | PublicClose | PublicClosed | PublicBrowserControl;
export type PublicControlState = 'non_admitted' | 'await_bootstrap' | 'await_browser_refs' | 'ready' | 'preparing_auth' | 'preparing_action' | 'await_action_arm' | 'await_root_arm' | 'await_terminal' | 'step_done' | 'closed' | 'poisoned';
export type PublicControlUncertainty = 'eof' | 'timeout' | 'late' | 'unknown' | 'overflow' | 'write' | 'cancel' | 'residue';
// C2-FIXTURE independent SOURCE controls. These do not run on import.
// Per-drive nonce changes never replace the frozen bootstrap projection digest.
function c2SelectedFrame(phase: PublicControlPhase, nonce: string, id = '1'): PublicControlFrame {
  const row: Record<string, string> = { ...c2RawRow(phase), root_nonce: nonce };
  if (phase === 'step_done') row.request_id = id;
  return row as unknown as PublicControlFrame;
}
async function c2Armed(f: ReturnType<typeof c2NodeFixture>, nonce = '55'.repeat(32)) {
  const ready = await f.owner.driveAuth(c2SelectedFrame('drive_auth', nonce) as PublicDriveAuth);
  assert.deepEqual(ready, c2SelectedFrame('auth_ready', nonce));
  assert.equal(ready.context_sha256, c2GoldenContext);
  f.owner.armAuth(c2SelectedFrame('auth_armed', nonce) as PublicAuthArmed);
}
publicControlCase('c2-ack-before-actual-dispatch-refused', 'a fabricated result cannot acknowledge an armed request', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
  assert.throws(() => f.owner.stepDone({ kind: 'signed', requestId: '1', signature: Uint8Array.from(Array(64).fill(7)) }), /phase|pending|result|ack/i);
  assert.equal(f.requests.length, 0);
});
publicControlCase('c2-ack-structural-copy-refused', 'exact returned B1 result identity is required', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
  const result = await f.owner.dispatchArmedAuth();
  assert.throws(() => f.owner.stepDone({ ...result }), /identity|result|ack/i);
});
publicControlCase('c2-ack-exact-result-one-use', 'a matching B1 result can acknowledge only once', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
  const result = await f.owner.dispatchArmedAuth();
  assert.deepEqual(f.owner.stepDone(result), c2Frame('step_done'));
  assert.throws(() => f.owner.stepDone(result), /phase|replay|ack/i);
});
for (const tamper of ['request', 'bytes', 'terminal-id'] as const) {
  publicControlCase('c2-actual-pending-mismatch-' + tamper, 'mismatch during an actual B1/C1 pending request poisons', async () => {
    const f = c2NodeFixture(true); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
    const pending = observe(f.owner.dispatchArmedAuth()); await microtasks();
    assert.equal(f.requests.length, 1); assert.equal(f.transport.state(), 'awaiting');
    const actual = f.f.calls[0]!.request; assert.equal(actual.request_id, '1');
    if (tamper === 'terminal-id') assert.throws(() => f.owner.knownTerminal(actual,
      { ...signed(actual) as ChannelTerminal, request_id: '2' }), /correlation|pending|phase|terminal/i);
    else assert.throws(() => f.owner.signingRequest(tamper === 'request' ? { ...actual, request_id: '2' } : actual,
      tamper === 'bytes' ? Uint8Array.of(1, 2, 3) : Buffer.from(c2GoldenMessage, 'base64')), /bytes|pending|phase|request/i);
    assert.equal(f.owner.state(), 'poisoned');
    f.replyActual(); await pending.settled; assert.equal(pending.state().kind, 'error');
  });
}
publicControlCase('c2-raw-terminal-cannot-enable-ack', 'a correlated-looking frame without actual pending dispatch poisons', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
  const row = f.f.row({ payload_base64: c2GoldenMessage });
  assert.throws(() => f.owner.knownTerminal(row, signed(row) as ChannelTerminal), /pending|phase|terminal/i);
  assert.equal(f.owner.state(), 'poisoned'); assert.equal(f.requests.length, 0);
});
for (const field of ['documentNonce', 'walletEpoch', 'navigationGeneration'] as const) {
  publicControlCase('c2-ack-late-fence-' + field, 'current fences still bind the exact returned result before ACK', async () => {
    const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
    const result = await f.owner.dispatchArmedAuth();
    f.f.change({ [field]: field === 'documentNonce' ? '99'.repeat(32) : '2' });
    assert.throws(() => f.owner.stepDone(result), /fence|current|binding|ack/i);
    assert.equal(f.owner.state(), 'poisoned');
  });
}
publicControlCase('c2-c1-uncorrelated-terminal-poisons-owner', 'C1 rejection cannot create a returned result or enable ACK', async () => {
  const f = c2NodeFixture(true); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
  const pending = observe(f.owner.dispatchArmedAuth()); await microtasks(); assert.equal(f.requests.length, 1);
  assert.throws(() => f.transport.receive(wire({ ...signed(f.requests[0]!) as ChannelTerminal, request_id: '2' })), /transport/i);
  await pending.settled; assert.equal(pending.state().kind, 'error');
  assert.equal(f.transport.state(), 'poisoned'); assert.equal(f.owner.state(), 'poisoned');
});
publicControlCase('c2-current-fence-changes-before-c1-return-refused', 'B1 stale-fence rejection never yields an ACK-capable result', async () => {
  const f = c2NodeFixture(true); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
  const pending = observe(f.owner.dispatchArmedAuth()); await microtasks(); assert.equal(f.requests.length, 1);
  f.f.change({ documentNonce: '99'.repeat(32) }); f.replyActual(); await pending.settled;
  assert.equal(pending.state().kind, 'error'); assert.equal(f.owner.state(), 'poisoned');
});
publicControlCase('c2-next-drive-fresh-nonce-frozen-context-b1-id2', 'bootstrap/ready do not consume nonce; only B1 owns IDs', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap); await c2Armed(f);
  const first = await f.owner.dispatchArmedAuth(); assert.deepEqual(f.owner.stepDone(first), c2Frame('step_done'));
  await c2Armed(f, '66'.repeat(32)); const second = await f.owner.dispatchArmedAuth();
  assert.equal(second.requestId, '2'); assert.deepEqual(f.requests.map(row => row.request_id), ['1', '2']);
  assert.deepEqual(f.owner.stepDone(second), c2SelectedFrame('step_done', '66'.repeat(32), '2'));
  assert.deepEqual(f.owner.close(c2SelectedFrame('close', '66'.repeat(32)) as PublicClose), c2SelectedFrame('closed', '66'.repeat(32)));
  assert.equal(f.captureN(), 2); assert.equal(f.f.calls.length, 2);
});
publicControlCase('c2-nonadjacent-used-nonce-refused', 'a completed first nonce cannot replay after a fresh second drive', async () => {
  const f = c2NodeFixture(); f.owner.bootstrap(c2Frame('bootstrap') as PublicBootstrap);
  for (const nonce of ['55'.repeat(32), '66'.repeat(32)]) {
    await c2Armed(f, nonce); f.owner.stepDone(await f.owner.dispatchArmedAuth());
  }
  await assert.rejects(f.owner.driveAuth(c2Frame('drive_auth') as PublicDriveAuth), /nonce|replay/i);
  assert.equal(f.captureN(), 2); assert.equal(f.requests.length, 2);
});

/** Private B2/SDK owner remains the sole canonical-message, policy and TTL owner.
 * C2 copies its exact public projection only; no request/response body/cookies,
 * bearer/verify/logout payload or browser-supplied permit enters these frames. */
export type PublicControlOwnerOptions = Readonly<{
  pins: BridgePins; guard: Pick<SigningGuard, 'dispatchOwned'>; getTrustedBinding: () => TrustedBinding;
  webUrl: string; apiUrl: string; rpcUrl: string;
  publishSelectedTransaction?: (frame: PublicBrowserControl) => Promise<void>;
  captureSelectedJournal?: (packet: Uint8Array) => Promise<string>;
  captureSelectedAuth: () => Promise<Readonly<{ challengeId: string; capture: AuthCapturePermit }>>;
}>;
export type PublicControlOwner = Readonly<{
  refreshReadyBinding: () => PublicReady;
  beginTransaction: (frame: PublicBrowserControl) => void;
  captureTransaction: (source: BindingSource, packet: Uint8Array, permit: SigningPermit) => Promise<SigningResult>;
  armTransaction: (frame: PublicBrowserControl) => void;
  prepareSigningJournal: (request: SigningEnvelope, journal: string) => Promise<void>;
  armSigningJournal: (frame: PublicBrowserControl) => void;
  transactionDone: (actual: SigningResult) => PublicBrowserControl;
  bootstrap: (frame: PublicBootstrap) => PublicReady;
  beginBrowserBootstrap: (frame: PublicBootstrap) => void;
  browserReferencesReady: () => PublicReady;
  driveAuth: (rootSelectedFrame: PublicDriveAuth) => Promise<PublicAuthReady>;
  /** Root has explicitly installed existing C1 expectation before this signal.
   * Node compares captured bytes and current fences before any B1 dispatch. */
  armAuth: (rootInstalledFrame: PublicAuthArmed) => PublicAuthArmed;
  /** Private composition observes actual B1 request before existing C1 signer.
   * No public frame creates a pending record or Root signing expectation. */
  signingRequest: (actualRequest: SigningEnvelope, payload: Uint8Array) => void;
  knownTerminal: (actualRequest: SigningEnvelope, actualTerminal: ChannelTerminal) => void;
  dispatchArmedAuth: () => Promise<SigningResult>;
  /** Future pending binds request/terminal and EXACT returned B1 result reference,
   * matching kind/ID/signature/current fences before consuming its one-use ACK.
   * Structural copies, early/raw terminals and stale fences cannot acknowledge. */
  stepDone: (actualB1Result: SigningResult) => PublicStepDone;
  close: (frame: PublicClose) => PublicClosed;
  uncertain: (event: PublicControlUncertainty) => void;
  state: () => PublicControlState;
}>;
function c2NonAdmitted(): never { throw Error('FP-005 C2 NON_ADMITTED: compiled behavioral RED and runtime admission required'); }
// BEGIN FP005 C2 STREAM CLEANUP NEGATIVE SOURCE PORT.
export type C2NegativeFault = 'stderr_lifetime_tail_over4096' | 'eof_ignored_forced_cleanup';
/** Two Root-selected diagnostic instance tags on the same fixed probe entry.
 * Public selection grants no signing permit, expectation or native custody.
 * Future peers emit actual stderr4097 across ready/next-phase with >1024 EOF
 * tail, or remain alive despite stdin EOF. SOURCE executes neither behavior. */
export async function runOwnedChannelNegativeProbe(fault: C2NegativeFault, bootstrap: PublicBootstrap): Promise<void> {
  const tag = fault === 'stderr_lifetime_tail_over4096' ? 'a1' : 'a2';
  requireGuard(bootstrap.instance === tag.repeat(32), 'diagnostic instance');
  const deadline = Date.now() + 5500, raw = Buffer.alloc(1024);
  const pause = () => new Promise<void>(resolve => setTimeout(resolve, 1));
  async function write(fd: number, bytes: Uint8Array) {
    for (let offset = 0; offset < bytes.length;) {
      requireGuard(Date.now() < deadline, 'diagnostic write timeout');
      try { const n = c2Write(fd, bytes, offset, Math.min(1024, bytes.length - offset)); requireGuard(n > 0, 'diagnostic write'); offset += n; }
      catch (error) { if ((error as NodeJS.ErrnoException).code !== 'EAGAIN') throw error; await pause(); }
    }
  }
  const header = { schema: 'fp005-public-control/v1' as const, instance: bootstrap.instance,
    root_nonce: bootstrap.root_nonce, context_sha256: bootstrap.context_sha256 };
  const fences = { navigation_generation: '1', document_nonce: '44'.repeat(32), wallet_epoch: '1', wallet: bootstrap.admin };
  if (fault === 'stderr_lifetime_tail_over4096') await write(2, Buffer.alloc(1024, 120));
  await write(1, encodePublicControl({ schema: header.schema, phase: 'ready', instance: header.instance,
    root_nonce: header.root_nonce, context_sha256: header.context_sha256, ...fences }));
  const reader = createChannelFrameReader();
  let selected: PublicControlFrame | undefined;
  while (selected === undefined) {
    requireGuard(Date.now() < deadline, 'diagnostic ready ack timeout');
    let n: number;
    try { n = c2Read(0, raw, 0, 1024, null); }
    catch (error) { if ((error as NodeJS.ErrnoException).code !== 'EAGAIN') throw error; await pause(); continue; }
    requireGuard(n > 0, 'diagnostic early eof');
    const frames = reader.push(raw.subarray(0, n));
    if (frames.length) { reader.end(); selected = decodePublicControl(frames[0]!); }
  }
  requireGuard(selected.phase === 'drive_auth' && selected.instance === header.instance
    && selected.root_nonce === header.root_nonce && selected.context_sha256 === header.context_sha256
    && c2FenceKeys.every(key => selected![key as keyof PublicDriveAuth] === fences[key as keyof typeof fences]), 'diagnostic exact ready ack');
  if (fault === 'stderr_lifetime_tail_over4096') {
    // No stdout next phase. Lifetime total=4097, next-phase EOF tail=3073.
    await write(2, Buffer.alloc(3073, 120));
    return;
  }
  // Intentionally ignore stdin EOF. Only Root's native owner can force cleanup.
  await new Promise<void>(() => { setInterval(() => {}, 1000); });
}
// END FP005 C2 STREAM CLEANUP NEGATIVE SOURCE PORT.
import { createHash as c2Hash } from 'node:crypto';
import { readSync as c2Read, writeSync as c2Write, closeSync as c2Close } from 'node:fs';
const c2ProjectionKeys = ['schema', 'phase', 'instance', 'root_nonce', 'candidate_sha256', 'elf_sha256', 'genesis', 'program', 'admin', 'buyer', 'web_url', 'api_url', 'rpc_url'];
const c2HeaderKeys = ['schema', 'phase', 'instance', 'root_nonce', 'context_sha256'];
const c2FenceKeys = ['navigation_generation', 'document_nonce', 'wallet_epoch', 'wallet'];
const c2AuthKeys = ['challenge_id', 'message_sha256', 'message_base64'];
function c2Keys(phase: string): string[] {
  const browserKeys = c5WireKeys(phase); if (browserKeys) return [...c2HeaderKeys, ...browserKeys];
  if (phase === 'bootstrap') return [...c2ProjectionKeys, 'context_sha256'];
  if (phase === 'close' || phase === 'closed') return c2HeaderKeys;
  requireGuard(['ready', 'drive_auth', 'auth_ready', 'auth_armed', 'step_done'].includes(phase), 'canonical phase');
  return [...c2HeaderKeys, ...c2FenceKeys, ...(phase === 'auth_ready' || phase === 'auth_armed' ? c2AuthKeys : phase === 'step_done' ? ['request_id', 'terminal_kind'] : [])];
}
function c2Digest(bytes: Uint8Array): string { return c2Hash('sha256').update(bytes).digest('hex'); }
// Closed recorded identity syntax shared by live wire and finite DATA readers.
// Parsing it creates no native owner or custody capability.
function c5BirthRecord(value:string,pid:string):{platform:'darwin'|'linux';boot?:string}|undefined {
  if(value.length>128||!/^[1-9][0-9]{0,9}$/.test(pid)||BigInt(pid)>2147483647n)return undefined;
  if(new RegExp('^'+pid+':[0-9]+:[0-9]+$').test(value))return {platform:'darwin'};
  const linux=new RegExp('^linux:'+pid+':([a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}):([1-9][0-9]*)$').exec(value);
  if(!linux||linux[2]!.length>20||BigInt(linux[2]!)>18446744073709551615n)return undefined;
  return {platform:'linux',boot:linux[1]!};
}
function c2Validate(row: Record<string, string>): void {
  const keys = c2Keys(row.phase);
  requireGuard(JSON.stringify(Object.keys(row)) === JSON.stringify(keys) && keys.every(key => typeof row[key] === 'string'), 'canonical fields');
  requireGuard(row.schema === 'fp005-public-control/v1', 'canonical schema');
  requireGuard(['instance', 'root_nonce', 'context_sha256'].every(key => hex64.test(row[key]!)), 'canonical pins nonce context');
  if (c5WireKeys(row.phase)) {
    for (const key of c5WireKeys(row.phase)!) {
      const value = row[key]!;
      if (key === 'chunk_base64') { decodeBase64(value, 4096); continue; }
      if (['observation_nonce', 'artifact_sha256', 'chunk_sha256'].includes(key)) { requireGuard(hex64.test(value), 'Observation digest'); continue; }
      if (key === 'artifact_kind') { requireGuard((retainedObservationKinds as readonly string[]).includes(value), 'Observation kind'); continue; }
      if (key === 'journal_id') { requireGuard(/^[A-Za-z0-9_-]{1,128}$/.test(value), 'Existing journal ID'); continue; }
      if (key === 'market_address') { requireGuard(value === '' || addressSyntax.test(value), 'Selected native Result position'); continue; }
      if (key === 'card_label') { requireGuard(["I'm in card", 'Result card'].includes(value), 'Selected actual card'); continue; }
      if (['artifact_length', 'chunk_count', 'chunk_index'].includes(key)) { requireGuard(/^(0|[1-9][0-9]*)$/.test(value)
        && Number.isSafeInteger(Number(value)) && Number(value) <= (row.artifact_kind?.startsWith('png_')
          ? key === 'artifact_length' ? 1048576 : 256 : key === 'artifact_length' ? 262144 : 64)
        && (key === 'chunk_index' || Number(value) > 0), 'Finite observation scalar'); continue; }
      if (key === 'input_base64') { decodeBase64(value, 4096); continue; }
      if (key === 'output_base64') { decodeBase64(value, 5400); continue; }
      if (key === 'parameters_base64' || key === 'journal_base64') { decodeBase64(value, 2048); continue; }
      if (key === 'packet_base64') { decodeBase64(value, 1232); continue; }
      if (key === 'market_id' && ['export_share_svg', 'svg_exported'].includes(row.phase)) {
        requireGuard(row.card_label === 'Result card' ? hex64.test(value) : row.card_label === "I'm in card" && value === '', 'Selected SVG market ID'); continue;
      }
      if (['action_nonce', 'packet_sha256', 'market_id', 'document_nonce', 'sdk_nonce', 'input_sha256'].includes(key)) { requireGuard(hex64.test(value), 'Action digest'); continue; }
      if (['navigation_generation', 'wallet_epoch', 'request_id'].includes(key)) { requireGuard(canonicalU64(value), 'Action current scalar'); continue; }
      if (key === 'wallet') { requireGuard(addressSyntax.test(value), 'Action wallet'); continue; }
      if (key === 'action_kind') { requireGuard(['buy', 'claim', 'lifecycle'].includes(value), 'Action kind'); continue; }
      if (key === 'terminal_kind') { requireGuard(['signed', 'refused'].includes(value), 'Action terminal'); continue; }
      if (key === 'public_pins_base64' || key === 'browser_pin_base64') decodeBase64(value, 4096);
      else if (key === 'census_nonce' || key === 'config_sha256') requireGuard(hex64.test(value), 'C5 hex correlation');
      else if (key === 'pid' || key === 'pgid') requireGuard(/^[1-9][0-9]{0,9}$/.test(value) && BigInt(value) <= 2147483647n, 'C5 native PID domain');
      else if (key === 'child_kind') requireGuard(value === 'browser', 'C5 selected child');
      else if (key === 'birth_identity') requireGuard(c5BirthRecord(value,row.pid!)!==undefined, 'C5 native birth field');
      else if (key === 'wait_kind') requireGuard(value === 'captured-child-exit-close', 'C5 captured wait domain');
      else throw Error('C5 finite field');
    }
    return;
  }
  if (row.phase === 'bootstrap') {
    requireGuard(['candidate_sha256', 'elf_sha256'].every(key => hex64.test(row[key]!)), 'canonical pins');
    requireGuard(['genesis', 'program', 'admin', 'buyer'].every(key => addressSyntax.test(row[key]!)), 'canonical pins');
    requireGuard(['web_url', 'api_url', 'rpc_url'].every(key => row[key]!.length <= 256), 'limit URL');
  }
  if ('navigation_generation' in row) requireGuard(canonicalU64(row.navigation_generation!) && canonicalU64(row.wallet_epoch!) && hex64.test(row.document_nonce!) && addressSyntax.test(row.wallet!), 'canonical fences');
  if ('message_base64' in row) {
    requireGuard(hex64.test(row.message_sha256!) && row.challenge_id!.length > 0 && row.challenge_id!.length <= 256, 'canonical digest challenge');
    decodeBase64(row.message_base64!, 4096);
  }
  if (row.phase === 'step_done') requireGuard(canonicalU64(row.request_id!) && ['signed', 'refused'].includes(row.terminal_kind!), 'canonical terminal');
}
export function publicControlContextDigest(projection: PublicBootstrapProjection): string {
  requireGuard(JSON.stringify(Object.keys(projection)) === JSON.stringify(c2ProjectionKeys) && Object.values(projection).every(value => typeof value === 'string'), 'canonical projection');
  return c2Digest(wire(projection));
}
export function encodePublicControl(frame: PublicControlFrame): Uint8Array {
  c2Validate(frame as unknown as Record<string, string>); const bytes = wire(frame);
  requireGuard(bytes.length <= 8192, 'frame limit'); return bytes;
}
export function decodePublicControl(bytes: Uint8Array): PublicControlFrame {
  requireGuard(bytes.length <= 8192 && bytes.length > 0 && bytes[bytes.length - 1] === 10, 'canonical frame');
  const text = Buffer.from(bytes).toString('utf8');
  requireGuard(Buffer.from(text).equals(Buffer.from(bytes)), 'canonical UTF8 frame');
  let row: Record<string, string>;
  try { row = JSON.parse(text); } catch { throw Error('canonical frame'); }
  requireGuard(row !== null && typeof row === 'object' && !Array.isArray(row), 'canonical frame');
  c2Validate(row); requireGuard(Buffer.from(wire(row)).equals(Buffer.from(bytes)), 'canonical frame');
  return row as unknown as PublicControlFrame;
}
/** Future control/raw signing phases share exactly the existing C1 reader per
 * direction and fixed <=1024 raw chunks; never add a second signing transport.
 * Closed ordered string fields, URLs<=256, JSON+LF<=8192, auth<=4096/tx<=1232.
 * Construction/import calls no port and reads no stdin/browser/network/crypto. */
export function createPublicControlOwner(options: PublicControlOwnerOptions): PublicControlOwner {
  let state: PublicControlState = 'await_bootstrap', bootstrap: PublicBootstrap | undefined;
  let binding: TrustedBinding | undefined, nonce = '', capture: AuthCapturePermit | undefined, auth: PublicAuthBytes | undefined;
  const used = new Set<string>();
  let dispatching = false, pending: SigningEnvelope | undefined, terminal: ChannelTerminal | undefined, result: SigningResult | undefined;
  const guard = options.guard;
  let selectedAction: PublicBrowserControl | undefined, selectedTransaction: Readonly<{ packet: Uint8Array; permit: SigningPermit }> | undefined;
  let transactionReady: PublicBrowserControl | undefined;
  const actionNonces = new Set<string>();
  let actionArm: { promise: Promise<void>; resolve: () => void; reject: (error: Error) => void } | undefined;
  let journalReady: PublicBrowserControl | undefined;
  let journalArm: { promise: Promise<void>; resolve: () => void } | undefined;
  function check(ok: boolean, message: string, poison = true): asserts ok {
    if (state === 'poisoned') throw Error('poisoned');
    if (!ok) { if (poison) state = 'poisoned'; throw Error(message); }
  }
  function current() { const b = options.getTrustedBinding(); check(bindingFields.every(key => binding?.[key] === b[key]), 'current fences'); }
  function fences(b: TrustedBinding): PublicCurrentFences { return { navigation_generation: b.navigationGeneration, document_nonce: b.documentNonce, wallet_epoch: b.walletEpoch, wallet: b.wallet }; }
  function header(phase: PublicControlPhase) { return { schema: 'fp005-public-control/v1' as const, phase, instance: bootstrap!.instance, root_nonce: nonce, context_sha256: bootstrap!.context_sha256 }; }
  function correlated(frame: PublicControlFrame, withFences = true) {
    check(frame.instance === bootstrap?.instance, 'pins'); check(frame.context_sha256 === bootstrap?.context_sha256, 'context'); check(frame.root_nonce === nonce, 'nonce');
    if (withFences) { current(); const expected = fences(binding!); check(c2FenceKeys.every(key => (frame as unknown as Record<string, string>)[key] === (expected as unknown as Record<string, string>)[key]), 'fences'); }
  }
  function prepareBootstrap(frame: PublicBootstrap) {
      check(state === 'await_bootstrap', 'phase');
      try { encodePublicControl(frame); } catch { check(false, 'pins nonce context limit'); }
      const p = Object.fromEntries(c2ProjectionKeys.map(key => [key, (frame as unknown as Record<string, string>)[key]])) as PublicBootstrapProjection;
      check(frame.instance === options.pins.instance && frame.candidate_sha256 === options.pins.candidateSha256 && frame.elf_sha256 === options.pins.elfSha256 && frame.genesis === options.pins.genesis && frame.program === options.pins.program && options.pins.knownWallets[0] === frame.admin && options.pins.knownWallets[1] === frame.buyer && frame.web_url === options.webUrl && frame.api_url === options.apiUrl && frame.rpc_url === options.rpcUrl, 'pins');
      check(frame.context_sha256 === publicControlContextDigest(p), 'context');
    bootstrap = Object.freeze({ ...frame }); nonce = frame.root_nonce;
  }
  // SAME C2 control owner. B1 still owns IDs/permits and C1 owns terminal bytes.
  const actionCapture = async (source: BindingSource, payload: Uint8Array, permit: SigningPermit): Promise<SigningResult> => {
    check(state === 'preparing_action' && selectedAction !== undefined && selectedTransaction === undefined, 'action capture phase');
    current(); check(referenceFields.every(key => source[key] === binding![key]), 'action actual references');
    check(payload.byteLength > 0 && payload.byteLength <= 1232, 'action original packet bounds');
    const packet = Uint8Array.from(payload), armed = actionArm!;
    selectedTransaction = Object.freeze({ packet, permit });
    const journal = await options.captureSelectedJournal!(packet); current();
    transactionReady = { schema: 'fp005-public-control/v1', phase: 'transaction_ready', instance: bootstrap!.instance,
      root_nonce: bootstrap!.root_nonce, context_sha256: bootstrap!.context_sha256, census_nonce: selectedAction.census_nonce,
      pid: selectedAction.pid, action_nonce: selectedAction.action_nonce,
      ...fences(binding!), packet_sha256: c2Digest(packet), packet_base64: Buffer.from(packet).toString('base64'), journal_base64: journal };
    state = 'await_action_arm';
    await options.publishSelectedTransaction!(transactionReady);
    await armed.promise;
    current(); check((state as PublicControlState) === 'await_terminal' && !dispatching && pending === undefined, 'action root arm phase');
    dispatching = true;
    try {
      const returned = await guard.dispatchOwned(source, 'sign_transaction', packet, permit);
      const actualPending = pending as SigningEnvelope | undefined;
      const actualTerminal = terminal as ChannelTerminal | undefined;
      check(actualPending !== undefined && actualTerminal !== undefined && returned.requestId === actualPending.request_id
        && returned.kind === actualTerminal.kind, 'action correlated result');
      if (returned.kind === 'signed' && actualTerminal.kind === 'signed')
        check(Buffer.from(returned.signature).equals(Buffer.from(actualTerminal.signature_base64, 'base64')), 'action exact signature');
      current(); result = returned; state = 'step_done'; return returned;
    } catch (error) { state = 'poisoned'; throw error; }
    finally { dispatching = false; }
  };
  const actionDone = (actual: SigningResult): PublicBrowserControl => {
    check(state === 'step_done' && actual === result && selectedAction !== undefined, 'action exact result identity');
    current(); const frame = { schema: 'fp005-public-control/v1' as const, phase: 'transaction_done' as const,
      instance: bootstrap!.instance, root_nonce: bootstrap!.root_nonce, context_sha256: bootstrap!.context_sha256,
      census_nonce: selectedAction!.census_nonce,
      pid: selectedAction!.pid, action_nonce: selectedAction!.action_nonce, request_id: actual.requestId, terminal_kind: actual.kind } as PublicBrowserControl;
    selectedAction = undefined; selectedTransaction = undefined; transactionReady = undefined; actionArm = undefined; journalReady = undefined; journalArm = undefined;
    pending = undefined; terminal = undefined; result = undefined; state = 'ready'; return frame;
  };

  const owner: PublicControlOwner = Object.freeze({
    refreshReadyBinding() {
      check(state === 'ready' && pending === undefined && !dispatching, 'Refresh during pending control');
      binding = Object.freeze({ ...options.getTrustedBinding() }); return { ...header('ready'), ...fences(binding) } as PublicReady;
    },
    beginTransaction(frame) {
      check(state === 'ready' && options.publishSelectedTransaction !== undefined && options.captureSelectedJournal !== undefined && hex64.test(frame.action_nonce!)
        && !actionNonces.has(frame.action_nonce!) && ['buy', 'claim', 'lifecycle'].includes(frame.action_kind!), 'Selected action phase/replay');
      current(); actionNonces.add(frame.action_nonce!); selectedAction = Object.freeze({ ...frame });
      let resolve!: () => void, reject!: (error: Error) => void;
      const promise = new Promise<void>((yes, no) => { resolve = yes; reject = no; }); void promise.catch(() => {});
      actionArm = { promise, resolve, reject }; state = 'preparing_action';
    },
    captureTransaction: actionCapture,
    armTransaction(frame) {
      check(state === 'await_action_arm' && transactionReady !== undefined, 'Selected transaction arm/replay'); current();
      const expected = { ...transactionReady!, phase: 'transaction_armed' as const };
      check(Buffer.from(encodePublicControl(frame)).equals(Buffer.from(encodePublicControl(expected))), 'Exact Root transaction arm');
      state = 'await_terminal'; actionArm!.resolve();
    },
    transactionDone: actionDone,
    async prepareSigningJournal(request, journal) {
      check(state === 'await_terminal' && pending === request && selectedAction !== undefined && journalArm === undefined, 'Actual signing journal request identity'); current();
      decodeBase64(journal, 2048);
      journalReady = { schema: 'fp005-public-control/v1', phase: 'transaction_journal', instance: bootstrap!.instance,
        root_nonce: bootstrap!.root_nonce, context_sha256: bootstrap!.context_sha256, census_nonce: selectedAction!.census_nonce,
        pid: selectedAction!.pid, action_nonce: selectedAction!.action_nonce, request_id: request.request_id, journal_base64: journal };
      let resolve!: () => void;
      const promise = new Promise<void>(yes => { resolve = yes; }); journalArm = { promise, resolve };
      await options.publishSelectedTransaction!(journalReady); await promise; current();
    },
    armSigningJournal(frame) {
      check(state === 'await_terminal' && pending !== undefined && journalReady !== undefined && journalArm !== undefined, 'Actual signing journal ACK phase'); current();
      const expected = { ...journalReady!, phase: 'transaction_journal_armed' as const };
      check(Buffer.from(encodePublicControl(frame)).equals(Buffer.from(encodePublicControl(expected))), 'Exact retained Root journal ACK');
      const actual = journalArm; journalArm = undefined; actual.resolve();
    },
    bootstrap(frame) {
      prepareBootstrap(frame); binding = Object.freeze({ ...options.getTrustedBinding() }); state = 'ready';
      return { ...header('ready'), ...fences(binding) } as PublicReady;
    },
    beginBrowserBootstrap(frame) { prepareBootstrap(frame); state = 'await_browser_refs'; },
    browserReferencesReady() {
      check(state === 'await_browser_refs', 'phase/replay');
      binding = Object.freeze({ ...options.getTrustedBinding() }); state = 'ready';
      return { ...header('ready'), ...fences(binding) } as PublicReady;
    },
    async driveAuth(frame) {
      check(!used.has(frame.root_nonce), 'nonce replay'); check(state === 'ready', 'phase');
      check(hex64.test(frame.root_nonce) && (used.size > 0 || frame.root_nonce === nonce), 'nonce');
      nonce = frame.root_nonce; correlated(frame); used.add(nonce); state = 'preparing_auth';
      try {
        capture = await options.captureSelectedAuth().then(selected => { auth = { challenge_id: selected.challengeId, message_sha256: c2Digest(selected.capture.message), message_base64: Buffer.from(selected.capture.message).toString('base64') }; return selected.capture; });
        current(); check(state === 'preparing_auth', 'phase'); state = 'await_root_arm'; return { ...header('auth_ready'), ...fences(binding!), ...auth! } as PublicAuthReady;
      } catch (error) { state = 'poisoned'; throw error; }
    },
    armAuth(frame) {
      check(state === 'await_root_arm', 'phase'); correlated(frame);
      try { decodeBase64(frame.message_base64, 4096); } catch { check(false, 'bytes limit'); }
      check(frame.challenge_id === auth?.challenge_id, 'challenge'); check(frame.message_sha256 === auth?.message_sha256, 'digest'); check(frame.message_base64 === auth?.message_base64, 'bytes');
      state = 'await_terminal'; return { ...header('auth_armed'), ...fences(binding!), ...auth! } as PublicAuthArmed;
    },
    signingRequest(request, payload) {
      check(state === 'await_terminal' && dispatching && pending === undefined, 'pending request phase'); current();
      const expectedPayload = selectedTransaction?.packet ?? capture?.message;
      check(expectedPayload !== undefined && request.op === (selectedTransaction ? 'sign_transaction' : 'sign_message') && request.instance === bootstrap?.instance && request.candidate_sha256 === bootstrap?.candidate_sha256 && request.elf_sha256 === bootstrap?.elf_sha256 && request.genesis === bootstrap?.genesis && request.program === bootstrap?.program && request.wallet === binding?.wallet && request.document_nonce === binding?.documentNonce && request.wallet_epoch === binding?.walletEpoch && request.navigation_generation === binding?.navigationGeneration && request.payload_base64 === Buffer.from(expectedPayload).toString('base64') && Buffer.from(payload).equals(Buffer.from(expectedPayload)), 'pending bytes request');
      pending = request;
    },
    knownTerminal(request, actual) {
      check(state === 'await_terminal' && dispatching && pending === request && terminal === undefined, 'pending terminal phase'); current();
      check(actual.instance === request.instance && actual.request_id === request.request_id && actual.op === request.op && (actual.kind === 'signed' || actual.kind === 'refused'), 'terminal correlation'); terminal = actual;
    },
    async dispatchArmedAuth() {
      check(state === 'await_terminal' && !dispatching && capture !== undefined && pending === undefined, 'phase pending'); current(); dispatching = true;
      try {
        const returned = await options.guard.dispatchOwned(binding!, 'sign_message', capture.message, capture.permit);
        const getPending = (): SigningEnvelope | undefined => pending;
        const currentPending = getPending();
        check(state === 'await_terminal' && currentPending !== undefined && terminal !== undefined && returned.requestId === currentPending.request_id && returned.kind === terminal.kind, 'pending result'); current();
        if (returned.kind === 'signed' && terminal.kind === 'signed') check(Buffer.from(returned.signature).equals(Buffer.from(terminal.signature_base64, 'base64')), 'result bytes');
        if (returned.kind === 'refused' && terminal.kind === 'refused') check(returned.reason === terminal.reason, 'result refusal');
        result = returned; state = 'step_done'; return returned;
      } catch (error) { state = 'poisoned'; throw error; } finally { dispatching = false; }
    },
    stepDone(actual) {
      check(state === 'step_done' && result !== undefined, 'phase pending ack'); check(actual === result, 'result identity ack'); current();
      const frame = { ...header('step_done'), ...fences(binding!), request_id: actual.requestId, terminal_kind: actual.kind } as PublicStepDone;
      pending = undefined; terminal = undefined; result = undefined; capture = undefined; auth = undefined; state = 'ready'; return frame;
    },
    close(frame) { check(state === 'ready', 'phase ack', false); correlated(frame, false); state = 'closed'; return header('closed') as PublicClosed; },
    uncertain() { state = 'poisoned'; }, state: () => state,
  }); return owner;
}
export type OwnedChannelReadFrame = ((privateTerminal?: boolean) => Promise<Uint8Array>) & Readonly<{
  beforePrivateTerminal: () => void; retainedBytes: () => number;
}>;
/** Physical reads may contain adjacent PUBLIC controls. Retain at most one
 * 1024-byte raw tail and feed each selected frame to the unchanged C1 reader.
 * Private terminals cannot share a read with another frame or buffered tail. */
export function createOwnedChannelReadFrame(readChunk: () => Promise<Uint8Array>, bounded: () => void): OwnedChannelReadFrame {
  let pending: Uint8Array = new Uint8Array(), reading = false, poisoned = false;
  function check(condition: unknown, reason: string): asserts condition {
    if (!condition) { poisoned = true; throw Error('FP-005 C2 owned input ' + reason); }
  }
  const beforePrivateTerminal = () => {
    try { bounded(); check(!poisoned && !reading && pending.byteLength === 0, 'private pending tail'); }
    catch (error) { poisoned = true; throw error; }
  };
  const readFrame = async (privateTerminal = false): Promise<Uint8Array> => {
    check(!poisoned && !reading, 'poisoned or overlapping read');
    if (privateTerminal) beforePrivateTerminal();
    reading = true;
    const reader = createChannelFrameReader();
    try {
      for (;;) {
        bounded(); check(!poisoned, 'poisoned');
        if (pending.byteLength === 0) {
          const chunk = await readChunk(); check(!poisoned, 'poisoned');
          check(chunk instanceof Uint8Array && chunk.byteLength > 0 && chunk.byteLength <= 1024, 'eof or raw chunk bound');
          pending = Uint8Array.from(chunk);
        }
        const lf = pending.indexOf(10), length = lf === -1 ? pending.byteLength : lf + 1;
        const frames = reader.push(pending.subarray(0, length));
        pending = pending.slice(length);
        if (frames.length) {
          reader.end();
          check(!privateTerminal || pending.byteLength === 0, 'private trailing tail');
          return frames[0]!;
        }
      }
    } catch (error) { poisoned = true; throw error; }
    finally { reading = false; }
  };
  return Object.freeze(Object.assign(readFrame, { beforePrivateTerminal, retainedBytes: () => pending.byteLength }));
}
/** Inert explicit probe entry. Later runtime implements ONLY one synthetic RAM
 * public-context/session, original bytes/signature64 + deliberate Root mismatch
 * known refusal/no extra signing, then closed/native wait/group absence.
 * No genuine issuer/auth policy, browser, main, NORMAL or lifecycle integration. */
export function runOwnedChannelProbe(browserDependencies = false): void {
  // One explicit synthetic peer. Only the existing private C1 transport owns
  // terminal parsing, and only B1 owns signing IDs and private permits.
  const start = Date.now(), deadline = start + (browserDependencies ? 7200000 : 5500);
  (process.stdin as unknown as { _handle?: { setBlocking: (b: boolean) => void } })._handle?.setBlocking(false);
  (process.stdout as unknown as { _handle?: { setBlocking: (b: boolean) => void } })._handle?.setBlocking(false);
  const raw = Buffer.alloc(1024);
  const pause = () => new Promise<void>(resolve => setTimeout(resolve, 1));
  function bounded() { requireGuard(Date.now() < deadline, 'probe timeout'); }
  async function write(bytes: Uint8Array) {
    for (let offset = 0; offset < bytes.length;) {
      bounded(); try { const n = c2Write(1, bytes, offset, Math.min(1024, bytes.length - offset)); requireGuard(n > 0, 'probe write'); offset += n; }
      catch (error) { if ((error as NodeJS.ErrnoException).code !== 'EAGAIN') throw error; await pause(); }
    }
  }
  const readFrame = createOwnedChannelReadFrame(async () => {
    for (;;) { bounded(); let n: number;
      try { n = c2Read(0, raw, 0, 1024, null); } catch (error) { if ((error as NodeJS.ErrnoException).code !== 'EAGAIN') throw error; await pause(); continue; }
      requireGuard(n > 0, 'probe eof'); return raw.subarray(0, n);
    }
  }, bounded);
  void (async () => {
    const first = decodePublicControl(await readFrame()) as PublicBootstrap;
    requireGuard(first.phase === 'bootstrap', 'probe bootstrap');
    if (browserDependencies) { await runC5RetainedEntry(first, readFrame, write); return; }
    // BEGIN FP005 C2 STREAM CLEANUP DIAGNOSTIC BRANCH. Before capture/signing.
    if (first.instance === 'a1'.repeat(32)) {
      await runOwnedChannelNegativeProbe('stderr_lifetime_tail_over4096', first); return;
    } else if (first.instance === 'a2'.repeat(32)) {
      await runOwnedChannelNegativeProbe('eof_ignored_forced_cleanup', first); return;
    }
    // END FP005 C2 STREAM CLEANUP DIAGNOSTIC BRANCH.
    const refs = source(); let binding: TrustedBinding = { ...refs, origin: first.web_url, navigationGeneration: '1', documentNonce: '44'.repeat(32), walletEpoch: '1', wallet: first.admin };
    const pins: BridgePins = { instance: first.instance, candidateSha256: first.candidate_sha256, elfSha256: first.elf_sha256, genesis: first.genesis, program: first.program, origin: first.web_url, knownWallets: [first.admin, first.buyer] };
    let owner!: PublicControlOwner;
    const transport = createPrivateSignerTransport({ write });
    const guard = createSigningGuard({ pins, getTrustedBinding: () => binding, signer: async (request, payload) => {
      owner.signingRequest(request, payload); const terminal = await transport.signer(request, payload) as ChannelTerminal; owner.knownTerminal(request, terminal); return terminal;
    } });
    owner = createPublicControlOwner({ pins, guard, getTrustedBinding: () => binding, webUrl: first.web_url, apiUrl: first.api_url, rpcUrl: first.rpc_url,
      captureSelectedAuth: async () => { const message = Buffer.from('FP005 C2 public synthetic bytes'); return { challengeId: 'public-challenge-1', capture: { message, permit: guard.issuePermit(refs, 'sign_message', message) } }; } });
    await write(encodePublicControl(owner.bootstrap(first)));
    for (;;) {
      const selected = decodePublicControl(await readFrame());
      if (selected.phase === 'close') { await write(encodePublicControl(owner.close(selected))); break; }
      requireGuard(selected.phase === 'drive_auth', 'probe phase'); await write(encodePublicControl(await owner.driveAuth(selected)));
      const armBytes = await readFrame(); const arm = decodePublicControl(armBytes); requireGuard(arm.phase === 'auth_armed', 'probe arm');
      await write(encodePublicControl(owner.armAuth(arm)));
      const ack = await readFrame(); requireGuard(Buffer.from(ack).equals(Buffer.from(armBytes)) && owner.state() === 'await_terminal', 'probe private arm ack');
      readFrame.beforePrivateTerminal();
      const pending = owner.dispatchArmedAuth();
      while (transport.state() !== 'awaiting') { bounded(); await pause(); }
      // Fixed raw terminal chunks go exclusively to the existing C1 reader.
      while (transport.state() === 'awaiting') { bounded(); let n: number;
        try { n = c2Read(0, raw, 0, 1024, null); } catch (error) { if ((error as NodeJS.ErrnoException).code !== 'EAGAIN') throw error; await pause(); continue; }
        requireGuard(n > 0, 'probe terminal eof'); transport.receive(raw.subarray(0, n));
      }
      await write(encodePublicControl(owner.stepDone(await pending)));
    }
  })().catch(error => { process.stderr.write(String(error).slice(0, 256) + '\n'); process.exitCode = 2; });
}
// END FP005 C2 SOURCE ONLY.

// BEGIN FP005 C4 INDEPENDENT SOURCE CONTROLS.
// Golden data are synthetic literals, independent of checker output. These
// controls are intentionally not run during SOURCE; enforcement must first RED.
const reportFamilyIds = [
  'replay_2026_date_prefix', 'model_clock_ttl_once', 'quote_minshares_range',
  'real_sbf_buy_lifecycle_claim', 'journal_unknown_reload', 'source_fault_pause_restart',
  'direct_ingestion_version', 'indexer_completeness_rebuild', 'accounting_referral_void',
  'map_broken_branches', 'contextual_export_privacy', 'role_operator_intent',
] as const;
const reportControlCases: Array<{ id: string; run: () => Promise<void> }> = [];
function reportControl(id: string, run: () => Promise<void>) { reportControlCases.push({ id, run }); }
const c4GoldenHash = '44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a';
function c4Golden() {
  return {
    schema: 'fp005.cp6.completed/v1', evidence_class: 'simulated', n: 1,
    invocation: { nonce: '11'.repeat(32), mode: 'NORMAL', input_sha256: '22'.repeat(32), start_ms: 1, end_ms: 2 },
    bindings: { candidate_code_digest: 'f87434adc14619fa52a56451912f9a338bc80f7fd0018abd181db40bfc0973d9', elf_digest: '44'.repeat(32), genesis: 'synthetic-genesis',
      profile_digest: '55'.repeat(32), run_id: '1', market_ids: ['aa'.repeat(32), 'bb'.repeat(32)],
      market_runs: [{ run_id: '1', market_id: 'aa'.repeat(32) }, { run_id: '2', market_id: 'bb'.repeat(32) }], cohort_run_ids: ['1', '2'] },
    inventory: [{ id: 'synthetic-input', path: 'research/fp005/acceptance-cases.json', kind: 'input', sha256: c4GoldenHash, length: 2 }],
    artifacts: [{ id: 'synthetic-raw', kind: 'store-json', encoding: 'base64', raw_base64: 'e30=', sha256: c4GoldenHash,
      length: 2, source_owner: 'synthetic-control', run_id: '1', market_id: 'aa'.repeat(32), context_slot: '1', receipt_sha256: null }],
    families: reportFamilyIds.map(id => ({ id, status: 'satisfied', artifact_ids: ['synthetic-raw'] })),
    numeric_rows: [{ id: 'synthetic-numeric', expected_case_id: 'first_gross_10m', expected_class: 'arithmetic_mechanism', expected_input_sha256: '22'.repeat(32), instruction_artifact_id: 'synthetic-raw', receipt_artifact_id: 'synthetic-raw', pre_artifact_ids: ['synthetic-raw'], post_artifact_ids: ['synthetic-raw'] }],
    cleanup: { status: 'closed', processes: ['node', 'browser'].map(id => ({ id, terminal: true, native_waited: true, group_absent: true, receipt_artifact_id: 'synthetic-raw' })), resources: [
      { id: 'vite', owner: 'node', terminal: true, receipt_artifact_id: 'synthetic-raw' },
      { id: 'main', owner: 'root', terminal: true, receipt_artifact_id: 'synthetic-raw' }], index_rebuild: { status: 'equal', snapshot_artifact_id: 'synthetic-raw', rebuild_artifact_id: 'synthetic-raw' }, validator: { terminal: true, native_waited: true, group_absent: true, ledger_removed: true, receipt_artifact_id: 'synthetic-raw' } },
    export: { svg_artifact_id: 'synthetic-raw', position_artifact_id: 'synthetic-raw', consent: true },
    operator_rehearsal: { status: 'pending', n: 0 },
  };
}
function c4Expected(): CompletedBundleExpected {
  return { nonce: '11'.repeat(32), inputSha256: '22'.repeat(32), candidateCodeDigest: 'f87434adc14619fa52a56451912f9a338bc80f7fd0018abd181db40bfc0973d9',
    elfDigest: '44'.repeat(32), genesis: 'synthetic-genesis', profileDigest: '55'.repeat(32),
    runId: '1', marketIds: ['aa'.repeat(32), 'bb'.repeat(32)],
    marketRuns: [{ run_id: '1', market_id: 'aa'.repeat(32) }, { run_id: '2', market_id: 'bb'.repeat(32) }], cohortRunIds: ['1', '2'], familyIds: reportFamilyIds,
    frozenInputs: [{ caseId: 'first_gross_10m', inputSha256: '22'.repeat(32), expectedClass: 'arithmetic_mechanism' }] };
}
function c4Bytes(row: unknown): Uint8Array { return Buffer.from(JSON.stringify(row) + '\n', 'utf8'); }
reportControl('c4-independent-golden-public-structure', async () => {
  const result = await checkCompletedBundle(c4Bytes(c4Golden()), c4Expected());
  assert.equal(result.schema, 'fp005.cp6.checked/v1'); assert.equal(result.familyCount, 12);
  assert.equal(result.localReadyCandidate, false); assert.equal(result.operatorRehearsalStatus, 'pending');
});
for (const field of ['schema', 'evidence_class', 'n', 'invocation', 'bindings', 'inventory', 'artifacts', 'families',
  'numeric_rows', 'cleanup', 'export', 'operator_rehearsal']) reportControl('c4-missing-' + field, async () => {
  const row: Record<string, unknown> = c4Golden(); delete row[field];
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-extra-top-field', async () => {
  await assert.rejects(checkCompletedBundle(c4Bytes({ ...c4Golden(), trusted: true }), c4Expected()));
});
for (const [key, value] of [['nonce', '66'.repeat(32)], ['mode', 'DIAGNOSTIC'], ['input_sha256', '66'.repeat(32)],
  ['start_ms', '03'], ['end_ms', 0], ['end_ms', Number.MAX_SAFE_INTEGER + 1]] as const) reportControl('c4-invocation-' + key + '-' + String(value), async () => {
  const row = c4Golden(); Object.assign(row.invocation, { [key]: value });
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
for (const key of ['candidate_code_digest', 'elf_digest', 'genesis', 'profile_digest', 'run_id', 'market_ids'] as const)
  reportControl('c4-wrong-binding-' + key, async () => {
    const row = c4Golden(); Object.assign(row.bindings, { [key]: key === 'market_ids' ? ['2'] : 'wrong' });
    await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
  });
for (const variant of ['missing', 'duplicate', 'extra', 'unsatisfied', 'dangling'] as const)
  reportControl('c4-family-' + variant, async () => {
    const row = c4Golden();
    if (variant === 'missing') row.families.pop();
    if (variant === 'duplicate') row.families[11] = { ...row.families[0] };
    if (variant === 'extra') row.families.push({ id: 'extra' as typeof reportFamilyIds[number], status: 'satisfied', artifact_ids: ['synthetic-raw'] });
    if (variant === 'unsatisfied') row.families[0].status = 'unsatisfied';
    if (variant === 'dangling') row.families[0].artifact_ids = ['absent'];
    await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
  });
for (const [key, value] of [['encoding', 'hex'], ['raw_base64', 'e31='], ['sha256', '66'.repeat(32)], ['length', 3],
  ['run_id', '2'], ['market_id', '2'], ['context_slot', '01'], ['source_owner', ''], ['receipt_sha256', 'invalid']] as const)
  reportControl('c4-artifact-' + key, async () => {
    const row = c4Golden(); Object.assign(row.artifacts[0], { [key]: value });
    await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
  });
reportControl('c4-valid-foreign-artifact-market', async () => {
  const row = c4Golden(); row.artifacts[0].market_id = 'cc'.repeat(32);
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-duplicate-artifact-id', async () => {
  const row = c4Golden(); row.artifacts.push({ ...row.artifacts[0] });
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-extra-artifact-field', async () => {
  const row = c4Golden(); Object.assign(row.artifacts[0], { signedByReporter: true });
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-receipt-kind-needs-receipt-digest', async () => {
  const row = c4Golden(); row.artifacts[0].kind = 'receipt';
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-raw-http-entity-distinct-from-store-serialization', async () => {
  const row = c4Golden(); row.artifacts[0].kind = 'http-entity-body';
  // Structural MODEL acceptance supplies no native HTTP or finality witness.
  const result = await checkCompletedBundle(c4Bytes(row), c4Expected());
  assert.equal(result.schema, 'fp005.cp6.checked/v1');
  assert.equal(result.localReadyCandidate, false); assert.equal(result.operatorRehearsalStatus, 'pending');
});
reportControl('c4-bundle-crosses-old-eight-mib-bound', async () => {
  const raw = Buffer.concat([c4Bytes(c4Golden()), Buffer.alloc(8 * 1024 * 1024, 32)]);
  assert.equal((await checkCompletedBundle(raw, c4Expected())).schema, 'fp005.cp6.checked/v1');
});
reportControl('c4-bundle-over-sixteen-mib', async () => {
  await assert.rejects(checkCompletedBundle(new Uint8Array(FP005_COMPLETED_BUNDLE_LIMIT + 1), c4Expected()));
});
reportControl('c4-raw-artifact-keeps-eight-mib-bound', async () => {
  const row=c4Golden(); const raw=Buffer.alloc(FP005_PUBLIC_ARTIFACT_LIMIT+1, 1);
  row.artifacts[0].raw_base64=raw.toString('base64'); row.artifacts[0].length=raw.length;
  row.artifacts[0].sha256=await c4Sha(raw); row.artifacts[0].receipt_sha256=row.artifacts[0].sha256;
  await assert.rejects(checkCompletedBundle(c4Bytes(row),c4Expected()));
});
for (const variant of ['unknown-case', 'observed-as-expected', 'dangling', 'wrong-class'] as const)
  reportControl('c4-numeric-' + variant, async () => {
    const row = c4Golden();
    if (variant === 'unknown-case') row.numeric_rows[0].expected_case_id = 'not-frozen';
    if (variant === 'observed-as-expected') Object.assign(row.numeric_rows[0], { expected: { quote: 'observed-quote' } });
    if (variant === 'dangling') row.numeric_rows[0].receipt_artifact_id = 'absent';
    if (variant === 'wrong-class') row.numeric_rows[0].expected_class = 'realized';
    await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
  });
for (const field of ['terminal', 'native_waited', 'group_absent'] as const)
  reportControl('c4-process-unclosed-' + field, async () => {
    const row = c4Golden(); row.cleanup.processes[0][field] = false;
    await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
  });
reportControl('c4-validator-ledger-not-removed', async () => {
  const row = c4Golden(); row.cleanup.validator.ledger_removed = false;
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-independent-rebuild-unequal', async () => {
  const row = c4Golden(); row.cleanup.index_rebuild.status = 'unequal';
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-consent-absent', async () => {
  const row = c4Golden(); row.export.consent = false;
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-operator-not-conflated-with-local-closure', async () => {
  const row = c4Golden(); Object.assign(row.operator_rehearsal, { status: 'complete', n: 0 });
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-stale-handoff-never-falls-back-or-scans', async () => {
  const reads: string[] = [];
  const port: CompletedBundleReadPort = { readBounded: async path => { reads.push(path); return c4Bytes({ schema: 'fp005.cp6.invocation/v1', nonce: 'stale' }); } };
  await assert.rejects(loadCurrentCompletedBundle(port, { ...c4Expected(), bundlePath: '.local/fp005/explicit/genuine-normal.json', bundleSha256: c4GoldenHash, bundleLength: 2 }));
  assert.ok(reads.every(path => path === FP005_CURRENT_INVOCATION_PATH));
});
// C4-SCHEMA independent SOURCE inputs: MODEL only, actual native n=0.
// These controls await separately admitted compiled behavioral RED; the R2
// checker below remains byte-exact during this source preparation.
for (const kind of ['receipt', 'instruction', 'account-before', 'account-after',
  'cleanup-receipt', 'store-json', 'svg', 'http-entity-body'] as const)
  reportControl('c4-schema-c3-kind-' + kind, async () => {
    const row = c4Golden();
    Object.assign(row.artifacts[0], { kind,
      receipt_sha256: kind === 'receipt' || kind === 'cleanup-receipt' ? c4GoldenHash : null });
    const result = await checkCompletedBundle(c4Bytes(row), c4Expected());
    assert.equal(result.bundle.artifacts[0].kind, kind); assert.equal(result.schema, 'fp005.cp6.checked/v1');
    assert.equal(result.localReadyCandidate, false); assert.equal(result.operatorRehearsalStatus, 'pending');
  });
reportControl('c4-schema-unknown-kind-rejected', async () => {
  for (const kind of ['unknown-kind', 'finalized-receipt']) {
    const row = c4Golden();
    // A valid self link isolates the closed kind domain from receipt linkage.
    Object.assign(row.artifacts[0], { kind, receipt_sha256: c4GoldenHash });
    await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
  }
});
reportControl('c4-schema-dangling-valid-receipt-sha-rejected', async () => {
  const row = c4Golden();
  Object.assign(row.artifacts[0], { receipt_sha256: '66'.repeat(32) });
  await assert.rejects(checkCompletedBundle(c4Bytes(row), c4Expected()));
});
reportControl('c4-schema-missing-frozen-case-with-nonempty-rows', async () => {
  const expected = c4Expected();
  const allExpected: CompletedBundleExpected = { ...expected, frozenInputs: [...expected.frozenInputs,
    { caseId: 'second_synthetic_frozen_case', inputSha256: '33'.repeat(32), expectedClass: 'arithmetic_mechanism' }] };
  // One valid observed row cannot cover two independently frozen expectations.
  await assert.rejects(checkCompletedBundle(c4Bytes(c4Golden()), allExpected));
});
reportControl('c4-schema-duplicate-expected-case-with-distinct-row-ids', async () => {
  const row = c4Golden(); const expected = c4Expected();
  row.numeric_rows.push({ ...row.numeric_rows[0], id: 'synthetic-numeric-second-row' });
  const allExpected: CompletedBundleExpected = { ...expected, frozenInputs: [...expected.frozenInputs,
    { caseId: 'second_synthetic_frozen_case', inputSha256: '33'.repeat(32), expectedClass: 'arithmetic_mechanism' }] };
  // Equal row/expectation counts and unique row IDs still repeat one case ID.
  await assert.rejects(checkCompletedBundle(c4Bytes(row), allExpected));
});
reportControl('c4-schema-unicode-inventory-id-with-correct-digest-rejected', async () => {
  const row = c4Golden(); row.inventory[0].id = 'synthetic-é-input';
  // Independently frozen offline: compact UTF8 five literal keys in
  // id,path,kind,sha256,length order, then one LF; no checker-derived digest.
  const frozenDigest = 'a8a261acd091ee1604a733e129f3d7ee1a67c4228ce4ca0c0fafb6653cd3b2f1';
  row.bindings.candidate_code_digest = frozenDigest;
  await assert.rejects(checkCompletedBundle(c4Bytes(row), { ...c4Expected(), candidateCodeDigest: frozenDigest }));
});
async function runPureReport(): Promise<void> {
  let failed = 0;
  for (const control of reportControlCases) {
    try { await control.run(); process.stdout.write('PASS ' + control.id + '\n'); }
    catch (error) { failed++; process.stdout.write('FAIL ' + control.id + ': ' + String(error) + '\n'); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-c4.pure-controls/v1', evidence_class: 'simulated',
    n: reportControlCases.length, failed, actual_normal_n: 0, actual_browser_n: 0, actual_operator_n: 0 }) + '\n');
  if (failed) process.exitCode = 1;
}
// END FP005 C4 INDEPENDENT SOURCE CONTROLS.

// BEGIN FP005 C4 NON_ADMITTED SOURCE SCAFFOLD.
/** Shared C3 closed schema. Runtime validation must reject all unknown keys,
 * unsafe JS integers, duplicate IDs/paths, unresolved refs and noncanonical raw
 * bytes before invoking existing decoders/accounting owners. Types are not proof. */
export type PublicArtifact = Readonly<{
  id: string; kind: string; encoding: 'base64'; raw_base64: string; sha256: string;
  length: number; source_owner: string; run_id: string | null; market_id: string | null;
  context_slot: string; receipt_sha256: string | null;
}>;
export type CompletedInventoryItem = Readonly<{
  id: string; path: string; kind: string; sha256: string; length: number;
}>;
export type CompletedNumericRow = Readonly<{
  id: string; expected_case_id: string; expected_class: 'arithmetic_mechanism' | 'integrated_selected';
  expected_input_sha256: string; instruction_artifact_id: string; receipt_artifact_id: string;
  pre_artifact_ids: readonly string[]; post_artifact_ids: readonly string[];
}>;
export type NativeClosureProjection = Readonly<{
  id: string; terminal: true; native_waited: true; group_absent: true; receipt_artifact_id: string;
}>;
export type CompletedBundle = Readonly<{
  schema: 'fp005.cp6.completed/v1'; evidence_class: 'simulated'; n: 1;
  invocation: Readonly<{ nonce: string; mode: 'NORMAL'; input_sha256: string; start_ms: number; end_ms: number }>;
  bindings: Readonly<{ candidate_code_digest: string; elf_digest: string; genesis: string;
    profile_digest: string; run_id: string; market_ids: readonly string[]; market_runs: readonly Readonly<{run_id:string;market_id:string}>[]; cohort_run_ids:readonly string[] }>;
  inventory: readonly CompletedInventoryItem[];
  artifacts: readonly PublicArtifact[];
  families: readonly Readonly<{ id: string; status: 'satisfied'; artifact_ids: readonly string[] }>[];
  numeric_rows: readonly CompletedNumericRow[];
  cleanup: Readonly<{ status: 'closed'; processes: readonly NativeClosureProjection[];
    resources: readonly Readonly<{ id: 'vite' | 'main'; owner: 'node' | 'root'; terminal: true; receipt_artifact_id: string }>[];
    index_rebuild: Readonly<{ status: 'equal'; snapshot_artifact_id: string; rebuild_artifact_id: string }>;
    validator: Readonly<{ terminal: true; native_waited: true; group_absent: true;
      ledger_removed: true; receipt_artifact_id: string }> }>;
  export: Readonly<{ svg_artifact_id: string; position_artifact_id: string; consent: true }>;
  operator_rehearsal: Readonly<{ status: 'pending'; n: 0 }>;
}>;
export type FrozenExpectedInputPin = Readonly<{
  caseId: string; inputSha256: string; expectedClass: 'arithmetic_mechanism' | 'integrated_selected';
}>;
/** Root supplies expected pins before observations; reporter cannot manufacture
 * its own expectations. Selected historical pair never replaces fresh NORMAL. */
export type CompletedBundleExpected = Readonly<{
  nonce: string; inputSha256: string; candidateCodeDigest: string; elfDigest: string;
  genesis: string; profileDigest: string; runId: string; marketIds: readonly string[];
  marketRuns:readonly Readonly<{run_id:string;market_id:string}>[]; cohortRunIds:readonly string[];
  familyIds: readonly string[]; frozenInputs: readonly FrozenExpectedInputPin[];
}>;
export type CurrentCompletedBundleExpected = CompletedBundleExpected & Readonly<{
  bundlePath: string; bundleSha256: string; bundleLength: number;
}>;
export type CheckedCompletedBundle = Readonly<{
  schema: 'fp005.cp6.checked/v1'; bundle: CompletedBundle; familyCount: 12;
  localReadyCandidate: false; operatorRehearsalStatus: 'pending';
}>;
export const FP005_CURRENT_INVOCATION_PATH = '.local/fp005/cp6-current-invocation.json';
export const FP005_COMPLETED_BUNDLE_LIMIT = 16 * 1024 * 1024;
const FP005_PUBLIC_ARTIFACT_LIMIT = 8 * 1024 * 1024;
const FP005_PUBLIC_REPORT_LIMIT = 8 * 1024 * 1024;
const FP005_LOCAL_REPORT_LIMIT = Math.ceil(FP005_COMPLETED_BUNDLE_LIMIT / 3) * 4 + FP005_PUBLIC_REPORT_LIMIT;
export const FP005_HANDOFF_LIMIT = 8192;
export type CompletedInvocationHandoff = Readonly<{
  schema: 'fp005.cp6.invocation/v1'; nonce: string; mode: 'NORMAL'; path: string;
  sha256: string; length: number; candidate_code_digest: string; elf_digest: string; input_sha256: string;
}>;
/** readBounded must enforce byte cap before allocation/accumulation and refuse
 * symlinks/ambiguous targets. Loader uses only fixed handoff and Root exact path. */
export type CompletedBundleReadPort = Readonly<{
  readBounded: (path: string, maxBytes: number) => Promise<Uint8Array>;
}>;
function c4Require(ok: unknown): asserts ok { if (!ok) throw Error('FP-005 C4 invalid completed structure'); }
function c4Object(value: unknown, keys: readonly string[]): Record<string, any> {
  c4Require(value !== null && typeof value === 'object' && !Array.isArray(value));
  const row = value as Record<string, any>;
  c4Require(Object.keys(row).length === keys.length && keys.every(key => Object.hasOwn(row, key)));
  return row;
}
function c4Text(value: unknown): asserts value is string { c4Require(typeof value === 'string' && value.length > 0 && value.length <= 1024 && !/[\x00-\x1f\x7f]/.test(value)); }
function c4Digest(value: unknown): asserts value is string { c4Require(typeof value === 'string' && /^[0-9a-f]{64}$/.test(value)); }
function c4Integer(value: unknown): asserts value is number { c4Require(Number.isSafeInteger(value) && (value as number) >= 0); }
function c4Decimal(value: unknown): asserts value is string { c4Require(typeof value === 'string' && /^(0|[1-9][0-9]*)$/.test(value) && value.length <= 39); }
function c4Array(value: unknown): asserts value is any[] { c4Require(Array.isArray(value) && value.length > 0); }
function c4Unique(values: readonly string[]): void { c4Require(new Set(values).size === values.length); }
function c4Path(value: unknown): asserts value is string {
  c4Text(value); c4Require(/^[A-Za-z0-9_.\/-]+$/.test(value) && !value.startsWith('/') && value.split('/').every(part => part !== '' && part !== '.' && part !== '..'));
}
// Fixed public inputs to the existing offline model owner; these grant no financial admission.
function c4FixedOfflineModelInput(value: string): boolean {
  return value === 'reports/fp005/arb-assessment.json' || value === 'reports/fp005/public_replay.json';
}
function c4Parse(bytes: Uint8Array, limit: number): unknown {
  c4Require(bytes instanceof Uint8Array && bytes.byteLength > 0 && bytes.byteLength <= limit);
  return JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
}
async function c4Sha(bytes: Uint8Array): Promise<string> {
  const { createHash } = await import('node:crypto'); return createHash('sha256').update(bytes).digest('hex');
}
/** Side-effect-free bytes/Root pins API. Future inventory digest is SHA256 of
 * UTF8 compact JSON array sorted bytewise ASCII path then id, literal object
 * keys id,path,kind,sha256,length and final LF. No volatile docs/reports paths.
 * Raw receipt/state/finality/accounting/decoding and SVG checks are not yet
 * implemented. A JSON projection of cleanup booleans is never native custody. */
export async function checkCompletedBundle(bytes: Uint8Array, expected: CompletedBundleExpected): Promise<CheckedCompletedBundle> {
  const row = c4Object(c4Parse(bytes, FP005_COMPLETED_BUNDLE_LIMIT), ['schema', 'evidence_class', 'n', 'invocation', 'bindings', 'inventory', 'artifacts', 'families', 'numeric_rows', 'cleanup', 'export', 'operator_rehearsal']);
  c4Require(row.schema === 'fp005.cp6.completed/v1' && row.evidence_class === 'simulated' && row.n === 1);
  const invocation = c4Object(row.invocation, ['nonce', 'mode', 'input_sha256', 'start_ms', 'end_ms']);
  c4Digest(invocation.nonce); c4Digest(invocation.input_sha256); c4Integer(invocation.start_ms); c4Integer(invocation.end_ms);
  c4Require(invocation.mode === 'NORMAL' && invocation.nonce === expected.nonce && invocation.input_sha256 === expected.inputSha256 && invocation.end_ms >= invocation.start_ms);
  const binding = c4Object(row.bindings, ['candidate_code_digest', 'elf_digest', 'genesis', 'profile_digest', 'run_id', 'market_ids', 'market_runs', 'cohort_run_ids']);
  for (const [field, pin] of [['candidate_code_digest', expected.candidateCodeDigest], ['elf_digest', expected.elfDigest], ['profile_digest', expected.profileDigest]] as const) { c4Digest(binding[field]); c4Require(binding[field] === pin); }
  c4Text(binding.genesis); c4Decimal(binding.run_id); c4Array(binding.market_ids); binding.market_ids.forEach(c4Digest); c4Unique(binding.market_ids);
  c4Require(expected.runId === '1' && JSON.stringify(expected.cohortRunIds) === '["1","2"]'
    && expected.marketIds.length === 2 && expected.marketRuns.length === 2
    && JSON.stringify(binding.cohort_run_ids) === JSON.stringify(expected.cohortRunIds)
    && JSON.stringify(binding.market_runs) === JSON.stringify(expected.marketRuns));
  expected.marketRuns.forEach((item, index) => { c4Object(item, ['run_id', 'market_id']);
    c4Require(item.run_id === expected.cohortRunIds[index] && item.market_id === expected.marketIds[index]); });
  c4Require(binding.genesis === expected.genesis && binding.run_id === expected.runId && JSON.stringify(binding.market_ids) === JSON.stringify(expected.marketIds));
  c4Array(row.inventory);
  const inventory = row.inventory.map((value: unknown) => {
    const item = c4Object(value, ['id', 'path', 'kind', 'sha256', 'length']); c4Text(item.id); c4Path(item.path); c4Text(item.kind); c4Digest(item.sha256); c4Integer(item.length);
    c4Require(/^[\x20-\x7e]+$/.test(item.id));
    c4Require(c4FixedOfflineModelInput(item.path) || !/^(docs|reports|\.local)(\/|$)/.test(item.path));
    return { id: item.id, path: item.path, kind: item.kind, sha256: item.sha256, length: item.length };
  });
  c4Unique(inventory.map((item: any) => item.id)); c4Unique(inventory.map((item: any) => item.path));
  inventory.sort((a: any, b: any) => a.path < b.path ? -1 : a.path > b.path ? 1 : a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  c4Require(await c4Sha(Buffer.from(JSON.stringify(inventory) + '\n', 'utf8')) === expected.candidateCodeDigest);
  c4Array(row.numeric_rows);
  const arithmeticIds = new Set<string>(row.numeric_rows.filter((item:any) => item.expected_class === 'arithmetic_mechanism')
    .flatMap((item:any) => [item.instruction_artifact_id, item.receipt_artifact_id,
      ...(Array.isArray(item.pre_artifact_ids) ? item.pre_artifact_ids : []), ...(Array.isArray(item.post_artifact_ids) ? item.post_artifact_ids : [])]));
  c4Array(row.artifacts); const artifacts = new Map<string, Record<string, any>>();
  for (const value of row.artifacts) {
    const artifact = c4Object(value, ['id', 'kind', 'encoding', 'raw_base64', 'sha256', 'length', 'source_owner', 'run_id', 'market_id', 'context_slot', 'receipt_sha256']);
    c4Text(artifact.id); c4Text(artifact.source_owner); c4Digest(artifact.sha256); c4Integer(artifact.length);
    c4Decimal(artifact.context_slot);
    if (artifact.run_id === null) { c4Digest(artifact.market_id);
      c4Require(artifact.source_owner === 'existing-LiteSVM-arithmetic-owner' && arithmeticIds.has(artifact.id));
    } else { c4Decimal(artifact.run_id); c4Require(expected.cohortRunIds.includes(artifact.run_id));
      if (artifact.market_id === null) c4Require(['store-json', 'http-entity-body', 'cleanup-receipt', 'svg'].includes(artifact.kind));
      else { c4Digest(artifact.market_id); c4Require(expected.marketRuns.some(item => item.run_id === artifact.run_id && item.market_id === artifact.market_id)); } }
    c4Require(!artifacts.has(artifact.id) && artifact.encoding === 'base64' && typeof artifact.raw_base64 === 'string'
      && artifact.length <= FP005_PUBLIC_ARTIFACT_LIMIT
      && artifact.raw_base64.length <= Math.ceil(FP005_PUBLIC_ARTIFACT_LIMIT / 3) * 4);
    const raw = Buffer.from(artifact.raw_base64, 'base64');
    c4Require(raw.toString('base64') === artifact.raw_base64 && raw.length === artifact.length && await c4Sha(raw) === artifact.sha256);
    if (artifact.receipt_sha256 !== null) c4Digest(artifact.receipt_sha256);
    // Public structure is a model projection. HTTP/finality semantic decoders
    // remain separately admitted; relabelling Store JSON supplies no witness.
    c4Require(['receipt', 'instruction', 'account-before', 'account-after', 'cleanup-receipt', 'store-json', 'svg', 'http-entity-body'].includes(artifact.kind));
    if (artifact.kind === 'receipt' || artifact.kind === 'cleanup-receipt') c4Require(artifact.receipt_sha256 === artifact.sha256);
    artifacts.set(artifact.id, artifact);
  }
  const receiptDigests = new Set([...artifacts.values()]
    .filter(artifact => artifact.kind === 'receipt' || artifact.kind === 'cleanup-receipt')
    .map(artifact => artifact.sha256));
  for (const artifact of artifacts.values())
    if (artifact.receipt_sha256 !== null) c4Require(receiptDigests.has(artifact.receipt_sha256));
  const ref = (id: unknown) => { c4Text(id); c4Require(artifacts.has(id)); };
  const refs = (ids: unknown) => { c4Array(ids); ids.forEach(ref); c4Unique(ids); };
  c4Array(row.families); c4Require(row.families.length === 12 && expected.familyIds.length === 12 && new Set(expected.familyIds).size === 12);
  c4Unique(row.families.map((family: any) => family.id));
  for (const value of row.families) { const family = c4Object(value, ['id', 'status', 'artifact_ids']); c4Require(expected.familyIds.includes(family.id) && reportFamilyIds.includes(family.id) && family.status === 'satisfied'); refs(family.artifact_ids); }
  c4Array(row.numeric_rows); c4Unique(row.numeric_rows.map((item: any) => item.id));
  c4Require(row.numeric_rows.length === expected.frozenInputs.length);
  c4Unique(row.numeric_rows.map((item: any) => item.expected_case_id));
  c4Unique(expected.frozenInputs.map(pin => pin.caseId));
  for (const value of row.numeric_rows) {
    const item = c4Object(value, ['id', 'expected_case_id', 'expected_class', 'expected_input_sha256', 'instruction_artifact_id', 'receipt_artifact_id', 'pre_artifact_ids', 'post_artifact_ids']); c4Text(item.id); c4Digest(item.expected_input_sha256);
    const pin = expected.frozenInputs.find(pin => pin.caseId === item.expected_case_id);
    c4Require(pin && item.expected_class === pin.expectedClass && item.expected_input_sha256 === pin.inputSha256 && ['arithmetic_mechanism', 'integrated_selected'].includes(item.expected_class));
    ref(item.instruction_artifact_id); ref(item.receipt_artifact_id); refs(item.pre_artifact_ids); refs(item.post_artifact_ids);
  }
  const cleanup = c4Object(row.cleanup, ['status', 'processes', 'resources', 'index_rebuild', 'validator']); c4Require(cleanup.status === 'closed'); c4Array(cleanup.processes);
  c4Require(cleanup.processes.length === 2); c4Unique(cleanup.processes.map((item: any) => item.id));
  for (const value of cleanup.processes) { const item = c4Object(value, ['id', 'terminal', 'native_waited', 'group_absent', 'receipt_artifact_id']); c4Require(['node', 'browser'].includes(item.id) && item.terminal === true && item.native_waited === true && item.group_absent === true); ref(item.receipt_artifact_id); }
  c4Array(cleanup.resources); c4Require(cleanup.resources.length === 2); c4Unique(cleanup.resources.map((item: any) => item.id));
  for (const value of cleanup.resources) { const item = c4Object(value, ['id', 'owner', 'terminal', 'receipt_artifact_id']);
    c4Require((item.id === 'vite' && item.owner === 'node' || item.id === 'main' && item.owner === 'root') && item.terminal === true); ref(item.receipt_artifact_id); }
  const rebuild = c4Object(cleanup.index_rebuild, ['status', 'snapshot_artifact_id', 'rebuild_artifact_id']); c4Require(rebuild.status === 'equal'); ref(rebuild.snapshot_artifact_id); ref(rebuild.rebuild_artifact_id);
  const validator = c4Object(cleanup.validator, ['terminal', 'native_waited', 'group_absent', 'ledger_removed', 'receipt_artifact_id']); c4Require(validator.terminal === true && validator.native_waited === true && validator.group_absent === true && validator.ledger_removed === true); ref(validator.receipt_artifact_id);
  const exported = c4Object(row.export, ['svg_artifact_id', 'position_artifact_id', 'consent']); c4Require(exported.consent === true); ref(exported.svg_artifact_id); ref(exported.position_artifact_id);
  const operator = c4Object(row.operator_rehearsal, ['status', 'n']); c4Require(operator.status === 'pending' && operator.n === 0);
  // Neither asserted JSON booleans nor validated hashes create native custody.
  return Object.freeze({ schema: 'fp005.cp6.checked/v1', bundle: row as CompletedBundle, familyCount: 12, localReadyCandidate: false, operatorRehearsalStatus: 'pending' });
}
/** Inert SOURCE loader: never reads even the fixed path until runtime admission.
 * Invalid/stale/partial/non-NORMAL handoff refuses; no scan/latest/history or
 * fallback file. Actual entry invalidates the handoff BEFORE each invocation. */
export async function loadCurrentCompletedBundle(port: CompletedBundleReadPort,
  expected: CurrentCompletedBundleExpected): Promise<CheckedCompletedBundle> {
  c4Path(expected.bundlePath); c4Digest(expected.bundleSha256); c4Integer(expected.bundleLength);
  c4Require(expected.bundlePath.startsWith('.local/fp005/') && expected.bundlePath !== FP005_CURRENT_INVOCATION_PATH && expected.bundleLength > 0 && expected.bundleLength <= FP005_COMPLETED_BUNDLE_LIMIT);
  const handoff = c4Object(c4Parse(await port.readBounded(FP005_CURRENT_INVOCATION_PATH, FP005_HANDOFF_LIMIT), FP005_HANDOFF_LIMIT), ['schema', 'nonce', 'mode', 'path', 'sha256', 'length', 'candidate_code_digest', 'elf_digest', 'input_sha256']);
  c4Require(handoff.schema === 'fp005.cp6.invocation/v1' && handoff.mode === 'NORMAL' && handoff.nonce === expected.nonce && handoff.path === expected.bundlePath && handoff.sha256 === expected.bundleSha256 && handoff.length === expected.bundleLength && handoff.candidate_code_digest === expected.candidateCodeDigest && handoff.elf_digest === expected.elfDigest && handoff.input_sha256 === expected.inputSha256);
  const bytes = await port.readBounded(expected.bundlePath, expected.bundleLength);
  c4Require(bytes instanceof Uint8Array && bytes.length === expected.bundleLength && await c4Sha(bytes) === expected.bundleSha256);
  return checkCompletedBundle(bytes, expected);
}
// END FP005 C4 NON_ADMITTED SOURCE SCAFFOLD.

// BEGIN FP005 C5 SOURCE CONTROLS. Behavioral RED/GREEN NOT_RUN.
const custodyControls: readonly Readonly<{ id: string; run: () => Promise<void> }>[] = (() => {
  const controls: { id: string; run: () => Promise<void> }[] = [];
  const add = (id: string, run: () => Promise<void>) => controls.push({ id, run });
  // Independent mechanism model only. These literals are never native receipts.
  const golden = (): BrowserClosureModel => ({ censusArmedBeforeLaunch: true, censusComplete: true,
    registration: 'native-birth-matched', nodeWaited: true, nodeGroup: 'native-esrch',
    browserWaited: true, browserGroup: 'native-esrch', descendants: 'all-owned-waited-absent',
    serverClose: 'settled', eof: true, residueBytes: 0, pendingSigning: false });
  add('c5-closed-model-never-actual-admission', async () => {
    assert.deepEqual(classifyBrowserClosureModel(golden()), { evidenceClass: 'model', actualN: 0, decision: 'closed' });
  });
  const mutations: readonly [string, Partial<BrowserClosureModel>, 'unknown' | 'open'][] = [
    ['detached-browser-survives-dead-node', { browserGroup: 'present' }, 'open'],
    ['renderer-survives-direct-child-exit', { descendants: 'survivor' }, 'open'],
    ['launch-bind-rejected-before-pid', { registration: 'unregistered' }, 'unknown'],
    ['pid-reuse-or-stale-birth', { registration: 'birth-mismatch' }, 'unknown'],
    ['escaped-or-reparented-descendant', { descendants: 'escaped-or-reparented' }, 'unknown'],
    ['census-not-armed-before-launch', { censusArmedBeforeLaunch: false }, 'unknown'],
    ['one-absent-snapshot-incomplete-census', { censusComplete: false }, 'unknown'],
    ['native-probe-eperm', { browserGroup: 'os-error' }, 'unknown'],
    ['close-rejected', { serverClose: 'rejected' }, 'unknown'],
    ['close-deadline-does-not-cancel-promise', { serverClose: 'deadline' }, 'unknown'],
    ['late-close-promise', { serverClose: 'late' }, 'unknown'],
    ['connection-closed-is-not-browser-wait', { browserWaited: false }, 'unknown'],
    ['signal-or-drop-is-not-node-wait', { nodeWaited: false }, 'unknown'],
    ['stdout-not-eof', { eof: false }, 'unknown'],
    ['pipe-residue', { residueBytes: 1 }, 'unknown'],
    ['pending-signing', { pendingSigning: true }, 'unknown'],
  ];
  for (const [id, patch, decision] of mutations) add('c5-' + id, async () => {
    assert.deepEqual(classifyBrowserClosureModel({ ...golden(), ...patch }), { evidenceClass: 'model', actualN: 0, decision });
  });
  const pins = (): BrowserVitePins => ({ webOrigin: 'http://127.0.0.1:4173', validatorOrigin: 'http://127.0.0.1:8899',
    nativeProfileDigest: 'ab'.repeat(32), config: { schema_version: 1, profile: { rpcUrl: 'http://127.0.0.1:8899/' },
      api_endpoint: 'http://127.0.0.1:8787', native_profile_digest: 'ab'.repeat(32),
      token_account: '11111111111111111111111111111111',
      run_selection: { run_id: '1', match_id: 'synthetic-public-run', source_digest: 'cd'.repeat(32) } } });
  add('c5-existing-vite-inline-no-env-file', async () => {
    const v = sourceBrowserViteBlueprint(pins());
    assert.equal(v.root, process.platform === 'linux' ? (process.cwd().endsWith('/apps/web') ? process.cwd() : resolve(process.cwd(), 'apps/web')) : '~/dev/flashpoint-wt/fp005-devnet-demo-1001/apps/web');
    assert.equal(v.configFile, v.root + '/vite.config.ts'); assert.equal(v.envFile, false);
    assert.deepEqual(v.server, { host: '127.0.0.1', port: 4173, strictPort: true });
    assert.deepEqual(v.environment, [['LANG', 'C'], ['LC_ALL', 'C']]);
    assert.equal(v.publicConfigPath, '/fp005-public-config.json');
    assert.equal(v.publicConfig.native_profile_digest, pins().nativeProfileDigest);
    assert.deepEqual(v.proxyKeys, ['^/$']); assert.equal(v.proxyTarget, 'http://127.0.0.1:8899'); assert.equal(v.proxyWs, false);
  });
  add('c5-selected-non-ata-token-account-survives-public-config', async () => {
    const p = pins();
    const { getAddressDecoder } = await import('@solana/kit');
    const token_account = getAddressDecoder().decode(new Uint8Array(32).fill(77));
    const selected = sourceBrowserViteBlueprint({ ...p, config: { ...p.config, token_account } });
    assert.equal(selected.publicConfig.token_account, token_account);
  });
  add('c5-selected-token-account-refuses-missing-or-invalid-address', async () => {
    const p = pins();
    const { token_account: _missing, ...missing } = p.config;
    assert.throws(() => sourceBrowserViteBlueprint({ ...p, config: missing as BrowserVitePins['config'] }), /config|token/);
    assert.throws(() => sourceBrowserViteBlueprint({ ...p, config: { ...p.config, token_account: 'not-an-address' } }), /config|token/);
  });
  add('c5-post-root-only-native-rpc', async () => { assert.equal(sourceNativeRpcBypass({ method: 'POST', url: '/' }), undefined); });
  for (const [id, method, url] of [['get-app', 'GET', '/'], ['head-app', 'HEAD', '/'], ['asset', 'GET', '/src/main.tsx'],
    ['wrong-rpc-path', 'POST', '/rpc'], ['query-root', 'POST', '/?rpc=1'], ['put-not-rpc', 'PUT', '/']] as const) {
    add('c5-proxy-' + id, async () => { assert.equal(sourceNativeRpcBypass({ method, url }), url); });
  }
  add('c5-wrong-native-config-digest', async () => {
    const p = pins(); await assert.rejects(async () => sourceBrowserViteBlueprint({ ...p, nativeProfileDigest: 'ef'.repeat(32) }), /config|digest/);
  });
  add('c5-web-root-rpc-cannot-be-alternate-path', async () => {
    const p = pins(); await assert.rejects(async () => sourceBrowserViteBlueprint({ ...p, webOrigin: p.webOrigin + '/rpc' }), /origin|root/);
  });
  add('c5-env-file-and-vite-env-fields-cannot-select-config', async () => {
    await assert.rejects(async () => sourceBrowserViteBlueprint({ ...pins(), envFile: true, VITE_API: 'http://127.0.0.1:9' } as unknown as BrowserVitePins), /environment|fields/);
  });
  add('c5-driver-construction-does-not-touch-process-or-ports', async () => {
    let calls = 0; const options = new Proxy({} as BrowserCustodyDriverOptions, { get() { calls++; throw Error('construction touched port'); } });
    const driver = createBrowserCustodyDriver(options);
    assert.equal(calls, 0); assert.equal(driver.state(), 'non_admitted');
    await assert.rejects(driver.launchAndRegister(), /phase|replay/); assert.equal(calls, 0);
  });
  // Synthetic recorded DATA only; these shapes mint no native custody.
  const recordedBirth = (nodeBirth:string,browserBirth:string):CheckedCompletedBundle => {
    const receipt={schema:'fp005.owned-browser-close/v1',node_pid:41,node_pgid:41,node_birth:nodeBirth,
      browser_pid:42,browser_pgid:42,browser_birth:browserBirth,census_nonce:'ab'.repeat(32),
      terminal:true,native_waited:true,group_absent:true,stdout_eof:true,stderr_eof:true,
      residue_bytes:0,vite_closed:true,vite_owner:'node',wait_kind:'captured-child-exit-close',
      subtree_class:'sampled-owned-absent',os_confinement:'UNKNOWN'};
    const raw_base64=Buffer.from(JSON.stringify(receipt)).toString('base64');
    return {schema:'fp005.cp6.checked/v1',bundle:{artifacts:[{id:'close',raw_base64}],
      cleanup:{processes:[{id:'node',receipt_artifact_id:'close'},{id:'browser',receipt_artifact_id:'close'}],
        resources:[{id:'vite',receipt_artifact_id:'close'}]}}} as unknown as CheckedCompletedBundle;
  };
  const boot='01234567-89ab-cdef-0123-456789abcdef';
  const birthFrame=(birth:string):PublicControlFrame=>({schema:'fp005-public-control/v1',phase:'child_registered',
    instance:'11'.repeat(32),root_nonce:'22'.repeat(32),context_sha256:'33'.repeat(32),census_nonce:'44'.repeat(32),
    child_kind:'browser',pid:'42',pgid:'42',birth_identity:birth}) as PublicControlFrame;
  for(const [id,birth] of [['darwin','42:100:20'],['linux',`linux:42:${boot}:123`]] as const)
    add('c5-live-typed-birth-'+id,async()=>{
      const frame=birthFrame(birth);assert.deepEqual(decodePublicControl(encodePublicControl(frame)),frame);
    });
  for(const [id,birth] of [
    ['pid-mismatch',`linux:43:${boot}:123`],['missing-boot','linux:42::123'],
    ['noncanonical-boot',`linux:42:${boot.toUpperCase()}:123`],['zero-ticks',`linux:42:${boot}:0`],
    ['overflow-ticks',`linux:42:${boot}:18446744073709551616`],['darwin-pid-mismatch','43:100:20'],
    ['darwin-empty-field','42::20'],
  ] as const) add('c5-live-typed-birth-refuses-'+id,async()=>{
    await assert.rejects(async()=>encodePublicControl(birthFrame(birth)),/birth/);
  });
  add('c5-recorded-darwin-birth-retained',async()=>{
    requireRecordedBrowserCustody(recordedBirth('41:100:20','42:100:21'));
  });
  add('c5-recorded-linux-typed-birth',async()=>{
    requireRecordedBrowserCustody(recordedBirth(`linux:41:${boot}:123`,`linux:42:${boot}:124`));
  });
  for(const [id,nodeBirth,browserBirth] of [
    ['pid-mismatch',`linux:43:${boot}:123`,`linux:42:${boot}:124`],
    ['missing-boot','linux:41::123',`linux:42:${boot}:124`],
    ['noncanonical-boot',`linux:41:${boot.toUpperCase()}:123`,`linux:42:${boot}:124`],
    ['zero-ticks',`linux:41:${boot}:0`,`linux:42:${boot}:124`],
    ['overflow-ticks',`linux:41:${boot}:18446744073709551616`,`linux:42:${boot}:124`],
    ['mixed-dialects','41:100:20',`linux:42:${boot}:124`],
    ['different-boots',`linux:41:${boot}:123`,'linux:42:11234567-89ab-cdef-0123-456789abcdef:124'],
  ] as const) add('c5-recorded-birth-refuses-'+id,async()=>{
    await assert.rejects(async()=>requireRecordedBrowserCustody(recordedBirth(nodeBirth,browserBirth)),/custody/);
  });
  add('c5-public-pid-or-closed-model-cannot-create-recorded-custody', async () => {
    await assert.rejects(async () => requireRecordedBrowserCustody({ pid: 123, closed: true, model: golden() } as unknown as CheckedCompletedBundle), /NON_ADMITTED|custody/);
  });
  return Object.freeze(controls);
})();
export async function runPureCustodyControls(): Promise<void> {
  let failed = 0;
  for (const c of custodyControls) {
    try { await c.run(); process.stdout.write('PASS ' + c.id + '\n'); }
    catch (error) { failed++; process.stdout.write('FAIL ' + c.id + ': ' + String(error) + '\n'); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-c5.pure-controls/v1', evidence_class: 'model',
    actual_n: 0, baseline: 'SOURCE_ONLY_NON_ADMITTED', n: custodyControls.length, failed, runtime: 'NOT_RUN' }) + '\n');
  if (failed) process.exitCode = 1;
}
// END FP005 C5 SOURCE CONTROLS.

// BEGIN FP005 C5 NON_ADMITTED SOURCE PORTS.
import type { ChildProcess } from 'node:child_process';
import type { BrowserServer, Browser, BrowserContext, Page, Response } from 'playwright-core';
import type { ViteDevServer } from 'vite';
/** Pure adversarial model input ONLY. Caller booleans/PIDs cannot manufacture
 * Root custody, process ownership, child_registered, or report completion. */
export type BrowserClosureModel = Readonly<{
  censusArmedBeforeLaunch: boolean; censusComplete: boolean;
  registration: 'native-birth-matched' | 'unregistered' | 'birth-mismatch';
  nodeWaited: boolean; nodeGroup: 'native-esrch' | 'present' | 'os-error';
  browserWaited: boolean; browserGroup: 'native-esrch' | 'present' | 'os-error';
  descendants: 'all-owned-waited-absent' | 'survivor' | 'escaped-or-reparented';
  serverClose: 'settled' | 'rejected' | 'deadline' | 'late';
  eof: boolean; residueBytes: number; pendingSigning: boolean;
}>;
export type BrowserClosureModelAssessment = Readonly<{ evidenceClass: 'model'; actualN: 0; decision: 'closed' | 'unknown' | 'open' }>;
function c5NonAdmitted(): never { throw Error('FP-005 C5 NON_ADMITTED: behavioral RED and separate actual custody admission required'); }
export function classifyBrowserClosureModel(model: BrowserClosureModel): BrowserClosureModelAssessment {
  const unknown = Object.freeze({ evidenceClass: 'model', actualN: 0, decision: 'unknown' } as const);
  const fields = ['censusArmedBeforeLaunch', 'censusComplete', 'registration', 'nodeWaited', 'nodeGroup',
    'browserWaited', 'browserGroup', 'descendants', 'serverClose', 'eof', 'residueBytes', 'pendingSigning'];
  if (model === null || typeof model !== 'object' || Array.isArray(model)) return unknown;
  const prototype = Object.getPrototypeOf(model);
  if (prototype !== Object.prototype && prototype !== null) return unknown;
  const descriptors = Object.getOwnPropertyDescriptors(model);
  const keys = Reflect.ownKeys(descriptors);
  if (keys.length !== fields.length || keys.some(key => typeof key !== 'string' || !fields.includes(key))) return unknown;
  const values: Record<string, unknown> = {};
  for (const field of fields) {
    const descriptor = descriptors[field];
    if (!descriptor || !('value' in descriptor) || !descriptor.enumerable) return unknown;
    values[field] = descriptor.value;
  }
  if (['censusArmedBeforeLaunch', 'censusComplete', 'nodeWaited', 'browserWaited', 'eof', 'pendingSigning']
    .some(field => typeof values[field] !== 'boolean') || typeof values.residueBytes !== 'number'
    || !Number.isSafeInteger(values.residueBytes) || values.residueBytes < 0
    || !['native-birth-matched', 'unregistered', 'birth-mismatch'].includes(values.registration as string)
    || !['native-esrch', 'present', 'os-error'].includes(values.nodeGroup as string)
    || !['native-esrch', 'present', 'os-error'].includes(values.browserGroup as string)
    || !['all-owned-waited-absent', 'survivor', 'escaped-or-reparented'].includes(values.descendants as string)
    || !['settled', 'rejected', 'deadline', 'late'].includes(values.serverClose as string)) return unknown;
  if (!values.censusArmedBeforeLaunch || !values.censusComplete || values.registration !== 'native-birth-matched'
    || !values.nodeWaited || !values.browserWaited || values.nodeGroup === 'os-error' || values.browserGroup === 'os-error'
    || values.descendants === 'escaped-or-reparented' || values.serverClose !== 'settled' || !values.eof
    || values.residueBytes !== 0 || values.pendingSigning) return unknown;
  const decision = values.nodeGroup === 'present' || values.browserGroup === 'present' || values.descendants === 'survivor'
    ? 'open' : 'closed';
  return Object.freeze({ evidenceClass: 'model', actualN: 0, decision });
}
/** These source declarations extend the SAME C2 control codec in a future RED
 * round. Existing parser/phase/13-field signing bodies are unchanged here.
 * PID is a public proposal, never permission to signal or proof of ancestry.
 * Root chooses census nonce before launch; it is not a C1 signing request ID. */
export type BeforeBrowserLaunchAck = PublicControlHeader & Readonly<{ phase: 'census_armed'; census_nonce: string }>;
export type BrowserChildRegistrationProposal = PublicControlHeader & Readonly<{
  phase: 'register_child'; census_nonce: string; child_kind: 'browser'; pid: string;
}>;
export type RootChildRegisteredAck = PublicControlHeader & Readonly<{
  phase: 'child_registered'; census_nonce: string; child_kind: 'browser'; pid: string;
  pgid: string; birth_identity: string;
}>;
export type BrowserVitePins = Readonly<{
  webOrigin: string; validatorOrigin: string; nativeProfileDigest: string;
  config: Readonly<{ schema_version: 1; profile: unknown; api_endpoint: string;
    native_profile_digest: string; token_account: string;
    run_selection: Readonly<{ run_id: string; match_id: string; source_digest: string }> }>;
}>;
/** Describes existing Vite inline configuration only; creates no listener.
 * Future createServer uses explicit root/configFile/envFile:false, own minimal
 * environment, same configureServer RAM public-config middleware and native
 * '^/$' proxy. It starts before keeper/profile admission. No VITE_* or .env
 * read, standalone server/proxy, fetch override or private configuration owner.
 * SDK localhostRpc requires literal web ROOT, shared by keeper and browser. */
export type BrowserViteBlueprint = Readonly<{
  root: string; configFile: string; envFile: false;
  environment: readonly (readonly [string, string])[];
  server: Readonly<{ host: '127.0.0.1'; port: 4173; strictPort: true }>;
  publicConfigPath: '/fp005-public-config.json'; publicConfig: BrowserVitePins['config'];
  proxyKeys: readonly ['^/$']; proxyTarget: string; proxyWs: false;
}>;
export function sourceBrowserViteBlueprint(pins: BrowserVitePins): BrowserViteBlueprint {
  // Public data description only; neither profile shape creates SDK admission.
  const fields = (value: unknown, names: readonly string[]): Record<string, unknown> => {
    if (value === null || typeof value !== 'object' || Array.isArray(value)) throw Error('C5 config fields refused');
    const prototype = Object.getPrototypeOf(value);
    if (prototype !== Object.prototype && prototype !== null) throw Error('C5 config fields refused');
    const descriptors = Object.getOwnPropertyDescriptors(value);
    const keys = Reflect.ownKeys(descriptors);
    if (keys.length !== names.length || keys.some(key => typeof key !== 'string' || !names.includes(key))) throw Error('C5 config fields refused');
    return Object.fromEntries(names.map(name => {
      const descriptor = descriptors[name];
      if (!descriptor || !('value' in descriptor) || !descriptor.enumerable) throw Error('C5 config fields refused');
      return [name, descriptor.value];
    }));
  };
  const origin = (value: unknown): string => {
    if (typeof value !== 'string' || !/^https?:\/\/(?:127\.0\.0\.1|\[::1\])(?::[1-9][0-9]{0,4})?$/.test(value)) throw Error('C5 literal root origin refused');
    const url = new URL(value);
    if (url.origin !== value || url.pathname !== '/' || url.username || url.password || url.search || url.hash) throw Error('C5 literal root origin refused');
    return value;
  };
  const digest = (value: unknown): string => {
    if (typeof value !== 'string' || !/^[a-f0-9]{64}$/.test(value)) throw Error('C5 config digest refused');
    return value;
  };
  const selected = fields(pins, ['webOrigin', 'validatorOrigin', 'nativeProfileDigest', 'config']);
  const webOrigin = origin(selected.webOrigin), validatorOrigin = origin(selected.validatorOrigin);
  if (webOrigin !== 'http://127.0.0.1:4173') throw Error('C5 web root origin refused');
  const config = fields(selected.config, ['schema_version', 'profile', 'api_endpoint', 'native_profile_digest', 'token_account', 'run_selection']);
  if (config.schema_version !== 1 || digest(config.native_profile_digest) !== digest(selected.nativeProfileDigest)) throw Error('C5 native config digest refused');
  if (typeof config.token_account !== 'string' || !addressSyntax.test(config.token_account)) throw Error('C5 token account refused');
  origin(config.api_endpoint);
  const selection = fields(config.run_selection, ['run_id', 'match_id', 'source_digest']);
  if (typeof selection.run_id !== 'string' || !/^[1-9][0-9]{0,19}$/.test(selection.run_id)
    || BigInt(selection.run_id) > 18446744073709551615n || typeof selection.match_id !== 'string'
    || !/^[a-z0-9-]{1,80}$/.test(selection.match_id)) throw Error('C5 public config selection fields refused');
  digest(selection.source_digest);
  const profileFields = ['schemaVersion', 'rpcUrl', 'expectedGenesisHash', 'programAddress', 'configAddress', 'mintAddress',
    'elfSha256', 'elfByteLength', 'abiSha256', 'roles', 'treasuryDestination', 'referralVault', 'upgradeAuthority'];
  const profileKeys = selected.config && config.profile !== null && typeof config.profile === 'object'
    ? Reflect.ownKeys(config.profile) : [];
  const profile = fields(config.profile, profileKeys.length === 1 ? ['rpcUrl'] : profileFields);
  if (profile.rpcUrl !== validatorOrigin + '/') throw Error('C5 profile RPC must match selected native endpoint');
  if (profileKeys.length !== 1) {
    for (const field of profileFields) {
      if (field === 'roles') continue;
      const value = profile[field];
      if (field === 'elfByteLength') {
        if (typeof value !== 'number' || !Number.isSafeInteger(value) || value <= 0) throw Error('C5 public profile fields refused');
      } else if (field === 'schemaVersion') {
        if (value !== 1) throw Error('C5 public profile fields refused');
      } else if (field === 'upgradeAuthority' && value === null) {
        continue;
      } else if (typeof value !== 'string') throw Error('C5 public profile fields refused');
    }
    const roles = fields(profile.roles, ['admin', 'creatorAuthority', 'resolverAuthority', 'pauserAuthority']);
    if (Object.values(roles).some(value => typeof value !== 'string')) throw Error('C5 public profile role fields refused');
    profile.roles = Object.freeze(roles);
  }
  const publicConfig = Object.freeze({ ...config, profile: Object.freeze(profile), run_selection: Object.freeze(selection) }) as BrowserVitePins['config'];
  const root = resolve(decodeURIComponent(new URL('../../', import.meta.url).pathname));
  return Object.freeze({ root, configFile: root + '/vite.config.ts', envFile: false,
    environment: Object.freeze([Object.freeze(['LANG', 'C'] as const), Object.freeze(['LC_ALL', 'C'] as const)]),
    server: Object.freeze({ host: '127.0.0.1', port: 4173, strictPort: true } as const),
    publicConfigPath: '/fp005-public-config.json', publicConfig,
    proxyKeys: Object.freeze(['^/$'] as const), proxyTarget: validatorOrigin, proxyWs: false });
}
/** Future inline native Vite proxy bypass: exact POST '/' -> undefined, other
 * routes return req.url. Context '^/$' must match before this function is used.
 * GET '/' reaches genuine /src/main.tsx; no alternate /rpc money transport. */
export function sourceNativeRpcBypass(request: Readonly<{ method: string; url: string }>): string | undefined {
  return request.method === 'POST' && request.url === '/' ? undefined : request.url;
}
export type BrowserCustodyState = 'non_admitted' | 'starting_vite' | 'vite_ready' | 'arming_census' | 'census_armed' | 'launching' | 'registered' | 'connecting' | 'connected' | 'closing' | 'closed' | 'unknown';
export type PublicBrowserExecutablePin = Readonly<{ path: string; sha256: string; length: number }>;

export type PublicBrowserControl = PublicControlHeader & Readonly<{
  phase: 'configure_browser' | 'vite_ready' | 'census_armed' | 'register_child' | 'child_registered' | 'browser_ready' | 'confirm_browser_ready' | 'browser_health' | 'browser_healthy' | 'close_browser' | 'browser_closed' | 'select_wallet' | 'wallet_selected' | 'open_market' | 'open_buy_market' | 'reload_browser' | 'document_ready' | 'drive_action' | 'transaction_ready' | 'transaction_armed' | 'transaction_done' | 'transaction_journal' | 'transaction_journal_armed' | 'sdk_prepare' | 'sdk_prepared' | 'resume_journal' | 'journal_resumed' | 'export_share_svg' | 'svg_exported' | 'capture_visual' | 'visual_captured' | 'observation_begin' | 'observation_begin_ack' | 'observation_chunk' | 'observation_ack' | 'observation_end' | 'observation_done';
  public_pins_base64?: string; browser_pin_base64?: string; config_sha256?: string; census_nonce?: string;
  wallet?: string; navigation_generation?: string; document_nonce?: string; wallet_epoch?: string;
  market_id?: string; action_nonce?: string; action_kind?: 'buy' | 'claim' | 'lifecycle'; parameters_base64?: string;
  sdk_nonce?: string; input_sha256?: string; input_base64?: string; output_base64?: string;
  observation_nonce?: string; journal_id?: string; card_label?: string; market_address?: string; artifact_kind?: string; artifact_length?: string; artifact_sha256?: string;
  chunk_count?: string; chunk_index?: string; chunk_sha256?: string; chunk_base64?: string;
  packet_sha256?: string; packet_base64?: string; journal_base64?: string; request_id?: string; terminal_kind?: 'signed' | 'refused';
  child_kind?: 'browser'; pid?: string; pgid?: string; birth_identity?: string; wait_kind?: 'captured-child-exit-close';
}>;
function c5WireKeys(phase: string): readonly string[] | undefined {
  switch (phase) {
    case 'resume_journal': return ['census_nonce', 'pid', 'observation_nonce', 'journal_id'];
    case 'journal_resumed': return ['census_nonce', 'pid', 'observation_nonce', 'journal_id', ...c2FenceKeys];
    case 'export_share_svg': case 'svg_exported': return ['census_nonce', 'pid', 'observation_nonce', 'card_label', 'market_address', 'market_id'];
    case 'capture_visual': case 'visual_captured': return ['census_nonce', 'pid', 'observation_nonce', 'market_id', 'market_address', 'wallet'];
    case 'observation_begin': case 'observation_begin_ack': case 'observation_end': case 'observation_done': return ['census_nonce', 'pid', 'observation_nonce', 'artifact_kind', 'artifact_length', 'artifact_sha256', 'chunk_count'];
    case 'observation_chunk': return ['census_nonce', 'pid', 'observation_nonce', 'artifact_kind', 'chunk_index', 'chunk_sha256', 'chunk_base64'];
    case 'observation_ack': return ['census_nonce', 'pid', 'observation_nonce', 'artifact_kind', 'chunk_index', 'chunk_sha256'];
    case 'sdk_prepare': return ['census_nonce', 'pid', 'sdk_nonce', 'input_base64'];
    case 'sdk_prepared': return ['census_nonce', 'pid', 'sdk_nonce', 'input_sha256', 'output_base64'];
    case 'select_wallet': return ['census_nonce', 'pid', 'wallet'];
    case 'wallet_selected': case 'document_ready': return ['census_nonce', 'pid', ...c2FenceKeys];
    case 'open_market': case 'open_buy_market': return ['census_nonce', 'pid', 'market_id'];
    case 'reload_browser': return ['census_nonce', 'pid'];
    case 'drive_action': return ['census_nonce', 'pid', 'action_nonce', 'action_kind', 'parameters_base64'];
    case 'transaction_ready': case 'transaction_armed': return ['census_nonce', 'pid', 'action_nonce', ...c2FenceKeys, 'packet_sha256', 'packet_base64', 'journal_base64'];
    case 'transaction_journal': case 'transaction_journal_armed': return ['census_nonce', 'pid', 'action_nonce', 'request_id', 'journal_base64'];
    case 'transaction_done': return ['census_nonce', 'pid', 'action_nonce', 'request_id', 'terminal_kind'];
    case 'configure_browser': return ['public_pins_base64', 'browser_pin_base64'];
    case 'vite_ready': return ['config_sha256'];
    case 'census_armed': return ['census_nonce'];
    case 'register_child': return ['census_nonce', 'child_kind', 'pid'];
    case 'child_registered': return ['census_nonce', 'child_kind', 'pid', 'pgid', 'birth_identity'];
    case 'browser_ready': case 'confirm_browser_ready': case 'browser_health': case 'browser_healthy': case 'close_browser': return ['census_nonce', 'pid'];
    case 'browser_closed': return ['census_nonce', 'pid', 'wait_kind'];
    default: return undefined;
  }
}

export type BrowserCustodyDriverOptions = Readonly<{
  control: PublicControlOwner; pins: BrowserVitePins; browserExecutable: PublicBrowserExecutablePin;
  /** Same C2 exchange, armed before launch. Neither ack DTO alone grants custody. */
  armNativeCensus: () => Promise<BeforeBrowserLaunchAck>;
  registerActualChild: (child: ChildProcess, frame: BrowserChildRegistrationProposal) => Promise<RootChildRegisteredAck>;
}>;
export type BrowserCustodyDriver = Readonly<{
  beforeLaunch: () => Promise<void>; launchAndRegister: () => Promise<void>;
  connectSelectedBrowser: () => Promise<Browser>; startSelectedVite: () => Promise<ViteDevServer>;
  closeOwnedBrowserAndVite: () => Promise<void>; state: () => BrowserCustodyState;
  abandonOwnedBrowserAndVite: () => Promise<void>;
  capturedBinding: () => BindingSource;
}>;
/** Future implementation holds actual BrowserServer, Browser, ViteDevServer
 * references privately inside this SAME B3 driver. launchServer(host loopback,
 * port0, measured timeout) -> captured server.process() -> Root native ancestry/
 * birth/getpgid/census -> exact child_registered -> connect server.wsEndpoint().
 * Detached browser PGID differs from C2 Node; Node-group absence is insufficient.
 * Failure before launchServer resolves/registration, escaped children, PID reuse
 * or incomplete census remain UNKNOWN. Root native probes establish custody;
 * a structural reference/fake callback/public PID can never do so.
 * Same captured server.close/kill, bounded drain and native wait/subtree proof.
 * Promise.race does not cancel close; 30s internal close is not a 2s receipt.
 * Construction/import starts nothing and touches no supplied port. */
/** Replacement body for the existing C5 driver. Runtime references stay private.
 * A successful registration ACK is correlation only, never a capability.
 * This driver closes captured dependencies; Root separately proves native custody.
 */
export function createBrowserCustodyDriver(options: BrowserCustodyDriverOptions): BrowserCustodyDriver {
  let phase: BrowserCustodyState = 'non_admitted';
  let server: BrowserServer | undefined, browser: Browser | undefined;
  let context: BrowserContext | undefined, page: Page | undefined;
  let vite: ViteDevServer | undefined, child: ChildProcess | undefined;
  let before: BeforeBrowserLaunchAck | undefined;
  let wait: Promise<void> | undefined, waited = false, exitSeen = false;
  let expectedClose = false, blueprint: BrowserViteBlueprint | undefined;
  const unknown = (error: unknown): never => {
    phase = 'unknown';
    try { options.control.uncertain('unknown'); } catch { /* preserve original */ }
    throw error;
  };
  function enter(expected: BrowserCustodyState, next: BrowserCustodyState) {
    if (phase !== expected) throw Error('C5 phase/replay/competing writer refused');
    phase = next;
  }
  async function bounded<T>(operation: Promise<T>, ms: number): Promise<T> {
    // Timeout never clears references or cancels an operation. Late resolution
    // cannot restore state or issue a closed receipt.
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => { phase = 'unknown'; reject(Error('C5 deadline UNKNOWN')); }, ms);
      operation.then(value => { clearTimeout(timer); if (phase === 'unknown') reject(Error('C5 late UNKNOWN')); else resolve(value); },
        error => { clearTimeout(timer); reject(error); });
    });
  }
  async function pinExecutable() {
    const pin = options.browserExecutable;
    const installed = process.platform === 'linux' ? {
      path: '/opt/flashpoint/playwright-1.63.0-linux-x64-r2/browsers/chromium_headless_shell-1243/chrome-headless-shell-linux64/chrome-headless-shell',
      sha256: 'ded93a9c9a53a1ae040f08124badcca95c938e9d5015ff340c3b5538c41bf39e', length: 197422408,
    } : process.platform === 'darwin' ? {
      path: '~/dev/flashpoint-wt/fp003-web-plan-1001/.local/fp003/browsers/chromium_headless_shell-1243/chrome-headless-shell-mac-arm64/chrome-headless-shell',
      sha256: 'a0bfe7b4da4787b66058477d696cd1d09065d25f06a548947722b9af77ee8282', length: 169253248,
    } : undefined;
    if (!pin || !installed || pin.path !== installed.path
      || pin.sha256 !== installed.sha256 || !Number.isSafeInteger(pin.length) || pin.length !== installed.length)
      throw Error('C5 public installed Chromium pin refused');
    const { open, realpath } = await import('node:fs/promises');
    const { createHash } = await import('node:crypto');
    if (await realpath(pin.path) !== pin.path) throw Error('C5 Chromium canonical path refused');
    const handle = await open(pin.path, 'r');
    try {
      const stat = await handle.stat();
      if (!stat.isFile() || stat.size !== pin.length) throw Error('C5 Chromium size refused');
      const hash = createHash('sha256'), bytes = Buffer.alloc(65536);
      let total = 0;
      for (;;) { const { bytesRead } = await handle.read(bytes, 0, bytes.length, null); if (!bytesRead) break;
        total += bytesRead; if (total > pin.length) throw Error('C5 Chromium changed'); hash.update(bytes.subarray(0, bytesRead)); }
      const after = await handle.stat();
      if (total !== pin.length || hash.digest('hex') !== pin.sha256 || after.ino !== stat.ino || after.size !== stat.size || after.mtimeMs !== stat.mtimeMs)
        throw Error('C5 Chromium pin changed');
    } finally { await handle.close(); }
    return pin.path;
  }
  return Object.freeze({
    state: () => phase,
    capturedBinding: () => {
      if (phase !== 'connected' || !browser?.isConnected() || !context || !page || page.isClosed() || !vite?.httpServer?.listening) throw Error('C5 actual refs unavailable');
      return Object.freeze({ browser, context, page, mainFrame: page.mainFrame() });
    },
    startSelectedVite: async () => {
      enter('non_admitted', 'starting_vite');
      try {
        blueprint = sourceBrowserViteBlueprint(options.pins);
        // SDK remains the sole full public-profile and selected-run schema owner.
        const { admitLocalRehearsalProfile, DemoStartRequestSchema } = await import('@flashpoint/client');
        const profile = admitLocalRehearsalProfile(blueprint.publicConfig.profile);
        DemoStartRequestSchema.pick({ run_id: true, match_id: true, source_digest: true }).parse(blueprint.publicConfig.run_selection);
        if (profile.rpcUrl !== options.pins.validatorOrigin + '/' || blueprint.publicConfig.run_selection.run_id !== '1')
          throw Error('C5 selected native profile/origin refused');
        const { createServer } = await import('vite');
        vite = await createServer({ root: blueprint.root, configFile: blueprint.configFile, envFile: false, logLevel: 'warn',
          server: { ...blueprint.server, proxy: { '^/$': { target: blueprint.proxyTarget, ws: false,
            bypass: req => sourceNativeRpcBypass({ method: req.method ?? '', url: req.url ?? '' }) } } },
          plugins: [{ name: 'fp005-owned-public-config', configureServer: actual => {
            actual.middlewares.use((req, res, next) => {
              if (req.method !== 'GET' || req.url !== '/fp005-public-config.json') { next(); return; }
              res.setHeader('content-type', 'application/json'); res.setHeader('cache-control', 'no-store');
              res.end(JSON.stringify(blueprint!.publicConfig));
            });
          } }] });
        const ownedVite = vite;
        await bounded(ownedVite.listen(), 2000);
        if (!ownedVite.httpServer?.listening || !ownedVite.ws) throw Error('C5 actual Vite/proxy unavailable');
        ownedVite.httpServer.on('close', () => { if (!expectedClose) phase = 'unknown'; });
        ownedVite.httpServer.on('error', () => { phase = 'unknown'; });
        phase = 'vite_ready'; return ownedVite;
      } catch (error) { return unknown(error); }
    },
    beforeLaunch: async () => {
      enter('vite_ready', 'arming_census');
      try {
        before = await bounded(options.armNativeCensus(), 2000);
        if (before.phase !== 'census_armed' || !/^[a-f0-9]{64}$/.test(before.census_nonce)) throw Error('C5 census ACK refused');
        phase = 'census_armed';
      } catch (error) { unknown(error); }
    },
    launchAndRegister: async () => {
      enter('census_armed', 'launching');
      try {
        const executablePath = await pinExecutable();
        const { chromium } = await import('playwright-core');
        // Linux Node was spawned by the SAME native owner with env_clear and
        // its pinned public directories. Never inherit the rest of process.env.
        let browserEnvironment: Record<string,string> = { LANG: 'C', LC_ALL: 'C' };
        if (process.platform === 'linux') {
          const { realpath, lstat } = await import('node:fs/promises');
          const home=process.env.HOME, temporary=process.env.TMPDIR;
          if (!home || !temporary || !home.endsWith('/public-home') || !temporary.endsWith('/public-tmp')
            || home.slice(0,-12) !== temporary.slice(0,-11) || !home.startsWith('/')
            || await realpath(home) !== home || await realpath(temporary) !== temporary
            || !(await lstat(home)).isDirectory() || !(await lstat(temporary)).isDirectory()
            || process.env.PATH !== '/usr/bin:/bin:/usr/sbin:/sbin' || process.env.TZ !== 'UTC')
            throw Error('C5 retained public actor environment refused');
          browserEnvironment={ HOME:home, TMPDIR:temporary, PATH:'/usr/bin:/bin:/usr/sbin:/sbin', LANG:'C', LC_ALL:'C', TZ:'UTC' };
        }
        server = await chromium.launchServer({ executablePath, host: '127.0.0.1', port: 0, timeout: 2000, headless: true,
          env: browserEnvironment });
        // Capture immediately; install physical Child exit/close listeners before
        // first fallible PID/Root-registration check. Root cannot waitpid this grandchild.
        const ownedServer = server; child = server.process();
        const ownedChild = child;
        wait = new Promise<void>((resolve, reject) => {
          ownedChild.once('exit', () => { exitSeen = true; if (!expectedClose) phase = 'unknown'; });
          ownedChild.once('close', () => { if (!exitSeen) { phase = 'unknown'; reject(Error('C5 close without exit')); return; }
            waited = true; resolve(); });
          ownedChild.once('error', error => { phase = 'unknown'; reject(error); });
        });
        void wait.catch(() => { phase = 'unknown'; });
        if (!ownedChild.pid || ownedChild.exitCode !== null || ownedChild.signalCode !== null || !before)
          throw Error('C5 live captured Child refused');
        const ack = await bounded(options.registerActualChild(ownedChild, { schema: 'fp005-public-control/v1',
          phase: 'register_child', instance: before.instance, root_nonce: before.root_nonce, context_sha256: before.context_sha256,
          census_nonce: before.census_nonce, child_kind: 'browser', pid: String(ownedChild.pid) }), 2000);
        if (ack.phase !== 'child_registered' || ack.pid !== String(ownedChild.pid) || ack.census_nonce !== before.census_nonce
          || ack.instance !== before.instance || ack.root_nonce !== before.root_nonce || ack.context_sha256 !== before.context_sha256
          || !/^[1-9][0-9]*$/.test(ack.pgid) || !ack.birth_identity || ownedServer !== server || phase !== 'launching')
          throw Error('C5 Root registration mismatch');
        phase = 'registered';
      } catch (error) { unknown(error); }
    },
    connectSelectedBrowser: async () => {
      enter('registered', 'connecting');
      try {
        const { chromium } = await import('playwright-core');
        const ownedServer = server!;
        browser = await chromium.connect(ownedServer.wsEndpoint(), { timeout: 2000 });
        const ownedBrowser = browser;
        context = await ownedBrowser.newContext({ serviceWorkers: 'block' });
        page = await context.newPage();
        await page.goto(options.pins.webOrigin + '/', { waitUntil: 'domcontentloaded', timeout: 2000 });
        if (page.url() !== options.pins.webOrigin + '/') throw Error('C5 selected document origin refused');
        browser.on('disconnected', () => { if (!expectedClose) phase = 'unknown'; });
        if (phase !== 'connecting' || !ownedBrowser.isConnected() || page.isClosed()) throw Error('C5 connected references refused');
        phase = 'connected'; return ownedBrowser;
      } catch (error) { return unknown(error); }
    },
    closeOwnedBrowserAndVite: async () => {
      // Unknown permits best-effort cleanup but cannot become a successful terminal.
      const wasUnknown = phase === 'unknown';
      if (!wasUnknown) { if (options.control.state() !== 'ready') throw Error('C5 pending control cannot close'); enter('connected', 'closing'); }
      expectedClose = true;
      const ownedServer = server, ownedVite = vite;
      try {
        await bounded((async () => {
          if (page) await page.close();
          if (context) await context.close();
          if (browser) await browser.close();
          if (ownedServer) await ownedServer.close();
          if (wait) await wait;
          if (ownedVite) await ownedVite.close();
        })(), 2000);
        if (wasUnknown || !waited || !exitSeen || !child || !ownedServer || !ownedVite || ownedVite.httpServer?.listening)
          throw Error('C5 terminal/wait UNKNOWN');
        server = undefined; browser = undefined; context = undefined; page = undefined; vite = undefined; child = undefined;
        phase = 'closed';
      } catch (error) { unknown(error); }
    },
    // FP-080: a refused run ends its channel. closeOwnedBrowserAndVite refuses
    // while a control is pending, and the open browser and Vite then kept Node
    // alive until the Root's own deadline. UNKNOWN comes first, so this can
    // never become a closed receipt; the browser is killed rather than closed
    // page by page, since a stuck page is the usual reason for the refusal.
    abandonOwnedBrowserAndVite: async () => {
      if (phase === 'closed') return;
      phase = 'unknown'; expectedClose = true;
      try { options.control.uncertain('unknown'); } catch { /* preserve the original refusal */ }
      const ownedServer = server, ownedVite = vite;
      await Promise.allSettled([ownedServer ? bounded(ownedServer.kill(), 2000) : undefined,
        ownedVite ? bounded(ownedVite.close(), 2000) : undefined]);
    },
  });
}

/** Install a wallet-standard realm on the actual captured Page. Browser payloads
 * are DATA; the Node callback binds actual Playwright source refs and nonce. */
async function installRetainedPageWallet(options: Readonly<{
  selected: BrowserSelectedRoot; pins: BridgePins; apiOrigin: string;
  getTrustedBinding: () => TrustedBinding; commitBinding: (change: Partial<TrustedBinding>) => void;
  guard: SigningGuard; channel: PrivateSignerTransport;
  awaitRootAuthResult: (capture: AuthCapturePermit) => Promise<SigningResult>;
  captureTransaction: (source: BindingSource, packet: Uint8Array, permit: SigningPermit) => Promise<SigningResult>;
  transactionDone: (actual: SigningResult) => Promise<void>;
  uncertain: () => void;
  expectedClose: () => boolean;
  captureStage?: BrowserWalletAdapterOptions['captureStage'];
}>): Promise<Readonly<{ adapter: BrowserWalletAdapter; accounts: readonly BrowserPublicAccount[] }>> {
  const page = options.selected.page as Page, context = options.selected.context as BrowserContext;
  const { getBase58Encoder } = await import('@solana/kit');
  const { randomBytes } = await import('node:crypto');
  const accounts: readonly BrowserPublicAccount[] = Object.freeze(options.pins.knownWallets.map(address => Object.freeze({
    address, publicKey: Uint8Array.from(getBase58Encoder().encode(address)),
    chains: Object.freeze(['solana:' + options.pins.genesis]) as IdentifierArray,
    features: Object.freeze(['solana:signMessage', 'solana:signTransaction']) as IdentifierArray,
  })));
  const native = () => ({ context, page, frame: page.mainFrame() });
  const captureOwner = createAuthCaptureOwner({ pins: options.pins, apiOrigin: options.apiOrigin,
    getTrustedBinding: options.getTrustedBinding, guard: options.guard, now: () => BigInt(Math.floor(Date.now() / 1000)) });
  let adapter!: BrowserWalletAdapter;
  const refusal = () => { if (options.expectedClose()) return; options.uncertain(); adapter?.cancel('unknown-terminal'); };
  adapter = createBrowserWalletAdapter({ selected: options.selected, pins: options.pins, apiOrigin: options.apiOrigin,
    getTrustedBinding: options.getTrustedBinding, guard: options.guard, captureOwner, accounts,
    packetCodec: createBrowserLegacyPacketCodec(), channel: options.channel,
    awaitRootAuthResult: options.awaitRootAuthResult,
    captureTransaction: options.captureTransaction, transactionDone: options.transactionDone,
    captureStage: options.captureStage,
    newDocumentNonce: () => randomBytes(32).toString('hex'),
    commitDocumentNonce: documentNonce => options.commitBinding({ documentNonce }),
    commitWallet: account => { const current = options.getTrustedBinding();
      options.commitBinding({ wallet: account.address, walletEpoch: (BigInt(current.walletEpoch) + 1n).toString() }); },
    invalidateNodeRealm: () => { const current = options.getTrustedBinding();
      options.commitBinding({ navigationGeneration: (BigInt(current.navigationGeneration) + 1n).toString(), documentNonce: randomBytes(32).toString('hex') }); },
    installCurrentRealm: async (_source, nonce) => {
      const current = options.getTrustedBinding();
      await page.evaluate(({ nonce, wallet, accounts, chain }) => {
        type A = { address: string; publicKey: number[] };
        type Control = { update: (nonce: string, wallet: string) => void };
        const global = globalThis as typeof globalThis & {
          fp005RetainedWallet?: (request: unknown) => Promise<{ signature?: number[]; signedMessage?: number[]; signedTransaction?: number[] }>;
          fp005RetainedWalletControl?: Control;
        };
        if (!global.fp005RetainedWallet) throw Error('Actual retained bridge unavailable');
        if (global.fp005RetainedWalletControl) { global.fp005RetainedWalletControl.update(nonce, wallet); return; }
        const selectedAccounts = accounts.map((a: A) => Object.freeze({ address: a.address, publicKey: Uint8Array.from(a.publicKey),
          chains: Object.freeze([chain]), features: Object.freeze(['solana:signMessage', 'solana:signTransaction']) }));
        let documentNonce = nonce, account = selectedAccounts.find(a => a.address === wallet)!;
        let connected = true;
        const listeners = new Set<(properties: { accounts: readonly typeof account[] }) => void>();
        const invoke = async (op: string, input?: { account?: typeof account; message?: Uint8Array; transaction?: Uint8Array; chain?: string }) => {
          if (!account || input?.account && input.account !== account) throw Error('Current realm account refused');
          return global.fp005RetainedWallet!({ op, nonce: documentNonce, wallet: account.address,
            ...(input?.message ? { payload: Array.from(input.message) } : input?.transaction ? { payload: Array.from(input.transaction), chain: input.chain } : {}) });
        };
        const walletObject = Object.freeze({ version: '1.0.0', name: 'Flashpoint local RAM wallet',
          icon: 'data:image/svg+xml;base64,PHN2Zy8+', chains: Object.freeze([chain]),
          get accounts() { return connected ? Object.freeze([account]) : Object.freeze([]); },
          features: Object.freeze({
            'standard:connect': Object.freeze({ version: '1.0.0', connect: async () => {
              await invoke('connect'); connected = true; return { accounts: walletObject.accounts }; } }),
            'standard:disconnect': Object.freeze({ version: '1.0.0', disconnect: async () => { await invoke('disconnect'); connected = false; } }),
            'standard:events': Object.freeze({ version: '1.0.0', on: (_event: string, callback: (properties: { accounts: readonly typeof account[] }) => void) => {
              listeners.add(callback); return () => listeners.delete(callback); } }),
            'solana:signMessage': Object.freeze({ version: '1.0.0', signMessage: async (...inputs: readonly { account: typeof account; message: Uint8Array }[]) => {
              if (inputs.length !== 1) throw Error('One message required'); const output = await invoke('sign_message', inputs[0]);
              return [{ signedMessage: Uint8Array.from(output.signedMessage!), signature: Uint8Array.from(output.signature!), signatureType: 'ed25519' }]; } }),
            'solana:signTransaction': Object.freeze({ version: '1.0.0', supportedTransactionVersions: Object.freeze(['legacy']),
              signTransaction: async (...inputs: readonly { account: typeof account; transaction: Uint8Array; chain: string }[]) => {
                if (inputs.length !== 1) throw Error('One transaction required'); const output = await invoke('sign_transaction', inputs[0]);
                return [{ signedTransaction: Uint8Array.from(output.signedTransaction!) }]; } }),
          }),
        });
        const registrations = new WeakSet<object>();
        const register = (api: { register: (...wallets: unknown[]) => unknown }) => {
          if (!registrations.has(api)) { registrations.add(api); api.register(walletObject); }
        };
        addEventListener('wallet-standard:app-ready', event => register((event as CustomEvent).detail));
        dispatchEvent(new CustomEvent('wallet-standard:register-wallet', { detail: register }));
        global.fp005RetainedWalletControl = Object.freeze({ update: (nextNonce: string, nextWallet: string) => {
          const next = selectedAccounts.find(a => a.address === nextWallet); if (!next) throw Error('Known account required');
          documentNonce = nextNonce; account = next;
          for (const listener of listeners) listener({ accounts: Object.freeze([account]) });
        } });
      }, { nonce, wallet: current.wallet, accounts: accounts.map(a => ({ address: a.address, publicKey: Array.from(a.publicKey) })), chain: 'solana:' + options.pins.genesis });
    },
  });
  await page.exposeBinding('fp005RetainedWallet', async (source, input: unknown) => {
    requireGuard(source.context === context && source.page === page && source.frame === page.mainFrame(), 'Actual retained Page callback source');
    requireGuard(input !== null && typeof input === 'object' && !Array.isArray(input), 'Realm closed callback');
    const value = input as Record<string, unknown>, current = options.getTrustedBinding();
    const keys = value.op === 'sign_transaction' ? ['op', 'nonce', 'wallet', 'payload', 'chain'] : value.op === 'sign_message' ? ['op', 'nonce', 'wallet', 'payload'] : ['op', 'nonce', 'wallet'];
    requireGuard(Object.keys(value).length === keys.length && keys.every(key => Object.hasOwn(value, key))
      && value.nonce === current.documentNonce && value.wallet === current.wallet, 'Realm current nonce/account');
    const account = accounts.find(a => a.address === current.wallet); requireGuard(account !== undefined, 'Known actual account');
    if (value.op === 'connect') { await adapter.wallet().features['standard:connect'].connect(); return {}; }
    if (value.op === 'disconnect') { await adapter.wallet().features['standard:disconnect'].disconnect(); return {}; }
    requireGuard(value.op === 'sign_message' || value.op === 'sign_transaction', 'Finite wallet callback');
    const maximum = value.op === 'sign_message' ? 4096 : 1232;
    requireGuard(Array.isArray(value.payload) && value.payload.length > 0 && value.payload.length <= maximum
      && value.payload.every(v => Number.isInteger(v) && v >= 0 && v <= 255), 'Realm original bytes');
    const payload = Uint8Array.from(value.payload);
    if (value.op === 'sign_message') { const [output] = await adapter.signMessage(native(), { account, message: payload });
      return { signedMessage: Array.from(output!.signedMessage), signature: Array.from(output!.signature) }; }
    requireGuard(value.chain === 'solana:' + options.pins.genesis, 'Realm selected chain');
    const [output] = await adapter.signTransaction(native(), { account, chain: value.chain as `solana:${string}`, transaction: payload });
    return { signedTransaction: Array.from(output!.signedTransaction) };
  });
  const observed = new WeakSet<object>();
  page.on('request', request => {
    if (request.url() !== options.apiOrigin + '/v1/auth/challenge' || request.method() !== 'POST') return;
    try { adapter.observeChallengeRequest(request); observed.add(request); } catch { refusal(); }
  });
  page.on('response', response => {
    if (!observed.has(response.request())) return;
    void adapter.observeChallengeResponse(response).catch(refusal);
  });
  page.on('framenavigated', frame => { if (frame === page.mainFrame()) adapter.invalidate('navigation'); });
  page.on('close', refusal); page.on('crash', refusal);
  await adapter.installRealm(native());
  return Object.freeze({ adapter, accounts });
}

/** A fault forwards one captured send to the actual native endpoint, then drops
 * only its response. It never constructs success, reads credentials or retries. */
async function installActualLostSendResponse(page: Page, selectedRpc: string): Promise<() => number> {
  let forwarded = 0;
  const handler: (route: import('playwright-core').Route) => Promise<void> = async route => {
    const request = route.request();
    if (request.method() !== 'POST') { await route.continue(); return; }
    const bytes = request.postDataBuffer();
    requireGuard(bytes !== null && bytes.byteLength <= 16384, 'Bounded native RPC request');
    const value = JSON.parse(bytes.toString('utf8')) as { method?: unknown };
    if (value.method !== 'sendTransaction') { await route.continue(); return; }
    requireGuard(forwarded === 0, 'Lost-response fault permits exactly one send'); forwarded++;
    // FP-080: a closed class of the one forwarded send, so a refused receipt wait
    // shows whether the transaction left the page (no send-* tag: it never did).
    // No body, signature or error text is kept.
    const sendTag = (tag: string) => { try { process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=send-' + tag + '\n'); } catch { /* diagnostic only */ } };
    sendTag('requested');
    let response: import('playwright-core').APIResponse;
    try { response = await route.fetch({ maxRedirects: 0, maxRetries: 0, timeout: 2000 }); }
    catch (error) { sendTag(error instanceof Error && error.name === 'TimeoutError' ? 'fetch-timeout' : 'fetch-error'); throw error; }
    let sent = 'response-other';
    try {
      const json: unknown = response.status() === 200 ? await response.json() : null;
      if (json !== null && typeof json === 'object') sent = 'result' in json ? 'result' : 'error' in json ? 'rpc-error' : sent;
    } catch { /* closed class only */ }
    sendTag(sent);
    await route.abort('failed');
    await page.unroute(selectedRpc, handler);
  };
  await page.route(selectedRpc, handler);
  return () => forwarded;
}

async function captureRetainedJournalRows(page: Page): Promise<unknown[]> {
  return page.evaluate(async () => {
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open('flashpoint-journal', 1);
      request.onupgradeneeded = () => { request.transaction?.abort(); reject(Error('Existing journal required')); };
      request.onblocked = () => reject(Error('Journal blocked'));
      request.onerror = () => reject(Error('Journal unavailable'));
      request.onsuccess = () => resolve(request.result);
    });
    try {
      if (!db.objectStoreNames.contains('operations')) throw Error('Journal schema unavailable');
      return await new Promise<unknown[]>((resolve, reject) => {
        const tx = db.transaction('operations', 'readonly'), output: unknown[] = [];
        let bytes = 0, completed = false;
        tx.onabort = () => reject(Error('Journal readonly abort')); tx.onerror = () => reject(Error('Journal readonly failure'));
        tx.oncomplete = () => { if (!completed) reject(Error('Journal incomplete')); else resolve(output); };
        const request = tx.objectStore('operations').openCursor();
        request.onerror = () => { tx.abort(); };
        request.onsuccess = () => {
          const cursor = request.result; if (!cursor) { completed = true; return; }
          const row = cursor.value as unknown, encoded = JSON.stringify(row);
          bytes += encoded.length;
          if (output.length >= 512 || encoded.length > 16384 || bytes > 1048576) { tx.abort(); return; }
          output.push(row); cursor.continue();
        };
      });
    } finally { db.close(); }
  });
}

/** Independent actual readonly IndexedDB observation on the held selected Page.
 * No session, cookie, authorization/header or unrelated storage is read. */
async function captureRetainedReservedJournal(page: Page, packet: Uint8Array, current: () => TrustedBinding, genesis: string): Promise<string> {
  const before = Object.freeze({ ...current() }), { getTransactionDecoder } = await import('@solana/kit');
  const message = getTransactionDecoder().decode(packet).messageBytes, messageDigest = c2Digest(new Uint8Array(message));
  const rows = await captureRetainedJournalRows(page);
  requireGuard(bindingFields.every(key => current()[key] === before[key]), 'Actual journal current references/fences');
  const { validateJournalRecord } = await import('@flashpoint/client');
  const selected = rows.map(validateJournalRecord).filter(record => record.state === 'reserved' && record.progress === 'reserved'
    && record.payer === before.wallet && record.genesisHash === genesis && record.messageSha256 === messageDigest);
  requireGuard(selected.length === 1, 'Exactly one actual reserved journal');
  const record = selected[0]!;
  requireGuard(record.revision === 0 && record.packet === null && record.packetSha256 === null, 'Actual reserved record has no signed packet');
  const projection = { id: record.id, scope: record.scope, review_fingerprint: record.reviewFingerprint,
    payer: record.payer, genesis: record.genesisHash, message_digest: record.messageSha256,
    revision: record.revision, state: record.state, progress: record.progress, packet: record.packet, packet_digest: record.packetSha256 };
  const raw = Buffer.from(JSON.stringify(Object.fromEntries(Object.entries(projection).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0))), 'utf8');
  requireGuard(raw.byteLength <= 2048 && bindingFields.every(key => current()[key] === before[key]), 'Actual journal finite current observation');
  return raw.toString('base64');
}

/** Buy-only UI scheduling after navigation. Root still validates every native money fact. */
export async function waitForRetainedBuyMarketReadiness(page: Page, webUrl: string, marketId: string, timeout = 120_000): Promise<void> {
  requireGuard(Number.isFinite(timeout) && timeout > 0 && timeout <= 120_000 && hex64.test(marketId), 'Finite selected buy UI readiness');
  const selectedUrl = new URL('/markets/' + marketId, webUrl).href;
  const end = performance.now() + timeout;
  const remaining = () => {
    const left = Math.floor(end - performance.now());
    requireGuard(left > 0, 'Finite selected buy UI readiness');
    return left;
  };
  requireGuard(page.url() === selectedUrl, 'Selected buy market route');
  await waitForRetainedMarketReadiness(page, remaining());
  const selectedHeading = page.locator('article.market-question[aria-current="true"] > h1#question-' + marketId);
  await selectedHeading.waitFor({ state: 'visible', timeout: remaining() });
  const panel = page.getByRole('region', { name: 'Purchase', exact: true });
  const status = panel.locator('.trade-market-status[aria-label="Purchase market status"][data-state="open"]');
  const action = panel.getByRole('button', { name: copy.tradeEnterAmount, exact: true });
  await status.waitFor({ state: 'attached', timeout: remaining() });
  await action.waitFor({ state: 'visible', timeout: remaining() });
  requireGuard(page.url() === selectedUrl && await selectedHeading.count() === 1
    && await status.textContent({ timeout: remaining() }) === 'Open'
    && (await action.textContent({ timeout: remaining() }))?.trim() === copy.tradeEnterAmount, 'Selected buy market UI');
}

/** Fixed C5 navigation breadcrumbs. No route, wallet, DOM or exception text. */
export function retainedSelectNodeTag(stage: string): string | null {
  switch (stage) {
    case 'buy-begin': case 'goto': case 'realm-install': case 'connect':
    case 'readiness': case 'document-ready':
      return 'FP005_NORMAL_SELECT_NODE STAGE=' + stage;
    default: return null;
  }
}
/** FP-080: one no-progress deadline for a Node wait that the Root cannot see
 * into. `stage()` marks progress and restarts the window; `hold()` pauses it
 * while Node waits for a Root ACK, which the Root bounds itself. On expiry
 * `run()` rejects with the fixed guard reason first, then `onExpire` runs once
 * (closed tags, cancellation). The abandoned work keeps running unobserved:
 * its later rejection is swallowed and `hold()` refuses after expiry, so it can
 * write no further frame. `stage(windowMs)` gives the next stretch its own
 * window (a wait with a long Playwright bound of its own); `stage()` returns to
 * the default. */
export function createStageDeadline(ms: number, reason: string, onExpire: () => void) {
  let timer: ReturnType<typeof setTimeout> | undefined, expired = false, finished = false, held = 0, window = ms;
  let refuse!: (error: Error) => void;
  const refused = new Promise<never>((_resolve, reject) => { refuse = reject; });
  void refused.catch(() => { /* observed through run() only */ });
  const disarm = () => { if (timer !== undefined) clearTimeout(timer); timer = undefined; };
  const arm = () => {
    disarm();
    if (finished || expired || held > 0) return;
    timer = setTimeout(() => {
      timer = undefined; expired = true;
      try { requireGuard(false, reason); } catch (error) { refuse(error as Error); }
      try { onExpire(); } catch { /* diagnostic and cancellation only */ }
    }, window);
  };
  return Object.freeze({
    stage: (windowMs?: number) => { window = windowMs ?? ms; arm(); },
    hold: async <T>(work: () => Promise<T>): Promise<T> => {
      requireGuard(!expired, reason);
      held++; disarm();
      try { return await work(); } finally { held--; arm(); }
    },
    run: async <T>(work: Promise<T>): Promise<T> => {
      void work.catch(() => { /* an abandoned wait may still settle late */ });
      arm();
      try { return await Promise.race([work, refused]); } finally { finished = true; disarm(); }
    },
    expired: () => expired,
  });
}

/** UI readiness only; native source, lifetime and signing admission remain separate. */
export async function waitForRetainedMarketReadiness(page: Page, timeout = 120_000): Promise<void> {
  requireGuard(Number.isFinite(timeout) && timeout > 0 && timeout <= 120_000, 'Finite market UI readiness');
  const end = performance.now() + timeout;
  const remaining = () => Math.max(1, Math.floor(end - performance.now()));
  const panel = page.getByRole('region', { name: 'Purchase', exact: true });
  // App replaces its provisional Outcome N labels with verified display labels.
  // The ticket heading is now Buy <selected>, so it is not a readiness signal.
  await panel.getByRole('radio', { name: /^(?!Outcome [1-9][0-9]*$).+$/ })
    .first().waitFor({ state: 'visible', timeout: remaining() });
}

/** C5's signed-in session UI is independent of a market's public display. */
export async function waitRetainedAuthSessionUi(page: Page, wallet: string,
  roles: Readonly<{ admin: string; buyer: string }>, timeout = 120_000): Promise<void> {
  requireGuard(roles.admin.length > 0 && roles.buyer.length > 0 && roles.admin !== roles.buyer
    && (wallet === roles.admin || wallet === roles.buyer), 'Known retained auth role');
  requireGuard(Number.isFinite(timeout) && timeout > 0 && timeout <= 120_000, 'Finite auth UI readiness');
  const end = performance.now() + timeout;
  const remaining = () => Math.max(1, Math.floor(end - performance.now()));
  await page.getByRole('button', { name: 'Sign out', exact: true }).waitFor({ state: 'visible', timeout: Math.min(2000, remaining()) });
  if (wallet === roles.buyer && /^\/markets\/[a-f0-9]{64}$/.test(new URL(page.url()).pathname)) {
    await waitForRetainedMarketReadiness(page, remaining());
    const status = page.getByRole('region', { name: 'Purchase', exact: true }).getByLabel('Purchase market status');
    await status.waitFor({ state: 'attached', timeout: remaining() });
    if (await status.getAttribute('data-state', { timeout: remaining() }) === 'closed') {
      // Root creates Claim Original only after this auth ACK. Await the current
      // public Claim read here; post-Claim SVG auth instead observes settled.
      await page.getByRole('button', { name: copy.claimPosition, exact: true })
        .or(page.getByText(copy.positionClaimed, { exact: true })).first()
        .waitFor({ state: 'visible', timeout: remaining() });
    }
  }
}

// CDP delivers pause metadata to this observer. Only the finite in-Page
// classifier result is emitted; raw description, stack, DOM, request and wallet
// data are never inspected or logged here.
const closedBuyQuoteExceptions = Object.freeze({
  'Demo API refused': 'quote-exception-bundle-refused',
  'Demo API outcome unknown': 'quote-exception-bundle-unknown',
  'Purchase is unverified': 'quote-exception-unverified',
  'Market context changed': 'quote-exception-market-changed',
  'Wallet or source changed': 'quote-exception-wallet-source',
  'Native chain unavailable: wallet or version changed': 'quote-exception-wallet-version',
  'Native chain unavailable: public preparation slot age': 'quote-exception-slot-age',
  'Native chain unavailable: public preparation purchase parameters': 'quote-exception-preparation',
  'Native chain unavailable: source and native bank changed': 'quote-exception-bank',
  'Native chain unavailable: same-bank native Clock': 'quote-exception-clock',
  'Native chain unavailable: missing joint account': 'quote-exception-account',
  'Native chain unavailable: joint bank context': 'quote-exception-bank',
  'Native chain unavailable: purchase admission': 'quote-exception-admission',
  'Native chain unavailable: purchase source or epoch changed': 'quote-exception-source',
  'Native chain unavailable: selected native source pins': 'quote-exception-source',
  'RPC transport aborted': 'quote-exception-rpc-transport',
  'RPC transport failed': 'quote-exception-rpc-transport',
  'RPC response too large': 'quote-exception-rpc-response',
  'RPC malformed response': 'quote-exception-rpc-response',
  'RPC simulation error': 'quote-exception-rpc-simulation',
  'Failed or incomplete simulation': 'quote-exception-simulation',
  'Missing or duplicate Bought event': 'quote-exception-event',
  'Bought input mismatch': 'quote-exception-event',
  'Post-state mismatch': 'quote-exception-poststate',
  'Position post-state mismatch': 'quote-exception-poststate',
  'Review invalidated': 'quote-exception-review',
  'Review changed': 'quote-exception-review',
  'Review admission changed': 'quote-exception-review',
  'Mandatory debits changed; new review required': 'quote-exception-debits',
  'Quote context mismatch': 'quote-exception-context',
  'Quote display mismatch': 'quote-exception-context',
} as const);
const closedBuyQuoteTags = new Set<string>([...Object.values(closedBuyQuoteExceptions),
  'quote-exception-unknown', 'quote-diagnostic-armed', 'quote-diagnostic-unavailable']);
const closedBuyQuoteClassifier = `function() {
  try {
    if (this === null || typeof this !== 'object') return 'unknown';
    const field = Object.getOwnPropertyDescriptor(this, 'message');
    if (!field || !Object.hasOwn(field, 'value') || typeof field.value !== 'string') return 'unknown';
    const known = ${JSON.stringify(closedBuyQuoteExceptions)};
    return Object.hasOwn(known, field.value) ? known[field.value] : 'unknown';
  } catch { return 'unknown'; }
}`;

/** Optional C5-only observer. Every debugger pause is resumed, even when the
 * exception is unknown or the diagnostic read fails. It does not change buy admission. */
export async function startClosedBuyQuoteDiagnostic(page: Page, enabled: boolean,
  emit: (tag: string) => void): Promise<Readonly<{ stop: () => Promise<void> }>> {
  const idle = { stop: async () => {} };
  if (!enabled) return idle;
  const report = (tag: string) => { if (closedBuyQuoteTags.has(tag)) { try { emit(tag); } catch { /* diagnostic only */ } } };
  const bounded = async <T>(work: Promise<T>): Promise<T> => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try { return await Promise.race([work, new Promise<T>((_, reject) => {
      timer = setTimeout(() => reject(Error('Closed diagnostic timeout')), 500);
    })]); } finally { if (timer !== undefined) clearTimeout(timer); }
  };
  let session: Awaited<ReturnType<BrowserContext['newCDPSession']>> | undefined;
  let opening: ReturnType<BrowserContext['newCDPSession']> | undefined;
  try {
    opening = page.context().newCDPSession(page);
    session = await bounded(opening);
    await bounded(session.send('Debugger.enable'));
  } catch {
    report('quote-diagnostic-unavailable');
    if (session) { try { await bounded(session.detach()); } catch { /* diagnostic only */ } }
    else if (opening) void opening.then(late => late.detach()).catch(() => { /* late diagnostic only */ });
    return idle;
  }
  const activeSession = session;
  if (!activeSession) return idle;
  let stopping = false, terminal = false, detached = false, unknown = 0, pending = Promise.resolve();
  let closing: Promise<void> | undefined;
  let paused: (event: unknown) => void;
  const detach = async () => {
    if (detached) return;
    if (closing) return closing;
    const operation = (async () => {
      try { await bounded(activeSession.send('Debugger.setPauseOnExceptions', { state: 'none' })); }
      catch { /* diagnostic only */ }
      // A timed-out setPauseOnExceptions may still have armed a pause remotely.
      try { await bounded(activeSession.send('Debugger.resume')); } catch { /* not paused or detached */ }
      try {
        await bounded(activeSession.detach());
        detached = true;
        activeSession.off('Debugger.paused', paused);
      } catch { /* Keep the listener for a later pause and retry on stop. */ }
    })();
    closing = operation;
    try { await operation; } finally { if (closing === operation) closing = undefined; }
  };
  paused = (event: unknown) => {
    pending = pending.then(async () => {
      try {
        const row = event as { reason?: unknown; data?: { objectId?: unknown } };
        if (!stopping && !terminal && (row?.reason === 'exception' || row?.reason === 'promiseRejection')) {
          let tag = 'unknown';
          if (typeof row.data?.objectId === 'string') {
            try {
              const result = await bounded(activeSession.send('Runtime.callFunctionOn', {
                objectId: row.data.objectId, functionDeclaration: closedBuyQuoteClassifier,
                returnByValue: true, silent: true, awaitPromise: false,
              }));
              const value = result?.result?.value;
              if (typeof value === 'string' && closedBuyQuoteTags.has(value)) tag = value;
            } catch { /* unknown; resume below */ }
          }
          if (tag !== 'unknown') { terminal = true; report(tag); }
          else if (++unknown >= 32) { terminal = true; report('quote-exception-unknown'); }
        }
      } finally {
        try { await bounded(activeSession.send('Debugger.resume')); } catch { /* detached or already resumed */ }
        if (terminal || stopping) await detach();
      }
    }).catch(() => { /* diagnostic only; resume is attempted above */ });
  };
  activeSession.on('Debugger.paused', paused);
  const stop = async () => {
    stopping = true;
    await pending;
    if (!terminal && unknown > 0) { terminal = true; report('quote-exception-unknown'); }
    for (let attempt = 0; attempt < 2 && !detached; attempt++) await detach();
  };
  try { await bounded(activeSession.send('Debugger.setPauseOnExceptions', { state: 'all' })); }
  catch {
    // A timed-out arm may take effect later. Retain the listener to resume,
    // but never classify after the observer has reported unavailable.
    stopping = true;
    await detach();
    report('quote-diagnostic-unavailable');
    return { stop };
  }
  report('quote-diagnostic-armed');
  return { stop };
}

export async function driveRetainedBrowserAction(page: Page, action: PublicBrowserControl, selectedRpc: string,
  diagnostic: (stage: string) => void = () => {}, quoteExceptionDiagnostic?: (tag: string) => void): Promise<() => number> {
  const raw = decodeBase64(action.parameters_base64!, 2048), text = Buffer.from(raw).toString('utf8');
  const parameters: unknown = JSON.parse(text);
  requireGuard(parameters !== null && typeof parameters === 'object' && !Array.isArray(parameters)
    && JSON.stringify(parameters) === text, 'Closed canonical selected action');
  const p = parameters as Record<string, string>;
  const fields = action.action_kind === 'buy' ? ['market_id', 'outcome_label', 'amount', 'response_fault']
    : action.action_kind === 'claim' ? ['market_id', 'response_fault']
    : ['run_id', 'intent_id', 'compute_unit_price', 'response_fault'];
  requireGuard(Object.keys(p).length === fields.length && fields.every(key => typeof p[key] === 'string')
    && ['none', 'drop_once'].includes(p.response_fault!), 'Finite action fields');
  let forwarded = () => 0;
  if (p.response_fault === 'drop_once') forwarded = await installActualLostSendResponse(page, selectedRpc);
  if (action.action_kind === 'buy' || action.action_kind === 'claim') {
    requireGuard(hex64.test(p.market_id!), 'Selected market namespace');
    requireGuard(new URL(page.url()).pathname === '/markets/' + p.market_id, 'Root selected document must precede auth/action');
  }
  if (action.action_kind === 'buy') {
    requireGuard(p.outcome_label!.length > 0 && p.outcome_label!.length <= 128
      && /^(?:0|[1-9][0-9]*)(?:\.[0-9]{1,6})?$/.test(p.amount!), 'Selected buy draft');
    // One observation budget includes readiness, draft entry and asynchronous quote.
    const deadline = performance.now() + 120_000;
    const remaining = () => {
      const timeout = Math.floor(deadline - performance.now());
      if (timeout <= 0) {
        const error = new Error('Retained Buy UI deadline exhausted');
        error.name = 'TimeoutError';
        throw error;
      }
      return timeout;
    };
    await waitForRetainedMarketReadiness(page, remaining());
    const panel = page.getByRole('region', { name: 'Purchase', exact: true });
    diagnostic('intent');
    const outcome = panel.getByRole('radio', { name: p.outcome_label, exact: true });
    try { await outcome.click({ timeout: Math.min(10_000, remaining()) }); }
    catch (error) {
      diagnostic(await outcome.count() === 0 ? 'read-selected-absent' : 'read-selected-present');
      throw error;
    }
    diagnostic('prepare');
    const quoteObserver = quoteExceptionDiagnostic === undefined ? undefined
      : await startClosedBuyQuoteDiagnostic(page, true, quoteExceptionDiagnostic);
    try {
      await page.getByRole('textbox', { name: 'Amount USDC', exact: true }).fill(p.amount!, { timeout: Math.min(10_000, remaining()) });
      const escaped = p.outcome_label!.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      diagnostic('sign');
      const buy = panel.getByRole('button', { name: new RegExp('^Buy ' + escaped + '$') });
      await buy.click({ trial: true, timeout: remaining() });
      await buy.click({ timeout: Math.min(10_000, remaining()) });
    } finally { if (quoteObserver) await quoteObserver.stop(); }
  } else if (action.action_kind === 'claim') {
    diagnostic('review');
    await page.getByRole('button', { name: 'Check your payout', exact: true }).click({ timeout: 10_000 });
    diagnostic('prepare');
    await page.getByRole('button', { name: 'Review claim', exact: true }).click({ timeout: 10_000 });
    diagnostic('sign');
    await page.getByRole('dialog', { name: 'Claim review', exact: true })
      .getByRole('button', { name: 'Sign claim', exact: true }).click({ timeout: 10_000 });
  } else {
    requireGuard(action.action_kind === 'lifecycle' && hex64.test(p.intent_id!)
      && /^[1-9][0-9]{0,19}$/.test(p.run_id!) && /^(0|[1-9][0-9]{0,19})$/.test(p.compute_unit_price!), 'Selected lifecycle draft');
    diagnostic("run-number");
    await page.getByLabel('Номер прогона', { exact: true }).fill(p.run_id!, { timeout: 10_000 });
    diagnostic("read-run");
    const readResponse = page.waitForResponse(response => {
      const url = new URL(response.url());
      return url.hostname === '127.0.0.1' && url.pathname === '/v1/demo/runs/' + p.run_id
        && response.request().method() === 'GET';
    }, { timeout: 60_000 });
    await page.getByRole('button', { name: 'Прочитать прогон', exact: true }).click({ timeout: 10_000 });
    const response = await readResponse;
    diagnostic(response.status() === 200 ? 'read-http-ok' : response.status() === 503 ? 'read-http-unavailable' : 'read-http-refused');
    if (response.status() === 200) {
      diagnostic('read-response-json');
      // Diagnostic only: an evicted response body never gates the action.
      const value = await response.json().catch(() => null) as { intents?: { intent_id?: string; market_id?: string }[] } | null;
      if (value === null) diagnostic('read-response-unavailable'); else {
        const intents = Array.isArray(value.intents) ? value.intents : [];
        diagnostic(intents.some(intent => intent.intent_id === p.intent_id) ? 'read-selected-present' : 'read-selected-absent');
        diagnostic(new Set(intents.map(intent => intent.market_id)).size === intents.length ? 'read-markets-distinct' : 'read-markets-repeated');
      }
    }
    diagnostic("intent");
    // Changing consent invalidates pending reads. Wait for the selected original
    // intent before touching it; this observer matches the API's read timeout.
    await page.getByLabel('Исходное действие').selectOption(p.intent_id!, { timeout: 60_000 });
    diagnostic("consent");
    await page.getByLabel('Я понимаю, что это реконструкция с модельным временем', { exact: true }).check({ timeout: 10_000 });
    diagnostic("cu-price");
    await page.getByLabel('Цена CU, micro-lamports', { exact: true }).fill(p.compute_unit_price!, { timeout: 10_000 });
    diagnostic("prepare");
    await page.getByRole('button', { name: 'Подготовить исходное действие', exact: true }).click({ timeout: 10_000 });
    diagnostic("review");
    // The review appears only after the bounded local Prepare response.
    await page.getByRole('button', { name: 'Проверить действие', exact: true }).click({ timeout: 60_000 });
    diagnostic("sign");
    await page.getByRole('button', { name: 'Подписать действие', exact: true }).click({ timeout: 10_000 });
  }
  return forwarded;
}

// Closed public UI/HTTP diagnostics only; no exception, DOM, auth or response payload.
/** Closed public UI states only; never retain DOM text, exceptions or native data. */
export async function retainedClaimReviewTags(page: Page): Promise<string[]> {
  const button = page.getByRole('button', { name: copy.claimPosition, exact: true, includeHidden: true });
  const buttonState = await button.count() === 0 ? 'absent'
    : !await button.first().isVisible() ? 'hidden'
    : await button.first().isDisabled() ? 'disabled' : 'enabled';
  const status = page.getByRole('region', { name: 'Purchase', exact: true }).getByLabel('Purchase market status');
  const state = await status.count() === 1 ? await status.getAttribute('data-state') : null;
  const tags = ['claim-review-button-' + buttonState,
    'claim-market-' + (state === 'open' || state === 'paused' || state === 'closed' ? state : 'unknown')];
  for (const [text, tag] of [[copy.loadingNative, 'claim-panel-loading'],
    [copy.claimDataUnavailable, 'claim-panel-unavailable'], [copy.claimUnavailable, 'claim-panel-unavailable'],
    [copy.positionClaimed, 'claim-panel-settled'], [copy.positionBindingUnverified, 'claim-panel-mismatch']] as const) {
    if (await page.getByText(text, { exact: true }).count()) tags.push(tag);
  }
  tags.push(await page.getByRole('dialog').count() > 0 ? 'claim-modal-open' : 'claim-modal-none');
  return [...new Set(tags)];
}

async function signStateTags(page: Page, kind: string | undefined): Promise<string[]> {
  const tags = [kind === 'buy' ? 'action-buy' : kind === 'claim' ? 'action-claim' : 'action-lifecycle'];
  if (kind === 'buy') {
    const panel = page.getByRole('region', { name: 'Purchase', exact: true });
    const sign = panel.getByRole('button', { name: /^Buy / });
    tags.push(await sign.count() === 0 ? 'buy-button-absent'
      : await sign.first().isDisabled() ? 'buy-button-disabled' : 'buy-button-enabled');
    for (const [text, tag] of [[copy.tradeGettingPrice, 'buy-quoting'], [copy.tradeUpdating, 'buy-updating'],
      [copy.tradePriceChanged, 'buy-review-changed'], [copy.tradePriceUnavailable, 'buy-price-unavailable'],
      [copy.tradeFeeUnavailable, 'buy-fee-unavailable'], [copy.marketPaused, 'buy-market-paused'],
      [copy.tradeClosed, 'buy-market-closed']] as const) {
      if (await panel.getByText(text, { exact: true }).count()) tags.push(tag);
    }
  } else if (kind === 'claim') {
    const sign = page.getByRole('dialog', { name: 'Claim review', exact: true })
      .getByRole('button', { name: 'Sign claim', exact: true });
    tags.push(await sign.count() === 0 ? 'claim-button-absent'
      : await sign.first().isDisabled() ? 'claim-button-disabled' : 'claim-button-enabled');
  } else {
    const sign = page.getByRole('button', { name: 'Подписать действие', exact: true });
    tags.push(await sign.count() === 0 ? 'sign-button-absent'
      : await sign.first().isDisabled() ? 'sign-button-disabled' : 'sign-button-enabled');
    if (await page.getByText('Проверка устарела, роль не совпадает или обязательные поля недоступны. Подпись заблокирована.', { exact: true }).count()) tags.push('sign-review-stale');
    if (await page.getByText(copy.operatorSignIn, { exact: true }).count()) tags.push('sign-operator-unavailable');
    if (await page.getByText('Проверяется исходное действие…', { exact: true }).count()) tags.push('sign-busy');
  }
  const signIn = page.getByRole('button', { name: copy.walletSignIn, exact: true });
  if (await page.getByText(copy.signOnlyUnavailable, { exact: true }).count()
    || (await signIn.count() > 0 && await signIn.first().isDisabled())) tags.push('sign-profile-revoked');
  return tags;
}
export function actionHttpRefusalTag(response: {url(): string; request(): {method(): string}; status(): number}): string | null {
  const url = new URL(response.url());
  if (url.protocol !== 'http:' || url.hostname !== '127.0.0.1'
    || response.request().method() !== 'GET' || response.status() < 400) return null;
  const route = url.pathname.includes('/user-preparation/') ? 'preparation'
    : url.pathname.startsWith('/v1/demo/runs/') && url.pathname.includes('/claim-quote/') ? 'preparation'
    : url.pathname.endsWith('/current-source') ? 'source'
    : url.pathname.startsWith('/v1/demo/runs/') && url.pathname.includes('/buy-quote/') ? 'buy-quote' : null;
  if (route === null) return null;
  const status = response.status();
  return route + '-http-' + (status === 401 ? '401' : status === 403 ? '403'
    : status === 409 ? '409' : status === 503 ? '503' : 'other');
}

/** Canonical construction for this existing retained C5 producer only.
 * Incoming decode/validation and the exact closed keys remain unchanged. */
function retainedControlFrame(frame: PublicBrowserControl): PublicBrowserControl {
  const keys = c2Keys(frame.phase), row = frame as unknown as Record<string, string>;
  requireGuard(Object.keys(row).length === keys.length && keys.every(key => typeof row[key] === 'string'), 'Closed retained constructed fields');
  return Object.fromEntries(keys.map(key => [key, row[key]!])) as unknown as PublicBrowserControl;
}
function encodeRetainedControl(frame: PublicControlFrame): Uint8Array {
  return encodePublicControl(c5WireKeys(frame.phase) ? retainedControlFrame(frame as PublicBrowserControl) : frame);
}
// Actual retained observation DATA; the physical C5 owner remains the issuer.
const retainedObservationKinds = ['journal_before', 'journal_checked', 'journal_after', 'svg_preview', 'svg_download',
  'png_profile_390', 'png_profile_1440', 'png_home_390', 'png_home_1440', 'png_market_390', 'png_market_1440'] as const;
type RetainedObservationKind = typeof retainedObservationKinds[number];
function canonicalRetainedData(value: unknown): Buffer {
  const snapshot = (v: unknown, depth = 0): unknown => {
    requireGuard(depth <= 12, 'Observation depth');
    if (v === null || ['string', 'number', 'boolean'].includes(typeof v)) return v;
    if (Array.isArray(v)) { requireGuard(v.length <= 128, 'Observation array'); return v.map(x => snapshot(x, depth + 1)); }
    requireGuard(v !== null && typeof v === 'object', 'Observation literal');
    const entries = Object.entries(v as Record<string, unknown>); requireGuard(entries.length <= 64, 'Observation object');
    return Object.fromEntries(entries.sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0).map(([k, x]) => [k, snapshot(x, depth + 1)]));
  };
  const raw = Buffer.from(JSON.stringify(snapshot(value)), 'utf8'); requireGuard(raw.length > 0 && raw.length <= 65536, 'Journal observation cap'); return raw;
}
async function retainedSignedJournal(page: Page, id: string, current: () => TrustedBinding, genesis: string) {
  requireGuard(/^[A-Za-z0-9_-]{1,128}$/.test(id), 'Selected existing journal ID');
  const before = Object.freeze({ ...current() });
  const { validateJournalRecord, validateSignedPacketStructure, verifyPersistedPacket } = await import('@flashpoint/client');
  const rows = (await captureRetainedJournalRows(page)).map(validateJournalRecord).filter(row => row.id === id);
  requireGuard(rows.length === 1, 'Exactly one selected actual durable journal'); const record = rows[0]!;
  requireGuard(record.payer === before.wallet && record.genesisHash === genesis && record.packet !== null && record.packetSha256 !== null
    && record.progress !== 'reserved', 'Actual original signed journal');
  requireGuard(c2Digest(Buffer.from(record.packet, 'utf8')) === record.packetSha256, 'Actual packet JSON digest');
  const packet = await verifyPersistedPacket(validateSignedPacketStructure(JSON.parse(record.packet)));
  requireGuard(packet.payer === record.payer && packet.genesisHash === record.genesisHash && packet.reviewFingerprint === record.reviewFingerprint
    && packet.messageSha256 === record.messageSha256 && bindingFields.every(key => current()[key] === before[key]), 'Actual original journal pins/fences');
  return { record, packet, raw: canonicalRetainedData(record) };
}
async function waitRetainedSignedJournal(page: Page, id: string, current: () => TrustedBinding, genesis: string, revision?: number) {
  const deadline = performance.now() + 10_000;
  for (;;) {
    // The actual readonly transaction may observe the earlier durable reserved row
    // while the original SDK send is still finishing. Never manufacture a row.
    const { validateJournalRecord } = await import('@flashpoint/client');
    const rows = (await captureRetainedJournalRows(page)).map(validateJournalRecord).filter(row => row.id === id);
    requireGuard(rows.length === 1, 'Existing retained journal'); const row = rows[0]!;
    if (row.packet !== null && row.progress !== 'reserved' && (revision === undefined || row.revision > revision || ['finalized', 'failed'].includes(row.state)))
      return retainedSignedJournal(page, id, current, genesis);
    requireGuard(performance.now() < deadline, 'Original journal durable progress deadline'); await page.waitForTimeout(10);
  }
}
async function retainedCheckStatus(page: Page, id: string, current: () => TrustedBinding, genesis: string) {
  const before = await retainedSignedJournal(page, id, current, genesis);
  if (['finalized', 'failed'].includes(before.record.state)) return before;
  await clickRetainedJournalStatus(page, id, before.record.lifecycleBinding ? 'lifecycle' : 'user');
  return waitRetainedSignedJournal(page, id, current, genesis, before.record.revision);
}
/** C5 uses the exact validated journal owner and actual unresolved operation control. */
export async function clickRetainedJournalStatus(page: Page, id: string, owner: 'lifecycle' | 'user' = 'user') {
  const operations = await retainedJournalOperations(page, owner);
  const row = operations.getByRole('listitem')
    .filter({ has: page.getByText('Operation ' + id, { exact: true }) });
  await row.waitFor({ state: 'attached', timeout: 10_000 }); requireGuard(await row.count() === 1, 'One actual operation UI row');
  await row.getByRole('button', { name: 'Check status', exact: true }).click({ timeout: 10_000 });
}
async function retainedJournalOperations(page: Page, owner: 'lifecycle' | 'user') {
  if (owner === 'lifecycle') {
    const operations = page.getByRole('region', { name: 'Оператор реконструкции', exact: true })
      .getByRole('region', { name: 'Operations', exact: true });
    await operations.waitFor({ state: 'visible', timeout: 10_000 });
    return operations;
  }
  const drawer = page.getByRole('dialog', { name: 'Activity', exact: true }), count = await drawer.count();
  requireGuard(count <= 1, 'One actual Activity drawer');
  if (count === 0) await page.getByRole('region', { name: 'Activity', exact: true })
    .getByRole('button', { name: 'Activity', exact: true }).click({ timeout: 10_000 });
  await drawer.waitFor({ state: 'visible', timeout: 10_000 });
  return drawer.getByRole('region', { name: 'Operations', exact: true });
}
/** Release the actual user journal dialog before the next retained role action. */
export async function closeRetainedUserActivity(page: Page): Promise<void> {
  const drawer = page.getByRole('dialog', { name: 'Activity', exact: true });
  requireGuard(await drawer.count() === 1, 'One actual Activity drawer to close');
  const close = drawer.getByRole('button', { name: 'Close', exact: true });
  requireGuard(await close.count() === 1, 'One enabled actual Activity close button');
  try { await close.click({ timeout: 2000 }); }
  catch (error) {
    requireGuard(await close.count() === 1 && await close.isEnabled(), 'One enabled actual Activity close button');
    throw error;
  }
  await drawer.waitFor({ state: 'hidden', timeout: 2000 });
}
async function resumeRetainedJournal(page: Page, command: PublicBrowserControl, current: () => TrustedBinding, genesis: string,
  reinstall: () => Promise<void>, observe: (kind: RetainedObservationKind, bytes: Buffer) => Promise<void>, diagnostic: (stage: string) => void = () => {}) {
  diagnostic('before');
  const id = command.journal_id!, original = await waitRetainedSignedJournal(page, id, current, genesis);
  const unchanged = (next: Awaited<ReturnType<typeof retainedSignedJournal>>) => requireGuard(next.record.id === original.record.id
    && next.record.scope === original.record.scope && next.record.payer === original.record.payer
    && next.record.genesisHash === original.record.genesisHash && next.record.reviewFingerprint === original.record.reviewFingerprint
    && next.record.messageSha256 === original.record.messageSha256 && next.record.packet === original.record.packet
    && next.record.packetSha256 === original.record.packetSha256 && next.packet.wireBase64 === original.packet.wireBase64
    && next.packet.blockhash === original.packet.blockhash && next.packet.lastValidBlockHeight === original.packet.lastValidBlockHeight,
    'Reload/status keeps the exact originally committed signed packet and lifetime');
  await observe('journal_before', original.raw);
  diagnostic('checked');
  const checked = await retainedCheckStatus(page, id, current, genesis); unchanged(checked); await observe('journal_checked', checked.raw);
  diagnostic('reload');
  await page.reload({ waitUntil: 'domcontentloaded', timeout: 10_000 });
  diagnostic('reinstall'); await reinstall();
  const owner = original.record.lifecycleBinding ? 'lifecycle' : 'user';
  diagnostic('operations'); await retainedJournalOperations(page, owner);
  diagnostic('after');
  const after = await retainedCheckStatus(page, id, current, genesis); unchanged(after); await observe('journal_after', after.raw);
  if (owner === 'user') await closeRetainedUserActivity(page);
  diagnostic('done');
}
/** Root-selected native position, same captured Page and actual SocialView UI.
 * Profile creation uses the existing authenticated UI; no synthetic profile,
 * metadata, DOM, consent or alternate Page is constructed by this driver. */
async function openRetainedResultCard(page: Page, marketId: string, marketAddress: string, current: () => TrustedBinding,
  stage: (name: string) => void = () => {}) {
  // The Profile, History and Share App routes keep the document: a marker in the
  // page's JS realm, set before the fences are read, must survive them and is
  // lost on any document reload.
  const { randomBytes } = await import('node:crypto'), documentMarker = randomBytes(32).toString('hex');
  type MarkedRealm = typeof globalThis & { fp005ResultCardDocument?: string };
  await page.evaluate((marker: string) => { (globalThis as MarkedRealm).fp005ResultCardDocument = marker; }, documentMarker);
  const before = Object.freeze({ ...current() }), kit = await import('@solana/kit');
  const selected = kit.address(marketAddress); requireGuard(hex64.test(marketId)
    && kit.getAddressDecoder().decode(kit.getAddressEncoder().encode(selected)) === marketAddress, 'Root selected native market identity');
  // Closed request classes and status buckets of the profile load; no URL,
  // body or wallet leaves this process, only fixed tags on refusal.
  const httpSeen = new Set<string>();
  const api = new URL(page.url()).port;
  const httpClass = (raw: string) => {
    const url = new URL(raw), host = url.hostname !== '127.0.0.1' ? 'foreign' : url.port === api ? 'web' : 'api';
    const path = url.pathname.startsWith('/v2/wallet-analytics/') ? 'analytics-' + (url.searchParams.get('view') ?? 'none').replace(/[^a-z]/g, '').slice(0, 10)
      + (url.searchParams.has('snapshot') ? '-pinned' : '') : url.pathname.startsWith('/v1/profiles/') ? 'profile'
      : url.pathname === '/v1/profile' ? 'own-profile' : url.pathname.startsWith('/v1/leaderboard') ? 'leaderboard' : 'other';
    return host + '-' + path;
  };
  const note = (tag: string) => { if (httpSeen.size < 48) httpSeen.add(tag); };
  const onRequest = (request: { url(): string }) => { try { note('req-' + httpClass(request.url())); } catch { /* diagnostic only */ } };
  const onFailed = (request: { url(): string }) => { try { note('fail-' + httpClass(request.url())); } catch { /* diagnostic only */ } };
  const onPageError = () => note('pageerror');
  const onResponse = (response: { url(): string; status(): number }) => {
    try { const status = response.status(); note('res-' + httpClass(response.url()) + '-' + ([200, 404, 409, 410, 503].includes(status) ? String(status) : 'other')); }
    catch { /* diagnostic only */ }
  };
  page.on('request', onRequest); page.on('requestfailed', onFailed); page.on('pageerror', onPageError);
  page.on('response', onResponse);
  try {
  stage('profile-link');
  const link = page.getByRole('link', { name: 'Profile', exact: true });
  requireGuard(await link.count() === 1, 'Actual authenticated Profile link');
  const href = await link.getAttribute('href'); requireGuard(href !== null
    && new URL(href, page.url()).pathname === '/profiles/' + before.wallet, 'Same known authenticated wallet profile');
  stage('profile-heading');
  await link.click({ timeout: 10_000 }); await page.getByRole('heading', { name: 'Profile', exact: true }).waitFor({ state: 'visible', timeout: 10_000 });
  stage('create-profile');
  const create = page.getByRole('button', { name: 'Create profile', exact: true });
  if (await create.count() === 1) { await create.click({ timeout: 10_000 });
    await page.getByRole('button', { name: 'Save name', exact: true }).waitFor({ state: 'visible', timeout: 10_000 }); }
  // A created profile refetches every public collection through the single
  // keeper Main; the tabs exist only after that load. Classify, never print.
  stage('profile-data');
  const historyTab = page.getByRole('tab', { name: 'History', exact: true });
  const refresh = page.getByRole('button', { name: 'Refresh public data', exact: true });
  const alert = async (text: string) => await page.getByRole('alert').filter({ hasText: text }).count() > 0;
  // A refresh first withdraws the loaded tabs; wait for that before the next
  // visible check so a stale tab is never clicked while it is being replaced.
  const refreshProfile = async () => {
    stage('profile-refresh'); await page.waitForTimeout(2_000); await refresh.click({ timeout: 10_000 });
    await historyTab.waitFor({ state: 'hidden', timeout: 5_000 }).catch(() => {});
  };
  // The owned keeper serves one request at a time, so a parallel profile load
  // can exceed the SDK's per-request timeout, leaving the financial data or the
  // share metadata unavailable. The visible public refresh control retries the
  // same reads; at most three refreshes, all inside the action deadline.
  for (let refreshes = 0; ; ) {
    stage('profile-data');
    // All profile reads succeed but serialize on the owned Main (about 30-40 s
    // for the whole page), so wait long, and re-check before classifying.
    const shown = await historyTab.waitFor({ state: 'visible', timeout: 75_000 }).then(() => true, () => false)
      || await historyTab.isVisible().catch(() => false);
    if (!shown) {
      const retryable = await alert('Public financial data unavailable.') || await alert('Public financial snapshot changed.')
        || await alert('Public financial snapshot expired.');
      if (refreshes < 3 && retryable && await refresh.count() === 1) { refreshes++; await refreshProfile(); continue; }
      stage(await page.getByRole('status').filter({ hasText: 'Loading public wallet data' }).count() > 0 ? 'profile-loading'
        : await alert('Public financial data unavailable.') ? 'profile-unavailable'
        : await alert('Public financial snapshot changed.') ? 'profile-mixed'
        : await alert('Public financial snapshot expired.') ? 'profile-expired' : 'profile-no-tabs');
      for (const tag of httpSeen) { try { process.stderr.write('FP005_NORMAL_SVG_HTTP ' + tag + '\n'); } catch { /* diagnostic only */ } }
      throw Error('Actual profile History tab');
    }
    stage('history-tab');
    await historyTab.click({ timeout: 30_000 });
    stage('history-row');
    const selectedLink = page.locator(`a[href="/markets/${marketId}"]`);
    const row = page.locator('table.wallet-history tbody tr').filter({ has: selectedLink });
    await row.waitFor({ state: 'attached', timeout: 10_000 }); requireGuard(await row.count() === 1, 'Exactly selected finalized History position');
    stage('position-details');
    await row.getByText('Position details', { exact: true }).click({ timeout: 10_000 });
    requireGuard(await row.locator(`a[href="/markets/${marketId}"]`).count() === 1, 'Original native History market ID');
    stage('share');
    const share = row.getByRole('button', { name: 'Share', exact: true });
    let enabled = false;
    for (const until = Date.now() + 20_000; Date.now() < until && !(enabled = await share.isEnabled().catch(() => false)); ) await page.waitForTimeout(500);
    if (!enabled) {
      if (refreshes < 3 && await refresh.count() === 1) { refreshes++; stage('share-disabled'); await refreshProfile(); continue; }
      // Closed reason: optional profile metadata unavailable, or no verified share candidate.
      const metadata = await page.getByRole('status').filter({ hasText: 'Profile metadata unavailable' }).count() > 0;
      stage(metadata ? 'share-disabled-metadata' : 'share-disabled-candidate');
      if (metadata) {
        // One same-origin probe of the public profile read the App made; only a closed class leaves.
        const probe = await page.evaluate(async (wallet: string) => {
          try {
            const config = await (await fetch('/fp005-public-config.json', { cache: 'no-store' })).json() as { api_endpoint?: unknown };
            if (typeof config.api_endpoint !== 'string') return 'config';
            const response = await fetch(config.api_endpoint + '/v1/profiles/' + wallet, { credentials: 'omit', signal: AbortSignal.timeout(45_000) });
            const json = (response.headers.get('content-type') ?? '').toLowerCase().startsWith('application/json');
            return ([200, 404, 409, 503].includes(response.status) ? String(response.status) : 'other') + (json ? '-json' : '-nonjson');
          } catch (error) { return error instanceof DOMException && error.name === 'TimeoutError' ? 'timeout' : 'network'; }
        }, current().wallet).catch(() => 'evaluate');
        try { process.stderr.write('FP005_NORMAL_SVG_HTTP probe-profile-' + probe + '\n'); } catch { /* diagnostic only */ }
      }
      throw Error('Actual History Share stays disabled');
    }
    await share.click({ timeout: 10_000 });
    break;
  }
  stage('result-region');
  const resultRegion = page.getByRole('region', { name: 'Result card', exact: true });
  await resultRegion.first().waitFor({ state: 'visible', timeout: 10_000 });
  if (await resultRegion.count() !== 1) stage('result-region-count');
  // Each main-frame navigation, including these same-document App routes, advances
  // the realm's navigation generation and document nonce; the realm marker proves
  // the document itself was kept. The same Page objects, origin, wallet and wallet
  // epoch must hold; the SVG download below still requires every fence unchanged.
  const sameDocument = await page.evaluate(() => (globalThis as MarkedRealm).fp005ResultCardDocument ?? null)
    .catch(() => null) === documentMarker;
  if (!sameDocument) stage('cross-document');
  const changed = bindingFields.filter(key => key !== 'navigationGeneration' && key !== 'documentNonce' && current()[key] !== before[key]);
  if (changed.length > 0) stage('fence-' + changed.join('-'));
  requireGuard(sameDocument && changed.length === 0 && await resultRegion.count() === 1, 'Same actual Page document and wallet fences');
  } finally { page.off('response', onResponse); page.off('request', onRequest); page.off('requestfailed', onFailed); page.off('pageerror', onPageError); }
}

async function captureRetainedSvgDownload(page: Page, cardLabel: string, current: () => TrustedBinding,
  observe: (kind: RetainedObservationKind, bytes: Buffer) => Promise<void>, diagnostic: (stage: string) => void = () => {}) {
  requireGuard(["I'm in card", 'Result card'].includes(cardLabel), 'Root selected actual card');
  const before = Object.freeze({ ...current() }), card = page.getByRole('region', { name: cardLabel, exact: true });
  diagnostic('card');
  requireGuard(await card.count() === 1, 'One current actual ShareCard');
  const checkbox = card.getByRole('checkbox', { name: 'I want to export this card', exact: true });
  requireGuard(!await checkbox.isChecked() && await card.getByRole('link', { name: 'Download SVG', exact: true }).count() === 0,
    'Fresh explicit SVG consent');
  diagnostic('preview');
  const uri = await card.getByRole('img', { name: cardLabel, exact: true }).getAttribute('src');
  requireGuard(uri?.startsWith('data:image/svg+xml;charset=utf-8,') === true, 'Actual public SVG preview');
  const preview = Buffer.from(decodeURIComponent(uri!.slice('data:image/svg+xml;charset=utf-8,'.length)), 'utf8');
  requireGuard(preview.length > 0 && preview.length <= 262144, 'Actual SVG preview cap');
  diagnostic('consent');
  await checkbox.check({ timeout: 10_000 }); requireGuard(await checkbox.isChecked(), 'Actual opt-in observed');
  diagnostic('download');
  const downloadPending = page.waitForEvent('download', { timeout: 10_000 });
  await card.getByRole('link', { name: 'Download SVG', exact: true }).click({ timeout: 10_000 }); const download = await downloadPending;
  requireGuard(/^flashpoint-[0-9a-f]{64}\.svg$/.test(download.suggestedFilename()) && await download.failure() === null,
    'Actual selected SVG Download');
  const stream = await download.createReadStream(); requireGuard(stream !== null, 'Captured actual download stream');
  const parts: Buffer[] = []; let length = 0;
  try { for await (const part of stream) { const raw = Buffer.from(part); length += raw.length;
    requireGuard(length <= 262144, 'Actual downloaded SVG cap'); parts.push(raw); } } finally { stream.destroy(); }
  diagnostic('download-equal');
  const bytes = Buffer.concat(parts, length);
  requireGuard(bytes.length > 0 && bytes.equals(preview) && await checkbox.isChecked()
    && await card.getByRole('img', { name: cardLabel, exact: true }).getAttribute('src') === uri
    && bindingFields.every(key => current()[key] === before[key]), 'Download equals current actual preview under retained consent');
  await observe('svg_preview', preview); await observe('svg_download', bytes);
}

/** Opt-in visual evidence from the same owned Page after the checked Result SVG.
 * The authenticated profile is captured before a full navigation drops its RAM session. */
type RetainedVisualRoute = 'profile' | 'home' | 'market';
function retainedVisualReadinessBranch(route: RetainedVisualRoute): 'resolved-history' | 'settled-root-row' | 'resolved-market-result' {
  switch (route) {
    case 'profile': return 'resolved-history';
    case 'home': return 'settled-root-row';
    case 'market': return 'resolved-market-result';
    default: throw Error('Unknown visual route');
  }
}
function visualBoxInViewport(box: Readonly<{ x: number; y: number; width: number; height: number }> | null, width: number, height: number): boolean {
  return box !== null && [box.x, box.y, box.width, box.height, width, height].every(Number.isFinite)
    && box.width > 0 && box.height > 0 && width > 0 && height > 0
    && box.x >= 0 && box.y >= 0 && box.x + box.width <= width && box.y + box.height <= height;
}
function verifiedSelectedMarketResult(question: string, state: string | null, result: string): boolean {
  return question.length > 0 && question !== 'Awaiting verification' && state === 'resolved'
    && result.startsWith('Winning outcome · ') && result.length > 'Winning outcome · '.length;
}
async function waitForRetainedVisualReadiness(page: Page, route: RetainedVisualRoute, marketId: string) {
  const branch = retainedVisualReadinessBranch(route);
  if (branch === 'resolved-history') {
    await page.getByRole('heading', { name: 'Profile', exact: true }).waitFor({ state: 'visible', timeout: 120_000 });
    requireGuard(await page.getByRole('tab', { name: 'History', exact: true }).getAttribute('aria-selected') === 'true',
      'Actual completed History tab selected');
    const row = page.locator('table.wallet-history tbody tr').filter({ has: page.locator(`a[href="/markets/${marketId}"]`) });
    await row.waitFor({ state: 'visible', timeout: 120_000 });
    requireGuard(await row.count() === 1 && await row.locator('.wallet-result--resolved').count() === 1,
      'Same Root market in resolved actual History');
    return row;
  } else if (branch === 'settled-root-row') {
    // Current production / renders LiveHub's real-data layout; this captures that route, not a MODEL hub fixture.
    const hub = page.locator('section.live-hub[data-live-layout][aria-label="Live hub"]');
    await hub.waitFor({ state: 'visible', timeout: 120_000 });
    const row = hub.locator('section.ds3-mm[aria-label="Markets in this match"] li.ds35-mm-row[data-status="settled"]')
      .filter({ has: page.locator(`a.ds35-mm-q[href="/markets/${marketId}"]`) });
    await row.waitFor({ state: 'visible', timeout: 120_000 });
    const question = (await row.locator('a.ds35-mm-q').innerText()).trim();
    requireGuard(await row.count() === 1 && question.length > 0 && question !== 'Awaiting verification'
      && await row.locator('.ds35-mm-result').count() === 1, 'Loaded Root market result on actual / route');
    return row;
  } else {
    const hub = page.locator('section.live-hub[data-live-layout][aria-label="Live hub"]');
    await hub.waitFor({ state: 'visible', timeout: 120_000 });
    const selected = hub.locator('article.market-question[aria-current="true"]');
    const heading = selected.locator(`h1[id="question-${marketId}"]`);
    await heading.waitFor({ state: 'visible', timeout: 120_000 });
    const question = (await heading.innerText()).trim();
    await selected.locator('.market-question-origin').waitFor({ state: 'visible', timeout: 120_000 });
    const state = selected.locator('.market-question-state[data-state="resolved"]');
    await state.waitFor({ state: 'visible', timeout: 120_000 });
    const winner = hub.locator('section.market-result[aria-label="Market results"] p.market-result-winner');
    await winner.waitFor({ state: 'visible', timeout: 120_000 });
    const result = (await winner.innerText()).trim();
    requireGuard(verifiedSelectedMarketResult(question, await state.getAttribute('data-state'), result),
      'Verified selected terminal market and public result');
    return winner;
  }
}
async function captureRetainedVisual(page: Page, command: PublicBrowserControl, current: () => TrustedBinding,
  webOrigin: string, reinstall: () => Promise<void>, observe: (kind: RetainedObservationKind, bytes: Buffer) => Promise<void>) {
  const wallet = command.wallet!, marketId = command.market_id!;
  requireGuard(hex64.test(marketId) && addressSyntax.test(wallet) && addressSyntax.test(command.market_address!)
    && current().wallet === wallet, 'Root-selected visual market and wallet');
  const slots = [
    { kind: 'png_profile_390', width: 390, height: 844, route: 'profile' },
    { kind: 'png_profile_1440', width: 1440, height: 900, route: 'profile' },
    { kind: 'png_home_390', width: 390, height: 844, route: 'home' },
    { kind: 'png_home_1440', width: 1440, height: 900, route: 'home' },
    { kind: 'png_market_390', width: 390, height: 844, route: 'market' },
    { kind: 'png_market_1440', width: 1440, height: 900, route: 'market' },
  ] as const;
  const selectedPath = (route: typeof slots[number]['route']) => route === 'profile' ? '/profiles/' + wallet
    : route === 'home' ? '/' : '/markets/' + marketId;
  const requireRoute = (route: typeof slots[number]['route']) => {
    const url = new URL(page.url()); requireGuard(url.origin === webOrigin && url.pathname === selectedPath(route)
      && (route === 'profile' || url.search === '') && url.hash === '', 'Same selected local visual route');
  };
  requireRoute('profile');
  let route: typeof slots[number]['route'] = 'profile';
  for (const slot of slots) {
    if (slot.route !== route) {
      await page.goto(webOrigin + selectedPath(slot.route), { waitUntil: 'domcontentloaded', timeout: 30_000 });
      await reinstall();
      route = slot.route;
    }
    requireRoute(slot.route);
    const before = Object.freeze({ ...current() }); requireGuard(before.wallet === wallet, 'Same selected visual wallet');
    await page.setViewportSize({ width: slot.width, height: slot.height });
    const anchor = await waitForRetainedVisualReadiness(page, slot.route, marketId);
    await anchor.scrollIntoViewIfNeeded({ timeout: 10_000 });
    requireGuard(visualBoxInViewport(await anchor.boundingBox(), slot.width, slot.height),
      'Selected route evidence intersects captured viewport');
    const bytes = Buffer.from(await page.screenshot({ type: 'png', fullPage: false, timeout: 60_000 }));
    requireGuard(bytes.length >= 45 && bytes.length <= 1048576
      && bytes.subarray(0, 8).equals(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]))
      && bytes.readUInt32BE(16) === slot.width && bytes.readUInt32BE(20) === slot.height
      && bindingFields.every(key => current()[key] === before[key]), 'Bounded actual Page PNG and retained wallet');
    await observe(slot.kind, bytes);
  }
}
async function sendRetainedObservation(command: PublicBrowserControl, kind: RetainedObservationKind, bytes: Buffer,
  header: PublicControlHeader, write: (bytes: Uint8Array) => Promise<void>, read: () => Promise<PublicControlFrame>) {
  const cap = kind.startsWith('journal_') ? 65536 : kind.startsWith('png_') ? 1048576 : 262144;
  requireGuard(bytes.length > 0 && bytes.length <= cap, 'Finite retained artifact');
  const common = { ...header, census_nonce: command.census_nonce!, pid: command.pid!, observation_nonce: command.observation_nonce!, artifact_kind: kind };
  const count = Math.ceil(bytes.length / 4096), end = { ...common, artifact_length: String(bytes.length), artifact_sha256: c2Digest(bytes), chunk_count: String(count) };
  await write(encodeRetainedControl({ ...end, phase: 'observation_begin' }));
  // The shared reader accepts exactly one frame per read. The begin ACK
  // prevents the first chunk from coalescing behind the begin newline.
  const begun = await read();
  requireGuard(begun.phase === 'observation_begin_ack'
    && Buffer.from(encodePublicControl(begun)).equals(Buffer.from(encodeRetainedControl({ ...end, phase: 'observation_begin_ack' }))),
    'Exactly checked retained begin ACK before any chunk');
  for (let index = 0; index < count; index++) {
    const raw = bytes.subarray(index * 4096, Math.min(bytes.length, (index + 1) * 4096));
    const correlation = { ...common, chunk_index: String(index), chunk_sha256: c2Digest(raw) };
    await write(encodeRetainedControl({ ...correlation, phase: 'observation_chunk', chunk_base64: raw.toString('base64') }));
    const ack = await read(); requireGuard(ack.phase === 'observation_ack'
      && Buffer.from(encodePublicControl(ack)).equals(Buffer.from(encodeRetainedControl({ ...correlation, phase: 'observation_ack' }))),
      'Exactly one in-flight retained chunk ACK');
  }
  await write(encodeRetainedControl({ ...end, phase: 'observation_end' })); const done = await read();
  requireGuard(done.phase === 'observation_done'
    && Buffer.from(encodePublicControl(done)).equals(Buffer.from(encodeRetainedControl({ ...end, phase: 'observation_done' }))), 'Strict retained end ACK');
}

// BEGIN FP005 ROOT SDK UNSIGNED DATA PRODUCER.
/** Root-selected comparison DATA only. The actual N2B owner independently
 * checks native state, ABI, simulations, costs and lifetime before admission.
 * No Page, HTTP, wallet callback or signing operation enters this producer. */
const rootSdkCommonKeys = ['schema', 'kind', 'program', 'config', 'mint', 'vault', 'event_authority',
  'wallet', 'market', 'position', 'destination', 'blockhash', 'last_valid_height', 'minimum_context_slot'];
const rootSdkBuyKeys = ['native_quantity', 'outcome', 'gross', 'bps', 'epoch', 'intent', 'referrer',
  'referral_accrual', 'open_position', 'open_referral'];
export type RootSdkUnsignedResult = Readonly<Record<string, string>>;

export async function buildRootSdkUnsigned(inputBytes: Uint8Array): Promise<RootSdkUnsignedResult> {
  requireGuard(inputBytes.length > 0 && inputBytes.length <= 4096, 'Root SDK input cap');
  const text = new TextDecoder('utf-8', { fatal: true }).decode(inputBytes);
  const parsed: unknown = JSON.parse(text);
  requireGuard(parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed), 'Root SDK object');
  const input = parsed as Record<string, string>;
  const keys = [...rootSdkCommonKeys, ...(input.kind === 'buy' ? rootSdkBuyKeys : input.kind === 'claim' ? ['intent'] : [])];
  requireGuard(input.schema === 'fp005-root-sdk-unsigned/v1' && ['buy', 'claim'].includes(input.kind!)
    && JSON.stringify(Object.keys(input)) === JSON.stringify(keys)
    && Object.values(input).every(value => typeof value === 'string')
    && JSON.stringify(input) === text, 'Root SDK exact canonical fields');
  const selected = Object.freeze({ ...input });
  const kit = await import('@solana/kit');
  function publicAddress(key: string) {
    const value = selected[key]!; requireGuard(addressSyntax.test(value), 'Root SDK address');
    const result = kit.address(value);
    requireGuard(kit.getAddressDecoder().decode(kit.getAddressEncoder().encode(result)) === value, 'Root SDK canonical address');
    return result;
  }
  function integer(key: string, bits: number): bigint {
    const value = selected[key]!; requireGuard(/^(0|[1-9][0-9]*)$/.test(value) && value.length <= 39, 'Root SDK decimal');
    const result = BigInt(value); requireGuard(result < (1n << BigInt(bits)), 'Root SDK integer domain'); return result;
  }
  const program = publicAddress('program'), config = publicAddress('config'), mint = publicAddress('mint'),
    vault = publicAddress('vault'), eventAuthority = publicAddress('event_authority'), wallet = publicAddress('wallet'),
    market = publicAddress('market'), position = publicAddress('position'), destination = publicAddress('destination');
  requireGuard(addressSyntax.test(selected.blockhash!)
    && kit.getBase58Decoder().decode(kit.getBase58Encoder().encode(selected.blockhash!)) === selected.blockhash
    && kit.getBase58Encoder().encode(selected.blockhash!).length === 32, 'Root SDK blockhash');
  const lifetime = { blockhash: kit.blockhash(selected.blockhash!), lastValidBlockHeight: integer('last_valid_height', 64) };
  integer('minimum_context_slot', 64);
  requireGuard(/^[0-9a-f]{32}$/.test(selected.intent!), 'Root SDK intent');
  const intent = Uint8Array.from(Buffer.from(selected.intent!, 'hex'));
  const payer = kit.createNoopSigner(wallet);
  const generated = await import('../../../../clients/ts/dist/src/generated/index.js');
  function unsignedWire(transaction: Parameters<ReturnType<typeof kit.getTransactionEncoder>['encode']>[0]): string {
    requireGuard(Object.keys(transaction.signatures).length === 1 && Object.hasOwn(transaction.signatures, wallet)
      && Object.values(transaction.signatures).every(value => value === null), 'Root SDK unsigned exact payer');
    const packet = Uint8Array.from(kit.getTransactionEncoder().encode(transaction));
    requireGuard(packet.length > 0 && packet.length <= 1232, 'Root SDK packet cap');
    return Buffer.from(packet).toString('base64');
  }
  if (selected.kind === 'claim') {
    const claim = generated.getSettlePositionInstruction({ config, market, position, authority: payer, vault,
      destination, usdcMint: mint, eventAuthority, program }, { programAddress: program });
    const message = kit.appendTransactionMessageInstructions([claim], kit.setTransactionMessageLifetimeUsingBlockhash(lifetime,
      kit.setTransactionMessageFeePayer(wallet, kit.createTransactionMessage({ version: 'legacy' }))));
    return Object.freeze({ schema: 'fp005-root-sdk-unsigned-result/v1', kind: 'claim',
      packet_base64: unsignedWire(kit.compileTransaction(message)) });
  }
  const quantity = integer('native_quantity', 128), outcome = Number(integer('outcome', 8)), gross = integer('gross', 64),
    bps = Number(integer('bps', 16)), epoch = Number(integer('epoch', 32));
  requireGuard(quantity > 0n && gross > 0n && outcome < 8 && bps <= 2000, 'Root SDK Buy domain');
  requireGuard(['true', 'false'].includes(selected.open_position!) && ['true', 'false'].includes(selected.open_referral!)
    && (selected.referrer === '') === (selected.referral_accrual === '')
    && (selected.open_referral !== 'true' || selected.referrer !== ''), 'Root SDK referral setup');
  const referrer = selected.referrer === '' ? null : publicAddress('referrer');
  const referralAccrual = selected.referral_accrual === '' ? undefined : publicAddress('referral_accrual');
  const setup: import('@solana/kit').Instruction[] = [];
  if (selected.open_position === 'true') setup.push(generated.getOpenPositionInstruction({ payer, market,
    authority: wallet, position }, { programAddress: program }));
  if (selected.open_referral === 'true') {
    requireGuard(referrer !== null && referralAccrual !== undefined, 'Root SDK exact referral pins');
    setup.push(generated.getOpenReferralAccrualInstruction({ payer, market, referrer,
      referralAccrual }, { programAddress: program }));
  }
  const { minimumShares } = await import('../../../../clients/ts/dist/src/quote.js');
  const { buildUnsignedBuy } = await import('../../../../clients/ts/dist/src/simulation.js');
  const minimum = minimumShares(quantity, bps);
  const draft = Object.freeze({ config, market, position, buyer: payer, buyerToken: destination, vault,
    usdcMint: mint, referralAccrual, eventAuthority, program, outcome, gross, expectedEpoch: epoch,
    clientIntentId: intent, referrer });
  const build = (minShares: bigint) => buildUnsignedBuy({ buy: { ...draft, minShares }, programAddress: program,
    setupInstructions: setup, version: 'legacy', ...lifetime, feePayer: wallet });
  const initial = unsignedWire(build(1n).transaction), repeat = unsignedWire(build(1n).transaction),
    final = unsignedWire(build(minimum).transaction);
  return Object.freeze({ schema: 'fp005-root-sdk-unsigned-result/v1', kind: 'buy', native_quantity: quantity.toString(),
    root_bps: bps.toString(), minimum_shares: minimum.toString(), initial_packet_base64: initial,
    repeat_packet_base64: repeat, final_packet_base64: final });
}

/** One operation on the existing private Root -> retained Node C5 stream.
 * Only that stream calls it; the replay set is owned by its one retained loop. */
async function rootSdkUnsignedFrame(selected: PublicBrowserControl,
  seen: Set<string>, header: PublicControlHeader): Promise<PublicBrowserControl> {
  requireGuard(selected.phase === 'sdk_prepare' && selected.sdk_nonce !== undefined
    && hex64.test(selected.sdk_nonce) && !seen.has(selected.sdk_nonce) && seen.size < 128, 'Root SDK one-use nonce');
  seen.add(selected.sdk_nonce);
  const inputBytes = decodeBase64(selected.input_base64!, 4096);
  const output = await buildRootSdkUnsigned(inputBytes);
  const bytes = Buffer.from(JSON.stringify(output)); requireGuard(bytes.length <= 5400, 'Root SDK result cap');
  return retainedControlFrame({ ...header, phase: 'sdk_prepared', census_nonce: selected.census_nonce!, pid: selected.pid!,
    sdk_nonce: selected.sdk_nonce, input_sha256: c2Digest(inputBytes), output_base64: bytes.toString('base64') });
}
// END FP005 ROOT SDK UNSIGNED DATA PRODUCER.
/** Same fixed C2 entry, reader, C1 transport and guard factories. No second
 * signer/manager and no synthetic source() reference on this branch. */
async function runC5RetainedEntry(first: PublicBootstrap, readFrame: OwnedChannelReadFrame, write: (bytes: Uint8Array) => Promise<void>): Promise<void> {
  requireGuard(process.env.FP005_NORMAL_QUOTE_DIAGNOSTIC === undefined
    || process.env.FP005_NORMAL_QUOTE_DIAGNOSTIC === '1', 'C5 closed quote diagnostic mode');
  const quoteDiagnosticEnabled = process.env.FP005_NORMAL_QUOTE_DIAGNOSTIC === '1';
  let selectMarkerCount = 0;
  let binding: TrustedBinding | undefined, driver: BrowserCustodyDriver | undefined;
  const current = () => { if (!binding || !driver || driver.state() !== 'connected') throw Error('C5 actual binding unavailable');
    const actual = driver.capturedBinding();
    if (referenceFields.some(key => actual[key] !== binding![key])) throw Error('C5 actual reference changed');
    return binding; };
  const pins: BridgePins = { instance: first.instance, candidateSha256: first.candidate_sha256, elfSha256: first.elf_sha256,
    genesis: first.genesis, program: first.program, origin: first.web_url, knownWallets: [first.admin, first.buyer] };
  // Fixed stage labels only; never inspect or print private payloads.
  let authDiagnosticActive = false, lastAuthDiagnosticStage: string | undefined;
  let authDiagnosticTimer: ReturnType<typeof setTimeout> | undefined, authDiagnosticGeneration = 0;
  let authPendingDiagnostics = 0;
  // FP-080: request counts by method and path only, for the auth and journal hang
  // observations; no URL, header, body or error text is kept or printed.
  const apiRequests = { challengeSent: 0, challengeDone: 0, challengeFailed: 0, failed: 0, aborted: 0 };
  let authHangTimer: ReturnType<typeof setTimeout> | undefined, authHangDetails = 0;
  let authRequestsBefore = { ...apiRequests };
  // The last challenge capture step the adapter reached in this sign-in (closed names).
  let authCaptureStage: 'none' | 'request' | 'response' | 'finished' | 'body' | 'sdk' = 'none';
  // Closed tags for what the page sent since this sign-in began.
  const authRequestTags = () => {
    const before = authRequestsBefore;
    const challenge = apiRequests.challengeFailed > before.challengeFailed ? 'failed'
      : apiRequests.challengeDone > before.challengeDone ? 'done'
        : apiRequests.challengeSent > before.challengeSent ? 'pending' : 'none';
    return 'FP005_NORMAL_AUTH_NODE STAGE=auth-challenge-' + challenge + '\n'
      + (apiRequests.failed > before.failed ? 'FP005_NORMAL_AUTH_NODE STAGE=auth-api-request-failed\n' : '')
      + (apiRequests.aborted > before.aborted ? 'FP005_NORMAL_AUTH_NODE STAGE=auth-api-request-aborted\n' : '');
  };
  // Closed state of the Sign-in button, settled within about 1 s.
  const signInButtonState = (page: Page): Promise<'absent' | 'disabled' | 'enabled' | 'unknown'> => {
    const signIn = page.getByRole('button', { name: 'Sign in with wallet', exact: true });
    let timer: ReturnType<typeof setTimeout> | undefined;
    return Promise.race([
      signIn.count().then(async count => count === 0 ? 'absent' as const
        : await signIn.first().isDisabled({ timeout: 500 }) ? 'disabled' as const : 'enabled' as const),
      new Promise<'unknown'>(resolve => { timer = setTimeout(() => resolve('unknown'), 1000); }),
    ]).catch(() => 'unknown' as const).finally(() => clearTimeout(timer));
  };
  const stopAuthDiagnosticTimer = () => {
    authDiagnosticGeneration++;
    if (authDiagnosticTimer !== undefined) clearTimeout(authDiagnosticTimer);
    if (authHangTimer !== undefined) clearTimeout(authHangTimer);
    authDiagnosticTimer = undefined; authHangTimer = undefined;
  };
  const watchPendingAuth = (page: Page) => {
    stopAuthDiagnosticTimer();
    const generation = authDiagnosticGeneration;
    authRequestsBefore = { ...apiRequests }; authCaptureStage = 'none';
    // Diagnostic only: this neither expires a request nor changes its outcome.
    // Inside the 4096-byte stderr cap: sixteen two-line observations (~1.6 KB),
    // two FP-080 auth hangs (~0.5 KB), the one refusal of the run with its
    // deadline and capture-step tags and error line (~0.45 KB), six select
    // markers (~0.25 KB) and the tenth buy's two send tags (~0.1 KB, every run)
    // leave ~1.2 KB for Node warnings and the other tags written at refusal.
    // FP-080: a sign-in still pending after 30 s is a hang, not a slow host; only
    // the first two hangs per process print the request and button state.
    if (authHangDetails < 2) authHangTimer = setTimeout(() => {
      if (!authDiagnosticActive || generation !== authDiagnosticGeneration || authHangDetails >= 2) return;
      authHangDetails++;
      try {
        process.stderr.write((lastAuthDiagnosticStage !== undefined ? 'FP005_NORMAL_AUTH_NODE STAGE=' + lastAuthDiagnosticStage + '\n' : '')
          + authRequestTags());
      } catch { /* diagnostic only */ }
      void signInButtonState(page).then(state => {
        if (!authDiagnosticActive || generation !== authDiagnosticGeneration) return;
        try { process.stderr.write('FP005_NORMAL_AUTH_NODE STAGE=auth-sign-in-' + state + '\n'); }
        catch { /* diagnostic only */ }
      });
    }, 30_000);
    if (authPendingDiagnostics >= 16) return;
    authDiagnosticTimer = setTimeout(() => {
      if (!authDiagnosticActive || generation !== authDiagnosticGeneration) return;
      authPendingDiagnostics++;
      const stage = lastAuthDiagnosticStage;
      try { if (stage !== undefined) process.stderr.write('FP005_NORMAL_AUTH_NODE STAGE=' + stage + '\n'); }
      catch { /* diagnostic only */ }
      void page.getByRole('alert').filter({ hasText: copy.walletSignInUnavailable }).count().then(count => {
        if (!authDiagnosticActive || generation !== authDiagnosticGeneration) return;
        try { process.stderr.write('FP005_NORMAL_AUTH_NODE STAGE=' + (count ? 'auth-ui-unavailable' : 'auth-ui-no-refusal') + '\n'); }
        catch { /* diagnostic only */ }
      }).catch(() => { /* diagnostic only */ });
    }, 5000);
  };
  const authDiagnostic = (stage: 'auth-entry' | 'auth-ui-selection' | 'auth-ui-sign-in' | 'auth-await-capture' | 'auth-capture-ready' | 'auth-root-callback' | 'auth-prepared-sent' | 'auth-await-arm' | 'auth-armed-sent' | 'auth-await-private-arm' | 'auth-private-arm-ready' | 'auth-dispatch' | 'auth-sign-request' | 'auth-terminal' | 'auth-session-ui' | 'auth-session-ready' | 'auth-step-done' | 'auth-c5-refusal') => {
    if (!authDiagnosticActive) return;
    if (stage !== 'auth-c5-refusal') { lastAuthDiagnosticStage = stage; return; }
    try {
      if (lastAuthDiagnosticStage !== undefined) process.stderr.write('FP005_NORMAL_AUTH_NODE STAGE=' + lastAuthDiagnosticStage + '\n');
      // FP-080: once per process (the run ends here), outside the hang slots.
      process.stderr.write(authRequestTags() + 'FP005_NORMAL_AUTH_NODE STAGE=' + stage + '\n');
    } catch { /* diagnostic only */ }
  };
  let selectedAdapter: BrowserWalletAdapter | undefined, selectedAuthCapture: AuthCapturePermit | undefined;
  let authWait: { capture: AuthCapturePermit; resolve: (result: SigningResult) => void; reject: (error: Error) => void } | undefined;
  let channelFailed = false;
  const fail = () => {
    if (channelFailed) return;
    channelFailed = true;
    owner.uncertain('unknown');
    selectedAdapter?.cancel('unknown-terminal');
    authWait?.reject(Error('Actual browser action UNKNOWN'));
    // This C5 process owns fd0. Abort its existing nonblocking read loop once;
    // the outer catch then closes the captured browser and Vite.
    try { c2Close(0); } catch { /* already closed */ }
  };
  const waitForTransport = async () => { const deadline = Date.now() + 2000;
    while (transport.state() !== 'awaiting') { requireGuard(Date.now() < deadline && owner.state() !== 'poisoned', 'Actual C1 dispatch deadline'); await new Promise<void>(resolve => setTimeout(resolve, 1)); } };
  // FP-080: the reserved journal read before signing is one IndexedDB page.evaluate
  // with no bound of its own. Its refusal used to reach only the page, and Node and
  // the Root then waited on each other until the Root's deadline. Now a deadline
  // (30 s) or any refusal writes a closed tag and takes the existing UNKNOWN path
  // (fail), so Node exits at once; nothing is signed after it. The main loop then
  // ends on the closed fd 0, so its last stderr line is that read error.
  const reservedJournal = (packet: Uint8Array) => {
    const journalDeadline = createStageDeadline(30_000, 'Actual journal capture deadline', () => {
      try { process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=journal-capture-deadline\n'); } catch { /* diagnostic only */ }
      fail();
    });
    return journalDeadline.run(captureRetainedReservedJournal(current().page as Page, packet, current, first.genesis))
      .catch((error: unknown) => {
        if (!journalDeadline.expired()) {
          try { process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=journal-capture-refusal\n'); } catch { /* diagnostic only */ }
          fail();
        }
        throw error;
      });
  };
  let owner!: PublicControlOwner;
  const transport = createPrivateSignerTransport({ write });
  const guard = createSigningGuard({ pins, getTrustedBinding: current, signer: async (request, payload) => {
    owner.signingRequest(request, payload);
    if (request.op === 'sign_transaction') {
      const journal = await reservedJournal(payload);
      await owner.prepareSigningJournal(request, journal);
    }
    const terminal = await transport.signer(request, payload) as ChannelTerminal;
    owner.knownTerminal(request, terminal); return terminal;
  } });
  owner = createPublicControlOwner({ pins, guard, getTrustedBinding: current, webUrl: first.web_url, apiUrl: first.api_url, rpcUrl: first.rpc_url,
    publishSelectedTransaction: async frame => { await write(encodeRetainedControl(frame)); },
    captureSelectedJournal: packet => reservedJournal(packet),
    captureSelectedAuth: async () => {
      authDiagnostic('auth-ui-selection');
      requireGuard(selectedAdapter !== undefined, 'Actual SDK wallet realm unavailable');
      const page = current().page as Page;
      // Re-authentication uses the actual existing session UI. Scheduled role
      // actions never assume that switching the same account logged it out.
      const signOut = page.getByRole('button', { name: 'Sign out', exact: true });
      if (await signOut.count()) await signOut.click({ timeout: 2000 });
      authDiagnostic('auth-ui-sign-in');
      await page.getByRole('button', { name: 'Sign in with wallet', exact: true }).waitFor({ state: 'visible', timeout: 2000 });
      void page.getByRole('button', { name: 'Sign in with wallet', exact: true }).click({ timeout: 2000 }).catch(fail);
      authDiagnostic('auth-await-capture');
      // FP-080: the challenge capture after the click gets 35 s of its own: above
      // the SDK's own 30 s challenge timeout, far above a green sign-in (Root auth
      // phase median 0.6 s, max 5.3 s, n=14) and well inside the Root's 180 s.
      const adapter = selectedAdapter;
      const captureDeadline = createStageDeadline(35_000, 'Actual auth capture deadline', () => {
        try { process.stderr.write('FP005_NORMAL_AUTH_NODE STAGE=auth-capture-deadline\nFP005_NORMAL_AUTH_NODE STAGE=auth-capture-at-' + authCaptureStage + '\n'); }
        catch { /* diagnostic only */ }
        adapter.cancel('timeout');
      });
      const capture = await captureDeadline.run(adapter.selectedAuthCapture()).catch(async (error: unknown) => {
        // The browser is still alive here: record the state the click left the button in.
        if (captureDeadline.expired()) {
          const state = await signInButtonState(page);
          try { process.stderr.write('FP005_NORMAL_AUTH_NODE STAGE=auth-sign-in-' + state + '\n'); } catch { /* diagnostic only */ }
        }
        throw error;
      });
      requireGuard(typeof capture.challengeId === 'string', 'Actual B2 challenge identity');
      authDiagnostic('auth-capture-ready');
      selectedAuthCapture = capture; return { challengeId: capture.challengeId, capture };
    } });
  owner.beginBrowserBootstrap(first);
  const header = { schema: 'fp005-public-control/v1' as const, instance: first.instance, root_nonce: first.root_nonce, context_sha256: first.context_sha256 };
  const checkHeader = (frame: PublicBrowserControl) => requireGuard(frame.instance === header.instance && frame.root_nonce === header.root_nonce && frame.context_sha256 === header.context_sha256, 'C5 physical channel correlation');
  const decode = async (): Promise<PublicControlFrame> => { const frame = decodePublicControl(await readFrame());
    if (c5WireKeys(frame.phase)) checkHeader(frame as PublicBrowserControl); return frame; };
  let registration: RootChildRegisteredAck | undefined;
  try {
    const config = await decode(); requireGuard(config.phase === 'configure_browser', 'C5 configure phase');
    const publicBytes = decodeBase64(config.public_pins_base64!, 4096), pinBytes = decodeBase64(config.browser_pin_base64!, 4096);
    const publicPins = JSON.parse(Buffer.from(publicBytes).toString('utf8')) as BrowserVitePins;
    const browserExecutable = JSON.parse(Buffer.from(pinBytes).toString('utf8')) as PublicBrowserExecutablePin;
    const profile = publicPins.config.profile as { rpcUrl?: unknown };
    requireGuard(profile.rpcUrl === first.rpc_url && publicPins.validatorOrigin + '/' === first.rpc_url, 'C5 exact selected native RPC');
    requireGuard(Buffer.from(JSON.stringify(publicPins)).equals(Buffer.from(publicBytes)) && Buffer.from(JSON.stringify(browserExecutable)).equals(Buffer.from(pinBytes)), 'C5 canonical public config');
    driver = createBrowserCustodyDriver({ control: owner, pins: publicPins, browserExecutable,
      armNativeCensus: async () => { const armed = await decode(); requireGuard(armed.phase === 'census_armed', 'C5 census before launch'); return armed as BeforeBrowserLaunchAck; },
      registerActualChild: async (child, proposal) => {
        requireGuard(child.pid !== undefined && proposal.pid === String(child.pid), 'C5 captured Child proposal');
        await write(encodeRetainedControl(proposal)); const ack = await decode(); requireGuard(ack.phase === 'child_registered', 'C5 registration phase');
        registration = ack as RootChildRegisteredAck; return registration;
      } });
    await driver.startSelectedVite();
    await write(encodeRetainedControl({ ...header, phase: 'vite_ready', config_sha256: c2Digest(publicBytes) }));
    await driver.beforeLaunch(); await driver.launchAndRegister(); await driver.connectSelectedBrowser();
    const refs = driver.capturedBinding();
    requireGuard(registration !== undefined && publicPins.webOrigin === first.web_url, 'C5 selected refs binding');
    const { randomBytes } = await import('node:crypto');
    binding = Object.freeze({ ...refs, origin: first.web_url, navigationGeneration: '1', documentNonce: randomBytes(32).toString('hex'), walletEpoch: '1', wallet: first.admin });
    await write(encodeRetainedControl({ ...header, phase: 'browser_ready', census_nonce: registration.census_nonce, pid: registration.pid }));
    const confirm = await decode(); requireGuard(confirm.phase === 'confirm_browser_ready' && confirm.census_nonce === registration.census_nonce && confirm.pid === registration.pid, 'C5 Root confirm ready');
    owner.browserReferencesReady();
    const page = refs.page as Page, context = refs.context as BrowserContext;
    {
      // FP-080: aborts (a reload cancelling polls, an SDK request timeout) are
      // counted apart from other API failures; only the counts are kept.
      const path = (url: string) => { try { return new URL(url).pathname; } catch { return ''; } };
      const challenge = (request: { method(): string; url(): string }) =>
        request.method() === 'POST' && path(request.url()) === '/v1/auth/challenge';
      page.on('request', request => { if (challenge(request)) apiRequests.challengeSent++; });
      page.on('requestfinished', request => { if (challenge(request)) apiRequests.challengeDone++; });
      page.on('requestfailed', request => {
        if (challenge(request)) apiRequests.challengeFailed++;
        if (!path(request.url()).startsWith('/v1/')) return;
        if (request.failure()?.errorText === 'net::ERR_ABORTED') apiRequests.aborted++; else apiRequests.failed++;
      });
    }
    const realm = await installRetainedPageWallet({ selected: { browser: refs.browser, context, page, mainFrame: refs.mainFrame },
      pins, apiOrigin: first.api_url, getTrustedBinding: current,
      commitBinding: change => { binding = Object.freeze({ ...current(), ...change }); }, guard, channel: transport,
      awaitRootAuthResult: capture => {
        authDiagnostic('auth-root-callback');
        requireGuard(authWait === undefined, 'One actual auth callback');
        return new Promise<SigningResult>((resolve, reject) => { authWait = { capture, resolve, reject }; });
      },
      captureTransaction: (source, packet, permit) => owner.captureTransaction(source, packet, permit),
      transactionDone: async actual => { await write(encodeRetainedControl(owner.transactionDone(actual))); },
      uncertain: () => owner.uncertain('unknown'),
      expectedClose: () => driver!.state() === 'closing' || driver!.state() === 'closed',
      captureStage: stage => { authCaptureStage = stage; },
    });
    selectedAdapter = realm.adapter;
    const preparationTags=new Set(['session','binding','scope','journal','api','native'].map(stage=>'FP005_NORMAL_LIFECYCLE_NODE STAGE=prepare-refusal-'+stage)
      .concat(['handle','request','retention','session','transport','response'].map(stage=>'FP005_NORMAL_LIFECYCLE_NODE STAGE=sdk-prepare-refusal-'+stage)));
    page.on('console',message=>{const tag=message.text();if(preparationTags.has(tag))process.stderr.write(tag+'\n');});
    await write(encodeRetainedControl(owner.refreshReadyBinding()));
    const c5Header = { schema: 'fp005-public-control/v1' as const, instance: first.instance, root_nonce: first.root_nonce, context_sha256: first.context_sha256 };
    const selectedFences = () => { const b = current(); return { navigation_generation: b.navigationGeneration,
      document_nonce: b.documentNonce, wallet_epoch: b.walletEpoch, wallet: b.wallet }; };
    let close: PublicBrowserControl, uiAction: Promise<unknown> | undefined;
    const sdkRequests = new Set<string>();
    const observationRequests = new Set<string>();
    let resultSvgSelection: Readonly<{ marketId: string; marketAddress: string; wallet: string }> | undefined;
    let visualCaptureUsed = false;
    for (;;) {
      const selected = await decode();
      if (selected.phase === 'drive_auth') {
        authDiagnosticActive = true; lastAuthDiagnosticStage = undefined;
        watchPendingAuth(page);
        authDiagnostic('auth-entry');
        await write(encodeRetainedControl(await owner.driveAuth(selected)));
        authDiagnostic('auth-prepared-sent');
        authDiagnostic('auth-await-arm');
        const armBytes = await readFrame(), arm = decodePublicControl(armBytes);
        requireGuard(arm.phase === 'auth_armed', 'Actual auth root arm');
        await write(encodeRetainedControl(owner.armAuth(arm)));
        authDiagnostic('auth-armed-sent');
        authDiagnostic('auth-await-private-arm');
        const ack = await readFrame(); requireGuard(Buffer.from(ack).equals(Buffer.from(armBytes)), 'Actual auth private arm ACK');
        authDiagnostic('auth-private-arm-ready');
        readFrame.beforePrivateTerminal();
        authDiagnostic('auth-dispatch');
        const pendingAuth = owner.dispatchArmedAuth();
        await waitForTransport();
        authDiagnostic('auth-sign-request');
        while (transport.state() === 'awaiting') transport.receive(await readFrame(true));
        const result = await pendingAuth;
        authDiagnostic('auth-terminal');
        requireGuard(authWait !== undefined && authWait.capture === selectedAuthCapture, 'Actual pending auth callback identity');
        authWait.resolve(result); authWait = undefined;
        authDiagnostic('auth-session-ui');
        try { await waitRetainedAuthSessionUi(page, current().wallet, { admin: first.admin, buyer: first.buyer }); }
        catch (error) {
          if (current().wallet === first.buyer) {
            try {
              for (const tag of await Promise.race([retainedClaimReviewTags(page),
                new Promise<string[]>(resolve => setTimeout(() => resolve(['sign-state-unknown']), 2000))]))
                process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=' + tag + '\n');
            } catch { /* diagnostic only */ }
          }
          throw error;
        }
        authDiagnostic('auth-session-ready');
        await write(encodeRetainedControl(owner.stepDone(result))); selectedAuthCapture = undefined;
        authDiagnostic('auth-step-done'); authDiagnosticActive = false; stopAuthDiagnosticTimer();
        continue;
      }
      requireGuard(c5WireKeys(selected.phase) !== undefined, 'Actual retained C5 command');
      const browserFrame = selected as PublicBrowserControl;
      requireGuard(browserFrame.census_nonce === registration.census_nonce && browserFrame.pid === registration.pid, 'C5 retained-session correlation');
      if (browserFrame.phase === 'sdk_prepare') {
        requireGuard((owner.state() === 'ready' && uiAction === undefined
          || owner.state() === 'await_action_arm' && uiAction !== undefined)
          && transport.state() !== 'awaiting' && authWait === undefined,
          'Root SDK retained idle or exact unsigned-before-arm owner');
        await write(encodeRetainedControl(await rootSdkUnsignedFrame(browserFrame, sdkRequests, c5Header)));
        continue;
      }
      if (browserFrame.phase === 'resume_journal' || browserFrame.phase === 'export_share_svg' || browserFrame.phase === 'capture_visual') {
        requireGuard(owner.state() === 'ready' && transport.state() !== 'awaiting' && authWait === undefined && uiAction === undefined
          && hex64.test(browserFrame.observation_nonce!) && !observationRequests.has(browserFrame.observation_nonce!), 'Idle one-use retained observation');
        observationRequests.add(browserFrame.observation_nonce!);
        const observe = (kind: RetainedObservationKind, bytes: Buffer) => sendRetainedObservation(browserFrame, kind, bytes, c5Header, write, decode);
        if (browserFrame.phase === 'resume_journal') {
          // FP-080: the last closed stage is printed when the recovery fails (the
          // run then ends). No stage may go 60 s without progress: a green journal
          // takes 2.9 s (median, max 6.0 s, n=14), and the longest stage (user
          // 'checked': Activity, drawer, row, Check status, durable progress)
          // chains bounded waits of about 50 s. Waits for the Root's observation
          // ACKs are held outside that window because the Root bounds them itself.
          let journalStage = 'before';
          const failedBefore = apiRequests.failed;
          const report = (outcome: 'deadline' | 'timeout' | 'refusal') => {
            try {
              process.stderr.write('FP005_NORMAL_JOURNAL_NODE STAGE=' + journalStage + '\nFP005_NORMAL_JOURNAL_NODE STAGE=' + outcome + '\n'
                + (apiRequests.failed > failedBefore ? 'FP005_NORMAL_JOURNAL_NODE STAGE=api-request-failed\n' : ''));
            } catch { /* diagnostic only */ }
          };
          const stageDeadline = createStageDeadline(60_000, 'Actual journal stage deadline', () => report('deadline'));
          await stageDeadline.run(resumeRetainedJournal(page, browserFrame, current, first.genesis, async () => {
            await realm.adapter.installRealm({ context, page, frame: page.mainFrame() }); owner.refreshReadyBinding();
            if (await page.getByRole('button', { name: 'Connect Flashpoint local RAM wallet', exact: true }).count())
              await page.getByRole('button', { name: 'Connect Flashpoint local RAM wallet', exact: true }).click({ timeout: 2000 });
          }, (kind, bytes) => stageDeadline.hold(() => observe(kind, bytes)), stage => { journalStage = stage; stageDeadline.stage(); }))
            .catch(error => {
              if (!stageDeadline.expired()) report(error instanceof Error && error.name === 'TimeoutError' ? 'timeout' : 'refusal');
              throw error;
            });
          requireGuard(transport.state() !== 'awaiting' && owner.state() === 'ready', 'Journal recovery cannot issue C1');
          await write(encodeRetainedControl({ ...c5Header, phase: 'journal_resumed', census_nonce: registration.census_nonce, pid: registration.pid,
            observation_nonce: browserFrame.observation_nonce, journal_id: browserFrame.journal_id, ...selectedFences() }));
        } else if (browserFrame.phase === 'export_share_svg') {
          // Closed stage names only; no DOM, error text or wallet data reaches stderr.
          // FP-080: page.evaluate and count() calls here have no bound of their own.
          // Each stage gets 45 s, 90 s where its own Playwright bound is long
          // (profile data 75 s, share 20 s loop plus a 30 s default isEnabled, metadata
          // probe fetch 45 s, download-equal two 30 s defaults); Root ACKs are held outside.
          const svgDeadline = createStageDeadline(45_000, 'Actual SVG stage deadline', () => { /* the catch below prints the stage */ });
          let svgStage = 'begin'; const svgAt = (stage: string) => {
            svgStage = stage; svgDeadline.stage(['profile-data', 'share', 'share-disabled-metadata', 'download-equal'].includes(stage) ? 90_000 : undefined);
          };
          try {
            await svgDeadline.run((async () => {
              if (browserFrame.card_label === 'Result card') await openRetainedResultCard(page, browserFrame.market_id!, browserFrame.market_address!, current, svgAt);
              if (browserFrame.card_label === "I'm in card") requireGuard(browserFrame.market_address === '' && browserFrame.market_id === '', 'Purchase card has no native completed position');
              await captureRetainedSvgDownload(page, browserFrame.card_label!, current,
                (kind, bytes) => svgDeadline.hold(() => observe(kind, bytes)), svgAt);
            })());
          } catch (error) {
            try { process.stderr.write('FP005_NORMAL_SVG_NODE STAGE=' + svgStage + ' RESULT=' + (error instanceof Error && error.name === 'TimeoutError' ? 'timeout' : 'refusal') + '\n'); } catch { /* diagnostic only */ }
            throw error;
          }
          requireGuard(transport.state() !== 'awaiting' && owner.state() === 'ready', 'SVG observation cannot issue C1');
          if (browserFrame.card_label === 'Result card') resultSvgSelection = Object.freeze({ marketId: browserFrame.market_id!,
            marketAddress: browserFrame.market_address!, wallet: current().wallet });
          await write(encodeRetainedControl({ ...c5Header, phase: 'svg_exported', census_nonce: registration.census_nonce, pid: registration.pid,
            observation_nonce: browserFrame.observation_nonce, card_label: browserFrame.card_label,
            market_address: browserFrame.market_address, market_id: browserFrame.market_id }));
        } else {
          requireGuard(!visualCaptureUsed && resultSvgSelection !== undefined && browserFrame.market_id === resultSvgSelection.marketId
            && browserFrame.market_address === resultSvgSelection.marketAddress && browserFrame.wallet === resultSvgSelection.wallet
            && browserFrame.wallet === first.buyer, 'Visual selection follows verified actual Result SVG');
          visualCaptureUsed = true;
          await captureRetainedVisual(page, browserFrame, current, first.web_url, async () => {
            await realm.adapter.installRealm({ context, page, frame: page.mainFrame() }); owner.refreshReadyBinding();
            const connect = page.getByRole('button', { name: 'Connect Flashpoint local RAM wallet', exact: true });
            if (await connect.count()) await connect.click({ timeout: 10_000 });
          }, observe);
          requireGuard(transport.state() !== 'awaiting' && owner.state() === 'ready', 'Visual observation cannot issue C1');
          await write(encodeRetainedControl({ ...c5Header, phase: 'visual_captured', census_nonce: registration.census_nonce, pid: registration.pid,
            observation_nonce: browserFrame.observation_nonce, market_id: browserFrame.market_id,
            market_address: browserFrame.market_address, wallet: browserFrame.wallet }));
        }
        continue;
      }
      if (browserFrame.phase === 'browser_health') {
        requireGuard(owner.state() === 'ready', 'C5 pending control cannot issue healthy'); current(); driver.capturedBinding();
        await write(encodeRetainedControl({ ...c5Header, phase: 'browser_healthy', census_nonce: registration.census_nonce, pid: registration.pid }));
      } else if (browserFrame.phase === 'select_wallet') {
        requireGuard(owner.state() === 'ready', 'Wallet switch during pending action');
        const account = realm.accounts.find(a => a.address === browserFrame.wallet); requireGuard(account !== undefined, 'Root selected known wallet');
        // FP-080: realm install (page.evaluate) and the Connect count have no bound of
        // their own; a green switch takes under 1.7 s (n=12).
        let walletStage: 'wallet-install' | 'wallet-connect' = 'wallet-install';
        const walletDeadline = createStageDeadline(30_000, 'Actual select stage deadline', () => {
          try { process.stderr.write('FP005_NORMAL_SELECT_NODE STAGE=' + walletStage + '\nFP005_NORMAL_SELECT_NODE STAGE=deadline\n'); }
          catch { /* diagnostic only */ }
        });
        await walletDeadline.run((async () => {
          realm.adapter.switchAccount(account); await realm.adapter.installRealm({ context, page, frame: page.mainFrame() });
          owner.refreshReadyBinding();
          walletStage = 'wallet-connect'; walletDeadline.stage();
          if (await page.getByRole('button', { name: 'Connect Flashpoint local RAM wallet', exact: true }).count())
            await page.getByRole('button', { name: 'Connect Flashpoint local RAM wallet', exact: true }).click({ timeout: 2000 });
        })());
        await write(encodeRetainedControl({ ...c5Header, phase: 'wallet_selected', census_nonce: registration.census_nonce, pid: registration.pid, ...selectedFences() }));
      } else if (browserFrame.phase === 'open_market' || browserFrame.phase === 'open_buy_market' || browserFrame.phase === 'reload_browser') {
        requireGuard(owner.state() === 'ready', 'Navigation during pending action');
        const buySelect = browserFrame.phase === 'open_buy_market';
        // FP-080: realm install (page.evaluate) has no bound of its own. Each stretch
        // gets 30 s, above its 10 s Playwright bounds; readiness keeps its own 120 s
        // chain-backed bound plus its failure classification under a 135 s window
        // (green buy select 7.4-14.8 s, n=8).
        let selectLast = 'buy-begin';
        const selectDeadline = createStageDeadline(30_000, 'Actual select stage deadline', () => {
          try { process.stderr.write('FP005_NORMAL_SELECT_NODE STAGE=' + selectLast + '\nFP005_NORMAL_SELECT_NODE STAGE=deadline\n'); }
          catch { /* diagnostic only */ }
        });
        const selectStage = (stage: string, windowMs?: number) => {
          selectLast = stage; selectDeadline.stage(windowMs);
          if (!buySelect || selectMarkerCount >= 6) return;
          const tag = retainedSelectNodeTag(stage);
          if (tag !== null) { selectMarkerCount++; try { process.stderr.write(tag + '\n'); } catch { /* diagnostic only */ } }
        };
        await selectDeadline.run((async () => {
          selectStage('buy-begin'); selectStage('goto');
          if (browserFrame.phase !== 'reload_browser') { requireGuard(hex64.test(browserFrame.market_id!), 'Selected market path');
            await page.goto(first.web_url + '/markets/' + browserFrame.market_id, { waitUntil: 'domcontentloaded', timeout: 10_000 }); }
          else await page.reload({ waitUntil: 'domcontentloaded', timeout: 10_000 });
          selectStage('realm-install');
          await realm.adapter.installRealm({ context, page, frame: page.mainFrame() }); owner.refreshReadyBinding();
          selectStage('connect');
          await page.getByRole('button', { name: 'Connect Flashpoint local RAM wallet', exact: true }).click({ timeout: 10_000 });
          if (browserFrame.phase !== 'reload_browser') {
            // Root services the same API while awaiting this ACK. The buy-only
            // phase also waits for current chain-backed ticket state before Original.
            try {
              selectStage('readiness', 135_000);
              if (browserFrame.phase === 'open_buy_market')
                await waitForRetainedBuyMarketReadiness(page, first.web_url, browserFrame.market_id!);
              else await waitForRetainedMarketReadiness(page);
            } catch (error) {
              // Classify only known public UI states; never emit DOM or exceptions.
              try {
                const tags = ['read-selected-absent'];
                if (await page.getByText(copy.marketServiceUnavailable, { exact: true }).count()) tags.push('prepare-refusal-api');
                if (await page.getByText(copy.marketMissing, { exact: true }).count()) tags.push('read-selected-absent');
                if (await page.getByText(copy.catalogueUnverified, { exact: true }).count()
                  || await page.getByText(copy.termsChainUnverified, { exact: true }).count()) tags.push('prepare-refusal-binding');
                if (await page.getByText(copy.loadingMarkets, { exact: true }).count()) tags.push('read-run');
                for (const tag of new Set(tags)) process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=' + tag + '\n');
              } catch { /* diagnostic only */ }
              throw error;
            }
          }
        })());
        selectStage('document-ready');
        await write(encodeRetainedControl({ ...c5Header, phase: 'document_ready', census_nonce: registration.census_nonce, pid: registration.pid, ...selectedFences() }));
      } else if (browserFrame.phase === 'drive_action') {
        const diagnosticStages = new Set(['dispatch', 'owner-ready', 'run-number', 'read-run',
          'read-http-ok', 'read-http-unavailable', 'read-http-refused', 'read-response-json', 'read-response-unavailable',
          'read-selected-present', 'read-selected-absent', 'read-markets-distinct',
          'read-markets-repeated', 'intent', 'consent', 'cu-price', 'prepare', 'review', 'sign']);
        let lastDiagnosticStage = 'dispatch';
        const diagnostic = (stage: string) => {
          // Retain only a closed stage; successful actions emit nothing.
          // Refusal must not expose the exception or a response/auth payload.
          if (diagnosticStages.has(stage)) { lastDiagnosticStage = stage; return; }
          if (stage !== 'timeout' && stage !== 'refusal') return;
          try {
            process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=' + lastDiagnosticStage + '\n');
            process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=' + stage + '\n');
          } catch { /* diagnostic only */ }
        };
        diagnostic('dispatch'); owner.beginTransaction(browserFrame); diagnostic('owner-ready');
        const httpRefusals = new Set<string>();
        const observeResponse = (response: Response) => {
          const tag = actionHttpRefusalTag(response); if (tag !== null) httpRefusals.add(tag);
        };
        page.on('response', observeResponse);
        const quoteExceptionDiagnostic = quoteDiagnosticEnabled && browserFrame.action_kind === 'buy'
          ? (tag: string) => { if (closedBuyQuoteTags.has(tag))
            process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=' + tag + '\n'); }
          : undefined;
        uiAction = driveRetainedBrowserAction(page, browserFrame, first.rpc_url, diagnostic, quoteExceptionDiagnostic);
        void uiAction.then(() => { page.off('response', observeResponse); }, () => {});
        void uiAction.catch(async error => {
          page.off('response', observeResponse);
          for (const tag of httpRefusals) process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=' + tag + '\n');
          const timedOut = error instanceof Error && error.name === 'TimeoutError';
          if (timedOut && (lastDiagnosticStage === 'sign'
            || browserFrame.action_kind === 'claim' && lastDiagnosticStage === 'review')) {
            // Closed public UI state of the refused sign click; never DOM text or exceptions.
            try {
              const states = lastDiagnosticStage === 'review' ? retainedClaimReviewTags(page) : signStateTags(page, browserFrame.action_kind);
              for (const tag of await Promise.race([states,
                new Promise<string[]>(resolve => setTimeout(() => resolve(['sign-state-unknown']), 2000))]))
                process.stderr.write('FP005_NORMAL_LIFECYCLE_NODE STAGE=' + tag + '\n');
            } catch { /* diagnostic only */ }
          }
          diagnostic(timedOut ? 'timeout' : 'refusal'); fail();
        });
      } else if (browserFrame.phase === 'transaction_armed') {
        owner.armTransaction(browserFrame);
        const journalAck = await decode();
        requireGuard(journalAck.phase === 'transaction_journal_armed', 'Actual journal Root ACK before C1');
        readFrame.beforePrivateTerminal();
        owner.armSigningJournal(journalAck as PublicBrowserControl);
        await waitForTransport();
        while (transport.state() === 'awaiting') transport.receive(await readFrame(true));
        // Adapter retains the exact result through Kit packet restoration, then
        // emits transaction_done. UI/native outcome is independently checked by Root.
        await uiAction; uiAction = undefined;
      } else {
        requireGuard(browserFrame.phase === 'close_browser' && owner.state() === 'ready'
          && transport.state() !== 'awaiting' && authWait === undefined && uiAction === undefined, 'C5 explicit terminal without pending action');
        close = browserFrame; break;
      }
    }

    requireGuard(close.phase === 'close_browser', 'C5 terminal phase');
    await driver.closeOwnedBrowserAndVite();
    requireGuard(driver.state() === 'closed', 'C5 actual close state');
    await write(encodeRetainedControl({ ...header, phase: 'browser_closed', census_nonce: registration.census_nonce, pid: registration.pid, wait_kind: 'captured-child-exit-close' }));
    // No public completion, issuer/browser n, report or root/group proof here.
  } catch (error) {
    stopAuthDiagnosticTimer();
    authDiagnostic('auth-c5-refusal');
    owner.uncertain('unknown');
    if (driver && driver.state() !== 'closed') { try { await driver.abandonOwnedBrowserAndVite(); } catch { /* no receipt */ } }
    throw error;
  }
}

/** Future bounded independent artifact check consumes Root-native raw birth/
 * ancestry/group/census/wait witnesses from the same completed bundle. It must
 * correlate actual BrowserServer child, Root C2 child and all owned descendants;
 * no observed shape, signal, callback or mechanism model is sufficient. */
/** Verifies recorded bytes only. Fresh invocation provenance comes from the
 * preceding sole Root writer; this parser grants no native custody capability. */
export function requireRecordedBrowserCustody(checked:CheckedCompletedBundle):void {
  const refuse=()=>{throw Error('FP-005 recorded custody refused');};
  if(checked?.schema!=='fp005.cp6.checked/v1'||!checked.bundle)refuse();
  const bundle=checked.bundle;
  const artifact=(id:string)=>{const row=bundle.artifacts.find(row=>row.id===id);if(!row)refuse();return row!;};
  const records=['node','browser'].map(id=>{const row=bundle.cleanup.processes.find(row=>row.id===id);if(!row)refuse();return artifact(row!.receipt_artifact_id);});
  if(records[0]!.raw_base64!==records[1]!.raw_base64)refuse();
  const raw=Buffer.from(records[0]!.raw_base64,'base64');if(raw.length>8192)refuse();
  const receipt=JSON.parse(raw.toString('utf8'));
  const keys=['schema','node_pid','node_pgid','node_birth','browser_pid','browser_pgid','browser_birth','census_nonce',
    'terminal','native_waited','group_absent','stdout_eof','stderr_eof','residue_bytes','vite_closed','vite_owner','wait_kind','subtree_class','os_confinement'];
  if(!receipt||typeof receipt!=='object'||Object.keys(receipt).length!==keys.length||keys.some(key=>!(key in receipt)))refuse();
  const birthPlatforms:string[]=[],linuxBoots:string[]=[];
  for(const id of ['node','browser']){const pid=receipt[id+'_pid'],pgid=receipt[id+'_pgid'],birth=receipt[id+'_birth'];
    if(!Number.isSafeInteger(pid)||pid<=0||!Number.isSafeInteger(pgid)||pgid<=0||typeof birth!=='string')refuse();
    const parsed=c5BirthRecord(birth,String(pid));if(!parsed)refuse();
    birthPlatforms.push(parsed!.platform);if(parsed!.boot)linuxBoots.push(parsed!.boot);
  }
  if(new Set(birthPlatforms).size!==1||new Set(linuxBoots).size>1)refuse();
  if(receipt.schema!=='fp005.owned-browser-close/v1'||receipt.node_pid===receipt.browser_pid
    ||!/^[a-f0-9]{64}$/.test(receipt.census_nonce)||receipt.wait_kind!=='captured-child-exit-close'
    ||receipt.subtree_class!=='sampled-owned-absent'||receipt.os_confinement!=='UNKNOWN'
    ||receipt.vite_owner!=='node'||receipt.residue_bytes!==0
    ||['terminal','native_waited','group_absent','stdout_eof','stderr_eof','vite_closed'].some(key=>receipt[key]!==true))refuse();
  const vite=bundle.cleanup.resources.find(row=>row.id==='vite');
  if(!vite||artifact(vite.receipt_artifact_id).raw_base64!==records[0]!.raw_base64)refuse();
}

// Erased type documents actual same-owner reference, without fake constructor.
export type CapturedSameOwnerBrowserServer = BrowserServer;
// END FP005 C5 NON_ADMITTED SOURCE PORTS.

// Synthetic SDK controls; actual native/browser/signer n=0.
async function rootSdkControlInput(kind: 'buy' | 'claim'): Promise<Record<string, string>> {
  const kit = await import('@solana/kit');
  const key = (n: number) => kit.getBase58Decoder().decode(new Uint8Array(32).fill(n));
  const common = { schema: 'fp005-root-sdk-unsigned/v1', kind, program: key(1), config: key(2), mint: key(3),
    vault: key(4), event_authority: key(5), wallet: key(6), market: key(7), position: key(8),
    destination: key(9), blockhash: key(10), last_valid_height: '100', minimum_context_slot: '3' };
  return kind === 'buy' ? { ...common, native_quantity: '101', outcome: '0', gross: '1000', bps: '2000',
    epoch: '2', intent: '12'.repeat(16), referrer: '', referral_accrual: '', open_position: 'false', open_referral: 'false' }
    : { ...common, intent: '12'.repeat(16) };
}
publicControlCase('root-sdk-buy-three-exact-unsigned-packets', 'Root SDK minimum and native draft are independent of Page input', async () => {
  const input = await rootSdkControlInput('buy'), before = JSON.stringify(input);
  const result = await buildRootSdkUnsigned(Buffer.from(before));
  assert.equal(JSON.stringify(input), before);
  assert.equal(result.minimum_shares, '81'); assert.equal(result.native_quantity, '101'); assert.equal(result.root_bps, '2000');
  const kit = await import('@solana/kit'), generated = await import('../../../../clients/ts/dist/src/generated/index.js');
  const packets = ['initial_packet_base64', 'repeat_packet_base64', 'final_packet_base64'].map(key => {
    const raw = Buffer.from(result[key]!, 'base64'); assert.ok(raw.length <= 1232);
    const transaction = kit.getTransactionDecoder().decode(raw);
    assert.ok(Object.values(transaction.signatures).every(signature => signature === null));
    const compiled = kit.getCompiledTransactionMessageDecoder().decode(transaction.messageBytes);
    assert.equal(compiled.version, 'legacy'); assert.equal(compiled.staticAccounts[0], input.wallet);
    assert.equal(compiled.lifetimeToken, input.blockhash); assert.equal(compiled.instructions.length, 1);
    const buy = generated.getBuyInstructionDataDecoder().decode(compiled.instructions[0]!.data!);
    assert.equal(buy.gross, 1000n); assert.equal(buy.expectedEpoch, 2); assert.equal(buy.outcome, 0);
    assert.equal(Buffer.from(buy.clientIntentId).toString('hex'), input.intent); return buy.minShares;
  });
  assert.deepEqual(packets, [1n, 1n, 81n]);
  assert.equal(result.initial_packet_base64, result.repeat_packet_base64);
});
publicControlCase('root-sdk-buy-full-u128-remains-existing-sdk', 'no floating point or Rust minimum clone replaces SDK arithmetic', async () => {
  const input = await rootSdkControlInput('buy'); input.native_quantity = ((1n << 128n) - 1n).toString(); input.bps = '0';
  const result = await buildRootSdkUnsigned(Buffer.from(JSON.stringify(input)));
  assert.equal(result.minimum_shares, input.native_quantity);
});
publicControlCase('root-sdk-generated-setup-order-and-claim', 'Root pins generate opens/Buy or one Claim on same legacy compiler', async () => {
  const input = await rootSdkControlInput('buy'), kit = await import('@solana/kit');
  input.open_position = 'true'; input.open_referral = 'true';
  input.referrer = kit.getBase58Decoder().decode(new Uint8Array(32).fill(11));
  input.referral_accrual = kit.getBase58Decoder().decode(new Uint8Array(32).fill(12));
  const generated = await import('../../../../clients/ts/dist/src/generated/index.js');
  const decode = (packet: string) => {
    const compiled=kit.getCompiledTransactionMessageDecoder().decode(
      kit.getTransactionDecoder().decode(Buffer.from(packet, 'base64')).messageBytes);
    if (compiled.version !== 'legacy') throw Error('Root SDK setup requires the existing legacy compiler');
    return compiled;
  };
  const buy = decode((await buildRootSdkUnsigned(Buffer.from(JSON.stringify(input)))).final_packet_base64!);
  assert.equal(buy.instructions.length, 3);
  assert.deepEqual(Array.from(buy.instructions[0]!.data!), Array.from(generated.OPEN_POSITION_DISCRIMINATOR));
  assert.deepEqual(Array.from(buy.instructions[1]!.data!), Array.from(generated.OPEN_REFERRAL_ACCRUAL_DISCRIMINATOR));
  const claimInput = await rootSdkControlInput('claim');
  const claim = decode((await buildRootSdkUnsigned(Buffer.from(JSON.stringify(claimInput)))).packet_base64!);
  assert.equal(claim.version, 'legacy'); assert.equal(claim.staticAccounts[0], claimInput.wallet); assert.equal(claim.instructions.length, 1);
  assert.deepEqual(Array.from(claim.instructions[0]!.data!), Array.from(generated.SETTLE_POSITION_DISCRIMINATOR));
});
publicControlCase('root-sdk-closed-data-boundary-refusals', 'browser quote/lifetime drift or malformed DATA cannot enter compiler', async () => {
  const input = await rootSdkControlInput('buy');
  for (const extra of ['page', 'quote', 'signer', 'rpc_url', 'minimum_shares'])
    await assert.rejects(buildRootSdkUnsigned(Buffer.from(JSON.stringify({ ...input, [extra]: 'inert' }))));
  for (const [key, value] of [['gross', '01'], ['bps', '2001'], ['epoch', '4294967296'], ['native_quantity', '0'],
    ['open_referral', 'true'], ['referrer', input.wallet!], ['blockhash', '1'.repeat(33)]])
    await assert.rejects(buildRootSdkUnsigned(Buffer.from(JSON.stringify({ ...input, [key!]: value! }))));
  await assert.rejects(buildRootSdkUnsigned(Buffer.alloc(4097)));
  await assert.rejects(buildRootSdkUnsigned(Buffer.from(JSON.stringify(input).replace('"gross":"1000"', '"gross":"1000","gross":"1"'))));
});
publicControlCase('root-sdk-same-c5-nonce-frame-is-data-only', 'one-use nonce, exact input digest and original frame cap', async () => {
  const input = await rootSdkControlInput('buy'), bytes = Buffer.from(JSON.stringify(input));
  const header = { schema: 'fp005-public-control/v1' as const, instance: '11'.repeat(32), root_nonce: '22'.repeat(32), context_sha256: '33'.repeat(32) };
  const selected: PublicBrowserControl = { ...header, phase: 'sdk_prepare', census_nonce: '44'.repeat(32), pid: '9',
    sdk_nonce: '55'.repeat(32), input_base64: bytes.toString('base64') };
  const seen = new Set<string>(), reply = await rootSdkUnsignedFrame(selected, seen, header);
  assert.equal(reply.input_sha256, c2Digest(bytes)); assert.equal(reply.sdk_nonce, selected.sdk_nonce);
  assert.ok(encodePublicControl(reply).length <= 8192);
  assert.deepEqual(decodePublicControl(encodePublicControl(reply)), reply);
  await assert.rejects(rootSdkUnsignedFrame(selected, seen, header));
});

// Synthetic protocol controls only; actual journal/browser/native n=0 here.
async function runPureRetainedObservation(): Promise<void> {
  const header: PublicControlHeader = { schema: 'fp005-public-control/v1', instance: 'a'.repeat(64), root_nonce: 'b'.repeat(64), context_sha256: 'c'.repeat(64) };
  // Baseline-compatible RED: the old Result command omitted the selected market ID.
  const oldResult: PublicBrowserControl = { ...header, phase: 'export_share_svg', census_nonce: 'd'.repeat(64), pid: '1',
    observation_nonce: 'e'.repeat(64), card_label: 'Result card', market_address: goldenAuth.wallet };
  assert.throws(() => encodeRetainedControl(oldResult));
  const command = retainedControlFrame({ ...header, phase: 'export_share_svg', census_nonce: 'd'.repeat(64), pid: '1', observation_nonce: 'e'.repeat(64), card_label: 'Result card', market_address: goldenAuth.wallet, market_id: 'f'.repeat(64) });
  const cases = ['begin_ack_before_chunk', 'wrong_begin_digest', 'wrong_begin_length', 'wrong_begin_phase', 'two_chunks', 'wrong_chunk_digest', 'wrong_chunk_index', 'wrong_end_digest', 'oversize_before_write', 'constructed_order'] as const;
  let passed = 0;
  for (const id of cases) {
    const writes: PublicBrowserControl[] = [];
    let latest: PublicBrowserControl | undefined;
    const write = async (raw: Uint8Array) => { const frame = decodePublicControl(raw) as PublicBrowserControl; latest = frame; writes.push(frame); };
    let reads = 0;
    const read = async (): Promise<PublicControlFrame> => {
      if (id === 'begin_ack_before_chunk' && reads++ === 0) assert.equal(writes.length, 1, 'Strict one-frame pipe requires begin ACK before first chunk');
      assert.ok(latest); const common = { ...header, census_nonce: command.census_nonce!, pid: command.pid!, observation_nonce: command.observation_nonce!, artifact_kind: 'svg_download' };
      if (latest.phase === 'observation_begin') return retainedControlFrame({ ...common, phase: id === 'wrong_begin_phase' ? 'observation_done' : 'observation_begin_ack',
        artifact_length: id === 'wrong_begin_length' ? '4999' : latest.artifact_length!, artifact_sha256: id === 'wrong_begin_digest' ? 'f'.repeat(64) : latest.artifact_sha256!, chunk_count: latest.chunk_count! });
      if (latest.phase === 'observation_chunk') return retainedControlFrame({ ...common, phase: 'observation_ack',
        chunk_index: id === 'wrong_chunk_index' ? '63' : latest.chunk_index!, chunk_sha256: id === 'wrong_chunk_digest' ? 'f'.repeat(64) : latest.chunk_sha256! });
      assert.equal(latest.phase, 'observation_end');
      return retainedControlFrame({ ...common, phase: 'observation_done', artifact_length: latest.artifact_length!,
        artifact_sha256: id === 'wrong_end_digest' ? 'f'.repeat(64) : latest.artifact_sha256!, chunk_count: latest.chunk_count! });
    };
    if (id === 'constructed_order') {
      const raw = encodeRetainedControl({ ...header, phase: 'export_share_svg', census_nonce: 'd'.repeat(64), pid: '1', observation_nonce: 'e'.repeat(64), card_label: 'Result card', market_address: goldenAuth.wallet, market_id: 'f'.repeat(64) });
      assert.deepEqual(Object.keys(decodePublicControl(raw)), c2Keys('export_share_svg'));
      assert.throws(() => encodeRetainedControl({ ...command, market_id: undefined }));
      assert.throws(() => encodeRetainedControl({ ...command, market_id: '' }));
      assert.throws(() => encodeRetainedControl({ ...command, market_id: '0'.repeat(63) }));
      assert.throws(() => encodePublicControl({ ...header, phase: 'export_share_svg', census_nonce: 'd'.repeat(64), pid: '1', observation_nonce: 'e'.repeat(64), card_label: 'Result card', market_address: goldenAuth.wallet, market_id: 'f'.repeat(64) }));
    } else if (id === 'two_chunks' || id === 'begin_ack_before_chunk') {
      await sendRetainedObservation(command, 'svg_download', Buffer.alloc(5000, 7), header, write, read);
      assert.deepEqual(writes.map(frame => frame.phase), ['observation_begin', 'observation_chunk', 'observation_chunk', 'observation_end']);
      assert.deepEqual(writes.filter(frame => frame.phase === 'observation_chunk').map(frame => decodeBase64(frame.chunk_base64!, 4096).length), [4096, 904]);
    } else {
      await assert.rejects(sendRetainedObservation(command, 'svg_download', Buffer.alloc(id === 'oversize_before_write' ? 262145 : 5000, 7), header, write, read));
      if (id === 'oversize_before_write') assert.equal(writes.length, 0);
      if (id.startsWith('wrong_begin_')) assert.deepEqual(writes.map(frame => frame.phase), ['observation_begin']);
      if (id === 'wrong_chunk_digest' || id === 'wrong_chunk_index') assert.equal(writes.filter(frame => frame.phase === 'observation_chunk').length, 1);
    }
    passed++; process.stdout.write('PASS c5-retained-observation-' + id + '\n');
  }
  const visual = retainedControlFrame({ ...header, phase: 'capture_visual', census_nonce: 'd'.repeat(64), pid: '1',
    observation_nonce: 'f'.repeat(64), market_id: '1'.repeat(64), market_address: goldenAuth.wallet, wallet: goldenAuth.wallet });
  assert.throws(() => encodeRetainedControl({ ...visual, market_id: '' }));
  assert.throws(() => encodeRetainedControl({ ...visual, wallet: 'bad' }));
  passed++; process.stdout.write('PASS c5-visual-selected-command\n');
  assert.deepEqual((['profile', 'home', 'market'] as const).map(retainedVisualReadinessBranch),
    ['resolved-history', 'settled-root-row', 'resolved-market-result']);
  assert.throws(() => retainedVisualReadinessBranch('purchase-radio' as RetainedVisualRoute));
  assert.equal(visualBoxInViewport({ x: 10, y: 900, width: 100, height: 30 }, 390, 844), false);
  assert.equal(visualBoxInViewport({ x: 10, y: 790, width: 100, height: 30 }, 390, 844), true);
  assert.equal(visualBoxInViewport({ x: 10, y: 830, width: 100, height: 30 }, 390, 844), false);
  assert.equal(visualBoxInViewport(null, 390, 844), false);
  assert.equal(verifiedSelectedMarketResult('Real question?', 'open', 'Buy YES'), false);
  assert.equal(verifiedSelectedMarketResult('Real question?', 'resolved', 'Verified winning outcome is unavailable.'), false);
  assert.equal(verifiedSelectedMarketResult('Real question?', 'resolved', 'Winning outcome · Team A'), true);
  passed++; process.stdout.write('PASS c5-visual-route-readiness-and-viewport\n');
  const writes: PublicBrowserControl[] = []; let latest: PublicBrowserControl | undefined;
  const write = async (raw: Uint8Array) => { latest = decodePublicControl(raw) as PublicBrowserControl; writes.push(latest); };
  const read = async (): Promise<PublicControlFrame> => {
    assert.ok(latest);
    const common = { ...header, census_nonce: visual.census_nonce!, pid: visual.pid!, observation_nonce: visual.observation_nonce!, artifact_kind: 'png_profile_390' };
    if (latest.phase === 'observation_begin') return retainedControlFrame({ ...common, phase: 'observation_begin_ack',
      artifact_length: latest.artifact_length!, artifact_sha256: latest.artifact_sha256!, chunk_count: latest.chunk_count! });
    if (latest.phase === 'observation_chunk') return retainedControlFrame({ ...common, phase: 'observation_ack',
      chunk_index: latest.chunk_index!, chunk_sha256: latest.chunk_sha256! });
    return retainedControlFrame({ ...common, phase: 'observation_done', artifact_length: latest.artifact_length!,
      artifact_sha256: latest.artifact_sha256!, chunk_count: latest.chunk_count! });
  };
  await sendRetainedObservation(visual, 'png_profile_390', Buffer.alloc(4097, 7), header, write, read);
  assert.equal(writes.filter(frame => frame.phase === 'observation_chunk').length, 2);
  passed++; process.stdout.write('PASS c5-visual-two-acknowledged-chunks\n');
  const before = writes.length;
  await assert.rejects(sendRetainedObservation(visual, 'png_profile_390', Buffer.alloc(1048577, 7), header, write, read));
  assert.equal(writes.length, before);
  passed++; process.stdout.write('PASS c5-visual-oversize-before-write\n');
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6.c5-observation-controls/v1', evidence_class: 'model', n: cases.length + 4, passed, failed: 0, actual_browser_n: 0, actual_native_n: 0 }) + '\n');
}

// No import-time stdin, server, browser, compiler, validator, or signing startup.
const isEntry = process.argv[1] !== undefined && pathToFileURL(resolve(process.argv[1])).href === import.meta.url;
if (isEntry) {
  if (process.argv.length === 3 && process.argv[2] === '--pure-guards') {
    await runPureGuards();
  } else if (process.argv.length === 3 && process.argv[2] === '--pure-observation') {
    await runPureRetainedObservation();
  } else if (process.argv.length === 3 && process.argv[2] === '--pure-auth') {
    await runPureAuth();
  } else if (process.argv.length === 3 && process.argv[2] === '--pure-channel') {
    await runPureChannel();
  } else if (process.argv.length === 3 && process.argv[2] === '--pure-browser') {
    await runPureBrowser();
  } else if (process.argv.length === 3 && process.argv[2] === '--pure-control') {
    await runPurePublicControl();
  } else if (process.argv.length === 3 && process.argv[2] === '--pure-report') {
    await runPureReport();
  } else if (process.argv.length === 3 && process.argv[2] === '--pure-custody') {
    await runPureCustodyControls();
  } else if (process.argv.length === 3 && process.argv[2] === '--owned-browser-dependencies') {
    runOwnedChannelProbe(true);
  } else if (process.argv.length === 3 && process.argv[2] === '--owned-channel-probe') {
    runOwnedChannelProbe();
  } else {
    process.stderr.write('FP-005 NON_ADMITTED: only --pure-guards and --pure-auth are supported\n');
    process.exitCode = 2;
  }
}

// BEGIN FP005 C4 ROOT BOUNDED PUBLIC READ SOURCE.
/** Root config is an explicit closed file list. This port reads public bytes;
 * it never establishes invocation provenance, finality, custody or completion. */
export type RootPublicReadEntry = Readonly<{
  path: string; maxBytes: number; length?: number; sha256?: string;
}>;
export type RootBoundedReadPort = CompletedBundleReadPort & Readonly<{ verifyUnchanged: () => Promise<void> }>;
export type RootStaticInventoryEntry = Readonly<{
  id: string; path: string; kind: 'source' | 'binary' | 'asset' | 'input' | 'elf'; maxBytes: number;
}>;
export type RootStaticCompletedPins = Readonly<{
  inventory: readonly CompletedInventoryItem[]; canonicalInventory: Uint8Array;
  candidateCodeDigest: string; elfDigest: string; inputSha256: string;
}>;
function c4ReadRefuse(ok: unknown): asserts ok {
  if (!ok) throw Error('FP-005 C4 bounded public read refused');
}
function c4ReadPath(path: unknown, inventory = false): asserts path is string {
  c4Path(path);
  const parts = path.split('/');
  const privateParts = new Set(['wallets', 'wallet.json', 'keypairs', 'keypair.json', 'keys', 'key.json',
    'secrets', 'auth', 'auth.json', 'credentials', 'private', 'raw-private', 'id_rsa', 'id_ed25519']);
  c4ReadRefuse(!parts.some(part => privateParts.has(part.toLowerCase())
    || part.toLowerCase().includes('keypair') || part.toLowerCase().startsWith('.env')));
  c4ReadRefuse(!parts.some(part => part.startsWith('.'))
    || path === FP005_CURRENT_INVOCATION_PATH
    || (path.startsWith('.local/fp005/') && parts.slice(1).every(part => !part.startsWith('.'))));
  if (inventory) {
    const volatile = new Set(['docs', 'reports', 'handoff', 'handoff.md', 'tmp', 'logs', 'coverage']);
    c4ReadRefuse(c4FixedOfflineModelInput(path) || parts.every(part => !part.startsWith('.') && !volatile.has(part.toLowerCase())));
  }
}
type C4FileStat = import('node:fs').BigIntStats;
function c4SameFile(a: C4FileStat, b: C4FileStat): boolean {
  return a.dev === b.dev && a.ino === b.ino && a.mode === b.mode && a.nlink === b.nlink
    && a.size === b.size && a.mtimeNs === b.mtimeNs && a.ctimeNs === b.ctimeNs;
}
/** Captures identities after Root's completed output. Unrelated directory
 * contents need not stay frozen; each selected directory identity must. */
export async function createRootBoundedReadPort(root: string,
  entries: readonly RootPublicReadEntry[]): Promise<RootBoundedReadPort> {
  const fs = await import('node:fs/promises');
  const { constants } = await import('node:fs');
  const { isAbsolute, resolve: resolvePath, join } = await import('node:path');
  c4ReadRefuse(typeof root === 'string' && isAbsolute(root) && resolvePath(root) === root
    && await fs.realpath(root) === root && Array.isArray(entries) && entries.length > 0);
  const parents = new Map<string, C4FileStat>();
  const identities = new Set<string>();
  const files = new Map<string, Readonly<{ entry: RootPublicReadEntry; stat: C4FileStat }>>();
  const digests = new Map<string, string>();
  for (const supplied of entries) {
    c4ReadRefuse(supplied !== null && typeof supplied === 'object' && !Array.isArray(supplied));
    c4ReadRefuse(Object.keys(supplied).every(key => ['path', 'maxBytes', 'length', 'sha256'].includes(key))
      && Object.hasOwn(supplied, 'path') && Object.hasOwn(supplied, 'maxBytes'));
    const entry = Object.freeze({ ...supplied });
    c4ReadPath(entry.path);
    c4ReadRefuse(!files.has(entry.path) && Number.isSafeInteger(entry.maxBytes) && entry.maxBytes > 0);
    if (entry.path === FP005_CURRENT_INVOCATION_PATH) c4ReadRefuse(entry.maxBytes <= FP005_HANDOFF_LIMIT);
    else if (entry.path.startsWith('.local/fp005/'))
      c4ReadRefuse(entry.maxBytes <= FP005_COMPLETED_BUNDLE_LIMIT);
    else if (entry.path === 'reports/fp005/local-demo.json')
      c4ReadRefuse(entry.maxBytes <= FP005_LOCAL_REPORT_LIMIT);
    else if (entry.path === 'reports/fp005/numeric-domain.json')
      c4ReadRefuse(entry.maxBytes <= FP005_PUBLIC_REPORT_LIMIT);
    if (Object.hasOwn(entry, 'sha256')) c4Digest(entry.sha256);
    if (Object.hasOwn(entry, 'length')) {
      c4Integer(entry.length); c4ReadRefuse(entry.length! <= entry.maxBytes);
    }
    let parent = root;
    for (const part of ['', ...entry.path.split('/').slice(0, -1)]) {
      if (part) parent = join(parent, part);
      const stat = await fs.lstat(parent, { bigint: true });
      c4ReadRefuse(stat.isDirectory() && !stat.isSymbolicLink());
      const previous = parents.get(parent);
      c4ReadRefuse(!previous || (previous.dev === stat.dev && previous.ino === stat.ino && previous.mode === stat.mode));
      parents.set(parent, stat);
    }
    const target = join(root, entry.path);
    c4ReadRefuse(await fs.realpath(target) === target);
    const stat = await fs.lstat(target, { bigint: true });
    c4ReadRefuse(stat.isFile() && !stat.isSymbolicLink() && stat.nlink === 1n
      && stat.size >= 0n && stat.size <= BigInt(entry.maxBytes)
      && (entry.length === undefined || stat.size === BigInt(entry.length)));
    const identity = `${stat.dev}:${stat.ino}`;
    c4ReadRefuse(!identities.has(identity));
    identities.add(identity);
    files.set(entry.path, Object.freeze({ entry, stat }));
  }
  async function checkParents(): Promise<void> {
    for (const [path, expected] of parents) {
      const actual = await fs.lstat(path, { bigint: true });
      c4ReadRefuse(actual.isDirectory() && !actual.isSymbolicLink()
        && actual.dev === expected.dev && actual.ino === expected.ino && actual.mode === expected.mode);
    }
  }
  async function readExact(path: string, captured: Readonly<{ entry: RootPublicReadEntry; stat: C4FileStat }>,
    maxBytes: number): Promise<Uint8Array> {
    const { entry, stat: expected } = captured;
    c4ReadRefuse(Number.isSafeInteger(maxBytes) && maxBytes > 0
      && maxBytes <= entry.maxBytes && expected.size <= BigInt(maxBytes));
    await checkParents();
    const target = join(root, path);
    c4ReadRefuse(await fs.realpath(target) === target);
    c4ReadRefuse(c4SameFile(await fs.lstat(target, { bigint: true }), expected));
    // A single causal control disables only this real open, preserving the API.
    const handle = await fs.open(target, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    try {
      c4ReadRefuse(c4SameFile(await handle.stat({ bigint: true }), expected));
      // Bounds and regular-file identity are checked BEFORE allocation/read.
      const bytes = Buffer.alloc(Number(expected.size));
      let offset = 0;
      while (offset < bytes.length) {
        const { bytesRead } = await handle.read(bytes, offset, Math.min(65536, bytes.length - offset), offset);
        c4ReadRefuse(bytesRead > 0); offset += bytesRead;
      }
      const tail = Buffer.alloc(1);
      c4ReadRefuse((await handle.read(tail, 0, 1, bytes.length)).bytesRead === 0);
      c4ReadRefuse(await fs.realpath(target) === target);
      c4ReadRefuse(c4SameFile(await handle.stat({ bigint: true }), expected)
        && c4SameFile(await fs.lstat(target, { bigint: true }), expected));
      await checkParents();
      return bytes;
    } finally {
      await handle.close();
    }
  }
  // Metadata alone can miss an in-place same-size rewrite on a coarse clock.
  // Pin actual bounded bytes for every listed file before exposing the port.
  for (const [path, captured] of files) {
    const digest = await c4Sha(await readExact(path, captured, captured.entry.maxBytes));
    if (captured.entry.sha256 !== undefined) c4ReadRefuse(digest === captured.entry.sha256);
    digests.set(path, digest);
  }
  async function verifyUnchanged(): Promise<void> {
    await checkParents();
    const seen = new Set<string>();
    for (const [path, captured] of files) {
      const target = join(root, path);
      c4ReadRefuse(await fs.realpath(target) === target);
      const actual = await fs.lstat(target, { bigint: true });
      c4ReadRefuse(c4SameFile(actual, captured.stat));
      const identity = `${actual.dev}:${actual.ino}`;
      c4ReadRefuse(!seen.has(identity)); seen.add(identity);
      c4ReadRefuse(await c4Sha(await readExact(path, captured, captured.entry.maxBytes)) === digests.get(path));
    }
  }
  return Object.freeze({ verifyUnchanged, readBounded: async (path: string, maxBytes: number): Promise<Uint8Array> => {
    const captured = files.get(path);
    c4ReadRefuse(captured);
    const bytes = await readExact(path, captured, maxBytes);
    const digest = await c4Sha(bytes);
    c4ReadRefuse(digest === digests.get(path)
      && (captured.entry.sha256 === undefined || digest === captured.entry.sha256));
    return bytes;
  } });
}
/** Independent recipe: definitions have no reporter SHA/length field. Hashes
 * come from explicit public Root bytes; no scan, latest, bundle or handoff pin. */
export async function deriveRootStaticCompletedPins(root: string,
  definitions: readonly RootStaticInventoryEntry[], elfId: string, inputId: string,
  currentInvocation?: string): Promise<RootStaticCompletedPins> {
  c4ReadRefuse(Array.isArray(definitions) && definitions.length > 0);
  if (currentInvocation !== undefined) c4Digest(currentInvocation);
  const ids = new Set<string>(), paths = new Set<string>();
  const entries = definitions.map(value => {
    const row = c4Object(value, ['id', 'path', 'kind', 'maxBytes']);
    c4ReadRefuse(typeof row.id === 'string' && /^[\x21-\x7e]+$/.test(row.id));
    c4ReadPath(row.path, true);
    c4ReadRefuse(['source', 'binary', 'asset', 'input', 'elf'].includes(row.kind)
      && !ids.has(row.id) && !paths.has(row.path));
    ids.add(row.id); paths.add(row.path);
    return Object.freeze({ id: row.id as string, path: row.path as string,
      kind: row.kind as RootStaticInventoryEntry['kind'], maxBytes: row.maxBytes as number });
  });
  c4ReadRefuse(entries.some(row => row.id === elfId && row.kind === 'elf')
    && entries.some(row => row.id === inputId && row.kind === 'input'));
  // Current WT sources remain direct reads. Only the two fixed aliases may
  // use the separately selected fresh NORMAL binary root; its hash/length caps
  // and the original canonical inventory identities are unchanged.
  const binaryIds = new Set(['candidate-main', 'candidate-elf']);
  if (currentInvocation !== undefined) {
    c4ReadRefuse(entries.some(row => row.id === 'candidate-main' && row.kind === 'binary'
      && row.path === 'binary/keeper-main')
      && entries.some(row => row.id === 'candidate-elf' && row.kind === 'elf'
        && row.path === 'binary/program.elf') && elfId === 'candidate-elf');
  }
  const sourceEntries = currentInvocation === undefined ? entries
    : entries.filter(row => !binaryIds.has(row.id));
  c4ReadRefuse(sourceEntries.length > 0);
  const port = await createRootBoundedReadPort(root, sourceEntries.map(({ path, maxBytes }) => ({ path, maxBytes })));
  const binaryPort = currentInvocation === undefined ? undefined
    : await createRootBoundedReadPort(root + `/.local/fp005/normal-invocation-${currentInvocation}`,
      entries.filter(row => binaryIds.has(row.id)).map(({ path, maxBytes }) => ({ path, maxBytes })));
  const inventory: CompletedInventoryItem[] = [];
  for (const entry of entries) {
    const selectedPort = currentInvocation !== undefined && binaryIds.has(entry.id) ? binaryPort! : port;
    const bytes = await selectedPort.readBounded(entry.path, entry.maxBytes);
    inventory.push(Object.freeze({ id: entry.id, path: entry.path, kind: entry.kind,
      sha256: await c4Sha(bytes), length: bytes.length }));
  }
  await port.verifyUnchanged();
  await binaryPort?.verifyUnchanged();
  inventory.sort((a, b) => a.path < b.path ? -1 : a.path > b.path ? 1 : a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  // Deliberate literal key order, UTF8 compact JSON and exactly one final LF.
  const canonicalInventory = Buffer.from(JSON.stringify(inventory.map(({ id, path, kind, sha256, length }) =>
    ({ id, path, kind, sha256, length }))) + '\n', 'utf8');
  return Object.freeze({ inventory: Object.freeze(inventory), canonicalInventory,
    candidateCodeDigest: await c4Sha(canonicalInventory),
    elfDigest: inventory.find(row => row.id === elfId)!.sha256,
    inputSha256: inventory.find(row => row.id === inputId)!.sha256 });
}
// END FP005 C4 ROOT BOUNDED PUBLIC READ SOURCE.

// BEGIN FP005 C4 BOUNDED READ SOURCE CONTROLS. Native execution NOT_RUN.
/** Synthetic public fixtures only. Root runs this under its own explicit Q;
 * importing the fixture reads/writes nothing and emits no completed report. */
export async function runPureBoundedArtifactControls(syntheticParent: string,
  onlyReaderGolden = false): Promise<void> {
  const fs = await import('node:fs/promises');
  const { join, isAbsolute } = await import('node:path');
  c4ReadRefuse(isAbsolute(syntheticParent) && await fs.realpath(syntheticParent) === syntheticParent);
  const cases: Array<Readonly<{ id: string; run: () => Promise<void> }>> = [];
  const add = (id: string, run: () => Promise<void>) => cases.push({ id, run });
  async function withRoot(run: (root: string) => Promise<void>): Promise<void> {
    const root = await fs.mkdtemp(join(syntheticParent, 'c4-public-model-'));
    try {
      await fs.mkdir(join(root, 'public'));
      await fs.writeFile(join(root, 'public/a.json'), '{}');
      await fs.writeFile(join(root, 'public/b.elf'), 'abc');
      await run(root);
    } finally { await fs.rm(root, { recursive: true, force: true }); }
  }
  const entry = (): RootPublicReadEntry => ({ path: 'public/a.json', maxBytes: 8 });
  add('c4-reader-explicit-positive', () => withRoot(async root => {
    const port = await createRootBoundedReadPort(root, [entry()]);
    assert.equal(Buffer.from(await port.readBounded('public/a.json', 8)).toString('utf8'), '{}');
  }));
  add('c4-reader-cap-before-read', () => withRoot(async root => {
    const port = await createRootBoundedReadPort(root, [entry()]);
    await assert.rejects(port.readBounded('public/a.json', 1));
  }));
  add('c4-reader-unknown-path', () => withRoot(async root => {
    const port = await createRootBoundedReadPort(root, [entry()]);
    await assert.rejects(port.readBounded('public/b.elf', 8));
  }));
  add('c4-reader-same-length-tamper', () => withRoot(async root => {
    const port = await createRootBoundedReadPort(root, [entry()]);
    await fs.writeFile(join(root, 'public/a.json'), '[]');
    await assert.rejects(port.readBounded('public/a.json', 8));
  }));
  add('c4-reader-replaced-inode-same-bytes', () => withRoot(async root => {
    const port = await createRootBoundedReadPort(root, [entry()]);
    await fs.writeFile(join(root, 'public/replacement'), '{}');
    await fs.rename(join(root, 'public/replacement'), join(root, 'public/a.json'));
    await assert.rejects(port.readBounded('public/a.json', 8));
  }));
  add('c4-reader-replaced-parent', () => withRoot(async root => {
    const port = await createRootBoundedReadPort(root, [entry()]);
    await fs.rename(join(root, 'public'), join(root, 'old-public'));
    await fs.mkdir(join(root, 'public')); await fs.writeFile(join(root, 'public/a.json'), '{}');
    await assert.rejects(port.readBounded('public/a.json', 8));
  }));
  add('c4-reader-symlink-leaf', () => withRoot(async root => {
    await fs.unlink(join(root, 'public/a.json')); await fs.symlink('b.elf', join(root, 'public/a.json'));
    await assert.rejects(createRootBoundedReadPort(root, [entry()]));
  }));
  add('c4-reader-dangling-symlink', () => withRoot(async root => {
    await fs.unlink(join(root, 'public/a.json')); await fs.symlink('missing', join(root, 'public/a.json'));
    await assert.rejects(createRootBoundedReadPort(root, [entry()]));
  }));
  add('c4-reader-symlink-parent', () => withRoot(async root => {
    await fs.symlink('public', join(root, 'alias'));
    await assert.rejects(createRootBoundedReadPort(root, [{ path: 'alias/a.json', maxBytes: 8 }]));
  }));
  add('c4-reader-hardlink-alias', () => withRoot(async root => {
    await fs.link(join(root, 'public/a.json'), join(root, 'public/copy'));
    await assert.rejects(createRootBoundedReadPort(root, [entry()]));
  }));
  add('c4-reader-nonregular-directory', () => withRoot(async root => {
    await assert.rejects(createRootBoundedReadPort(root, [{ path: 'public', maxBytes: 8 }]));
  }));
  add('c4-reader-length-pin', () => withRoot(async root => {
    await assert.rejects(createRootBoundedReadPort(root, [{ ...entry(), length: 1 }]));
  }));
  add('c4-reader-actual-digest-mismatch', () => withRoot(async root => {
    // Supplied digests now fail during the initial bounded content capture.
    await assert.rejects(createRootBoundedReadPort(root, [{ ...entry(), sha256: '00'.repeat(32) }]));
  }));
  add('c4-reader-digest-alias', () => withRoot(async root => {
    await assert.rejects(createRootBoundedReadPort(root, [{ ...entry(), sha256: 'AB'.repeat(32) }]));
  }));
  add('c4-reader-closed-path-private-and-alias-bounds', () => withRoot(async root => {
    for (const path of ['../a.json', '/public/a.json', 'public//a.json', 'public/./a.json',
      'public/.env', 'wallets/a.json', 'public/keypair.json', 'public/auth.json', 'private/replay.json']) {
      await assert.rejects(createRootBoundedReadPort(root, [{ path, maxBytes: 8 }]));
    }
    await assert.rejects(createRootBoundedReadPort(root, [entry(), entry()]));
    await assert.rejects(createRootBoundedReadPort(root + '/public/..', [entry()]));
  }));
  add('c4-reader-handoff-and-selected-pair-hard-caps', () => withRoot(async root => {
    await fs.mkdir(join(root, '.local/fp005'), { recursive: true });
    await fs.writeFile(join(root, FP005_CURRENT_INVOCATION_PATH), '{}');
    await assert.rejects(createRootBoundedReadPort(root, [{ path: FP005_CURRENT_INVOCATION_PATH, maxBytes: 8193 }]));
    await fs.mkdir(join(root, 'reports/fp005'), { recursive: true });
    for (const [path, limit] of [
      ['.local/fp005/completed-bundle.json', FP005_COMPLETED_BUNDLE_LIMIT],
      ['reports/fp005/local-demo.json', FP005_LOCAL_REPORT_LIMIT],
      ['reports/fp005/numeric-domain.json', FP005_PUBLIC_REPORT_LIMIT],
    ] as const) {
      await fs.writeFile(join(root, path), '{}');
      await assert.rejects(createRootBoundedReadPort(root, [{ path, maxBytes: limit + 1 }]));
      const port = await createRootBoundedReadPort(root, [{ path, maxBytes: limit }]);
      assert.equal(Buffer.from(await port.readBounded(path, limit)).toString(), '{}');
    }
  }));
  const definitions = (): readonly RootStaticInventoryEntry[] => [
    { id: 'elf', path: 'public/b.elf', kind: 'elf', maxBytes: 8 },
    { id: 'input', path: 'public/a.json', kind: 'input', maxBytes: 8 },
  ];
  add('c4-independent-static-canonical-positive', () => withRoot(async root => {
    const result = await deriveRootStaticCompletedPins(root, definitions(), 'elf', 'input');
    const literal = '[{"id":"input","path":"public/a.json","kind":"input","sha256":"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a","length":2},{"id":"elf","path":"public/b.elf","kind":"elf","sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","length":3}]\n';
    assert.equal(Buffer.from(result.canonicalInventory).toString('utf8'), literal);
    assert.equal(result.candidateCodeDigest, await c4Sha(Buffer.from(literal)));
    assert.equal(result.inputSha256, '44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a');
    assert.equal(result.elfDigest, 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
    const reverse = await deriveRootStaticCompletedPins(root, [...definitions()].reverse(), 'elf', 'input');
    assert.equal(reverse.candidateCodeDigest, result.candidateCodeDigest);
  }));
  add('c4-reader-closure-change-after-earlier-read', () => withRoot(async root => {
    const port = await createRootBoundedReadPort(root, [entry(), { path: 'public/b.elf', maxBytes: 8 }]);
    await port.readBounded('public/a.json', 8);
    await fs.writeFile(join(root, 'public/a.json'), '[]');
    await port.readBounded('public/b.elf', 8);
    await assert.rejects(port.verifyUnchanged());
  }));
  add('c4-independent-static-reporter-digest-refused', () => withRoot(async root => {
    const rows = definitions();
    await assert.rejects(deriveRootStaticCompletedPins(root,
      [{ ...rows[0]!, sha256: '00'.repeat(32) }, rows[1]!] as unknown as readonly RootStaticInventoryEntry[], 'elf', 'input'));
  }));
  add('c4-independent-static-duplicate-and-dangling-ref', () => withRoot(async root => {
    await assert.rejects(deriveRootStaticCompletedPins(root, [...definitions(), definitions()[0]!], 'elf', 'input'));
    await assert.rejects(deriveRootStaticCompletedPins(root, definitions(), 'missing', 'input'));
    await assert.rejects(deriveRootStaticCompletedPins(root, definitions(), 'elf', 'elf'));
  }));
  add('c4-independent-static-volatile-path-refused', () => withRoot(async root => {
    for (const path of ['reports/fp005/local-demo.json', 'docs/a', '.local/fp005/a', 'handoff/a']) {
      await assert.rejects(deriveRootStaticCompletedPins(root,
        [{ ...definitions()[0]!, path }, definitions()[1]!], 'elf', 'input'));
    }
  }));
  const selected = onlyReaderGolden ? cases.slice(0, 1) : cases;
  let failed = 0;
  for (const control of selected) {
    try { await control.run(); process.stdout.write('PASS ' + control.id + '\n'); }
    catch (error) { failed++; process.stdout.write('FAIL ' + control.id + ': ' + String(error) + '\n'); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-c4.bounded-read-controls/v1',
    evidence_class: 'model', n: selected.length, failed, completion: 'NOT_ADMITTED' }) + '\n');
  if (failed) process.exitCode = 1;
}
// END FP005 C4 BOUNDED READ SOURCE CONTROLS.

// BEGIN FP005 C4 ROOT READER BOUNDARY REPAIR SOURCE R2.
/** Root-only adapter keeps closure capability through the existing loader and
 * checker. A successful structural check still establishes no native custody. */
export async function loadRootCurrentCompletedBundle(port: RootBoundedReadPort,
  expected: CurrentCompletedBundleExpected): Promise<CheckedCompletedBundle> {
  const checked = await loadCurrentCompletedBundle(port, expected);
  await port.verifyUnchanged();
  return checked;
}
/** Root runs these public synthetic fixtures separately. No runtime, OS race
 * freedom, NORMAL completion or actual case-alias outcome is claimed by SOURCE. */
export async function runPureRootReaderBoundaryControls(syntheticParent: string,
  only: 'all' | 'case-alias' | 'handoff-replace' | 'handoff-mutate' | 'positive' = 'all'): Promise<void> {
  const fs = await import('node:fs/promises');
  const { join, isAbsolute } = await import('node:path');
  c4ReadRefuse(isAbsolute(syntheticParent) && await fs.realpath(syntheticParent) === syntheticParent);
  const cases: Array<Readonly<{ id: string; run: () => Promise<'pass' | 'unsupported-case-sensitive'> }>> = [];
  const add = (id: string, run: () => Promise<'pass' | 'unsupported-case-sensitive'>) => cases.push({ id, run });
  async function withRoot(run: (root: string) => Promise<'pass' | 'unsupported-case-sensitive'>): Promise<'pass' | 'unsupported-case-sensitive'> {
    const root = await fs.mkdtemp(join(syntheticParent, 'c4-reader-r2-public-'));
    try { await fs.mkdir(join(root, 'public')); return await run(root); }
    finally { await fs.rm(root, { recursive: true, force: true }); }
  }
  add('c4-reader-actual-case-alias-nlink-one-refused', () => withRoot(async root => {
    await fs.writeFile(join(root, 'public/a.json'), '{}');
    const lower = await fs.lstat(join(root, 'public/a.json'), { bigint: true });
    let upper: import('node:fs').BigIntStats;
    try { upper = await fs.lstat(join(root, 'public/A.json'), { bigint: true }); }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return 'unsupported-case-sensitive';
      throw error;
    }
    assert.equal(lower.dev, upper.dev); assert.equal(lower.ino, upper.ino);
    assert.equal(lower.nlink, 1n); assert.equal(upper.nlink, 1n);
    assert.notEqual(await fs.realpath(join(root, 'public/A.json')), join(root, 'public/A.json'));
    await assert.rejects(createRootBoundedReadPort(root, [{ path: 'public/A.json', maxBytes: 8 }]));
    // Different ids/kinds must not duplicate the same actual leaf in inventory.
    await assert.rejects(deriveRootStaticCompletedPins(root, [
      { id: 'input', path: 'public/a.json', kind: 'input', maxBytes: 8 },
      { id: 'elf', path: 'public/A.json', kind: 'elf', maxBytes: 8 },
    ], 'elf', 'input'));
    return 'pass';
  }));
  add('c4-reader-distinct-canonical-inodes-positive', () => withRoot(async root => {
    await fs.writeFile(join(root, 'public/a.json'), '{}'); await fs.writeFile(join(root, 'public/b.elf'), 'abc');
    const pins = await deriveRootStaticCompletedPins(root, [
      { id: 'input', path: 'public/a.json', kind: 'input', maxBytes: 8 },
      { id: 'elf', path: 'public/b.elf', kind: 'elf', maxBytes: 8 },
    ], 'elf', 'input');
    assert.equal(pins.inventory.length, 2); assert.notEqual(pins.elfDigest, pins.inputSha256);
    return 'pass';
  }));
  async function setup(root: string): Promise<Readonly<{ port: RootBoundedReadPort; expected: CurrentCompletedBundleExpected; handoff: Uint8Array }>> {
    await fs.mkdir(join(root, '.local/fp005'), { recursive: true });
    const bytes = c4Bytes(c4Golden());
    const expected: CurrentCompletedBundleExpected = { ...c4Expected(),
      bundlePath: '.local/fp005/model-bundle.json', bundleSha256: await c4Sha(bytes), bundleLength: bytes.length };
    const handoff = c4Bytes({ schema: 'fp005.cp6.invocation/v1', nonce: expected.nonce, mode: 'NORMAL',
      path: expected.bundlePath, sha256: expected.bundleSha256, length: expected.bundleLength,
      candidate_code_digest: expected.candidateCodeDigest, elf_digest: expected.elfDigest, input_sha256: expected.inputSha256 });
    await fs.writeFile(join(root, FP005_CURRENT_INVOCATION_PATH), handoff);
    await fs.writeFile(join(root, expected.bundlePath), bytes);
    const port = await createRootBoundedReadPort(root, [
      { path: FP005_CURRENT_INVOCATION_PATH, maxBytes: FP005_HANDOFF_LIMIT },
      { path: expected.bundlePath, maxBytes: FP005_COMPLETED_BUNDLE_LIMIT, length: expected.bundleLength, sha256: expected.bundleSha256 },
    ]);
    return { port, expected, handoff };
  }
  add('c4-root-adapter-positive-structural-only', () => withRoot(async root => {
    const { port, expected } = await setup(root);
    const checked = await loadRootCurrentCompletedBundle(port, expected);
    assert.equal(checked.schema, 'fp005.cp6.checked/v1'); assert.equal(checked.localReadyCandidate, false);
    return 'pass';
  }));
  for (const mutation of ['replace', 'mutate'] as const) {
    add('c4-root-adapter-handoff-' + mutation + '-old-accept-new-refuse', () => withRoot(async root => {
      async function interReadPort(): Promise<Readonly<{ port: RootBoundedReadPort; expected: CurrentCompletedBundleExpected }>> {
        const prepared = await setup(root);
        const port: RootBoundedReadPort = {
          verifyUnchanged: prepared.port.verifyUnchanged,
          readBounded: async (path, limit) => {
            if (path === prepared.expected.bundlePath) {
              if (mutation === 'replace') {
                await fs.writeFile(join(root, '.local/fp005/replacement.json'), prepared.handoff);
                await fs.rename(join(root, '.local/fp005/replacement.json'), join(root, FP005_CURRENT_INVOCATION_PATH));
              } else await fs.writeFile(join(root, FP005_CURRENT_INVOCATION_PATH), '!');
            }
            return prepared.port.readBounded(path, limit);
          },
        };
        return { port, expected: prepared.expected };
      }
      const old = await interReadPort();
      const accepted = await loadCurrentCompletedBundle(old.port, old.expected);
      assert.equal(accepted.localReadyCandidate, false);
      const repaired = await interReadPort();
      await assert.rejects(loadRootCurrentCompletedBundle(repaired.port, repaired.expected));
      return 'pass';
    }));
  }
  const selected = cases.filter(row => only === 'all'
    || (only === 'case-alias' && row.id.includes('actual-case-alias'))
    || (only === 'handoff-replace' && row.id.includes('handoff-replace'))
    || (only === 'handoff-mutate' && row.id.includes('handoff-mutate'))
    || (only === 'positive' && row.id.includes('positive')));
  let failed = 0, passed = 0, unsupported = 0;
  for (const control of selected) {
    try {
      const result = await control.run();
      if (result === 'unsupported-case-sensitive') { unsupported++; process.stdout.write('UNSUPPORTED ' + control.id + '\n'); }
      else { passed++; process.stdout.write('PASS ' + control.id + '\n'); }
    } catch (error) { failed++; process.stdout.write('FAIL ' + control.id + ': ' + String(error) + '\n'); }
  }
  process.stdout.write(JSON.stringify({ schema: 'fp005.cp6-c4.reader-boundaries/v1', evidence_class: 'model',
    declared: selected.length, passed, failed, unsupported, completion: 'NOT_ADMITTED' }) + '\n');
  if (failed) process.exitCode = 1;
}
// END FP005 C4 ROOT READER BOUNDARY REPAIR SOURCE R2.

// BEGIN FP005 NORMAL EXACT ROOT READBACK.
/** Artifact-only consumer of the immediate preceding Root invocation. Public
 * files/pins are comparison DATA and grant no native or financial capability. */
export async function readRootFreshCompletedExpected(repositoryRoot:string):Promise<CurrentCompletedBundleExpected>{
  const initial=await createRootBoundedReadPort(repositoryRoot,[
    {path:FP005_CURRENT_INVOCATION_PATH,maxBytes:FP005_HANDOFF_LIMIT},
    {path:'research/fp005/normal-inventory.json',maxBytes:4*1024*1024}]);
  const handoff=c4Object(c4Parse(await initial.readBounded(FP005_CURRENT_INVOCATION_PATH,FP005_HANDOFF_LIMIT),FP005_HANDOFF_LIMIT),
    ['schema','nonce','mode','path','sha256','length','candidate_code_digest','elf_digest','input_sha256']);
  c4Digest(handoff.nonce);c4Digest(handoff.sha256);c4Integer(handoff.length);
  c4Require(handoff.schema==='fp005.cp6.invocation/v1' && handoff.mode==='NORMAL'
    && handoff.path===`.local/fp005/normal-invocation-${handoff.nonce}/completed-bundle.json`
    && handoff.length>0 && handoff.length<=FP005_COMPLETED_BUNDLE_LIMIT);
  const root=repositoryRoot+`/.local/fp005/normal-invocation-${handoff.nonce}`;
  const definitionBytes=await initial.readBounded('research/fp005/normal-inventory.json',4*1024*1024);
  const definition=c4Object(c4Parse(definitionBytes,4*1024*1024),['schema','entries']);
  c4Require(definition.schema==='fp005.normal-inventory-definitions/v1');c4Array(definition.entries);
  const staticPins=await deriveRootStaticCompletedPins(root,definition.entries,'candidate-elf','acceptance-input');
  const port=await createRootBoundedReadPort(root,[
    {path:'research/fp005/normal-inventory.json',maxBytes:4*1024*1024},
    {path:'.local/fp005/public-config.json',maxBytes:65536},
    {path:'.local/fp005/normal-root-selection.json',maxBytes:8192},
    {path:'.local/fp005/created-market-bindings.json',maxBytes:8192},
    {path:'research/fp005/acceptance-cases.json',maxBytes:4*1024*1024}]);
  c4Require(Buffer.from(await port.readBounded('research/fp005/normal-inventory.json',4*1024*1024)).equals(Buffer.from(definitionBytes)));
  const selected=c4Object(c4Parse(await port.readBounded('.local/fp005/normal-root-selection.json',8192),8192),
    ['schema','nonce','candidate_code_digest','elf_digest','input_sha256','genesis','profile_digest','cohort_run_ids']);
  c4Require(selected.schema==='fp005.root-normal-selection/v1' && selected.nonce===handoff.nonce
    && selected.candidate_code_digest===staticPins.candidateCodeDigest && selected.elf_digest===staticPins.elfDigest
    && selected.input_sha256===staticPins.inputSha256 && JSON.stringify(selected.cohort_run_ids)==='["1","2"]');
  c4Digest(selected.profile_digest);c4Text(selected.genesis);
  const config=c4Object(c4Parse(await port.readBounded('.local/fp005/public-config.json',65536),65536),
    ['schema_version','profile','api_endpoint','native_profile_digest','token_account','run_selection']);
  const sdk=await import('@flashpoint/client');const profile=sdk.admitLocalRehearsalProfile(config.profile);
  c4Require(typeof config.token_account==='string' && addressSyntax.test(config.token_account));
  c4Require(profile.expectedGenesisHash===selected.genesis && profile.elfSha256===staticPins.elfDigest
    && config.native_profile_digest===selected.profile_digest && config.run_selection.run_id==='1');
  const bindingRows=c4Parse(await port.readBounded('.local/fp005/created-market-bindings.json',8192),8192);
  c4Array(bindingRows);c4Require(bindingRows.length===2);
  const kit=await import('@solana/kit');
  c4Require(kit.getAddressDecoder().decode(kit.getAddressEncoder().encode(kit.address(config.token_account)))===config.token_account);
  const marketRuns:Array<{run_id:string;market_id:string}>=[];
  for(const [index,value] of bindingRows.entries()){
    const binding=c4Object(value,['run_id','fixture_id','market_id','market_pda','source_id','terms_base64','before_first_buy','context_slot']);
    c4Require(binding.run_id===String(index+1) && binding.source_id===7 && binding.before_first_buy===true);
    c4Digest(binding.market_id);c4Decimal(binding.fixture_id);c4Decimal(binding.context_slot);
    const raw=Buffer.from(binding.terms_base64,'base64');c4Require(raw.length===93 && raw.toString('base64')===binding.terms_base64);
    // Decode public canonical bytes, then the existing SDK is the sole terms
    // semantic/identity owner. No API projection or report supplies these pins.
    const question={version:raw.readUInt16LE(19),side:raw[21]!,period:raw[22]!,predicate:raw[23]!,cutoff:raw[24]!};
    const terms={schema_version:raw.readUInt16LE(0),rule_version:raw.readUInt16LE(2),local_finality_policy_version:raw.readUInt16LE(4),
      source_id:raw[6]!,fixture_id:raw.readBigUInt64LE(7).toString(),template_id:raw.readUInt16LE(15),template_version:raw.readUInt16LE(17),
      question,k:raw[25]!,outcome_order:[raw[26]!,raw[27]!,raw[28]!],birth_ref:raw.subarray(29,61).toString('hex'),
      opening_seq:raw.readBigUInt64LE(61).toString(),opening_clock_ms:raw.readBigUInt64LE(69).toString(),
      original_action_id:raw.readBigUInt64LE(77).toString(),observed_birth_score:[raw.readUInt32LE(85),raw.readUInt32LE(89)],canonical_hex:raw.toString('hex')};
    const questionKey=await sdk.canonicalQuestionKey(question);
    const termsHash=await c4Sha(Buffer.concat([Buffer.from('flashpoint:terms:v1'),raw]));
    const checked=await sdk.verifyNativeTerms({market_id:binding.market_id,question_key:questionKey,terms_hash:termsHash,original_terms:terms},{mode:'direct'});
    const [pda]=await kit.getProgramDerivedAddress({programAddress:kit.address(profile.programAddress),
      seeds:[Buffer.from('market'),Buffer.from(binding.market_id,'hex')]});
    c4Require(checked.marketId===binding.market_id && pda===binding.market_pda && terms.fixture_id===binding.fixture_id);
    marketRuns.push({run_id:binding.run_id,market_id:binding.market_id});
  }
  c4Unique(marketRuns.map(row=>row.market_id));
  const corpusBytes=await port.readBounded('research/fp005/acceptance-cases.json',4*1024*1024);
  c4Require(await c4Sha(corpusBytes)===staticPins.inputSha256);
  const corpus=JSON.parse(Buffer.from(corpusBytes).toString('utf8'));
  c4Require(Array.isArray(corpus.numeric_expectations.rows) && corpus.numeric_expectations.rows.length===16);
  const stable=(value:any):any=>Array.isArray(value)?value.map(stable):value&&typeof value==='object'
    ?Object.fromEntries(Object.keys(value).sort().map(key=>[key,stable(value[key])])):value;
  const frozenInputs:FrozenExpectedInputPin[]=[];
  for(const row of corpus.numeric_expectations.rows){c4Require(row.expected_class==='arithmetic_mechanism');
    const pin=typeof row.frozen_input_expectation_sha256==='string'?row.frozen_input_expectation_sha256
      :await c4Sha(Buffer.from(JSON.stringify(stable({id:row.id,input:row.input,expected:row.expected}))));
    c4Digest(pin);frozenInputs.push({caseId:row.id,inputSha256:pin,expectedClass:'arithmetic_mechanism'});}
  await port.verifyUnchanged();await initial.verifyUnchanged();
  c4Require(handoff.candidate_code_digest===staticPins.candidateCodeDigest && handoff.elf_digest===staticPins.elfDigest
    && handoff.input_sha256===staticPins.inputSha256);
  return Object.freeze({nonce:handoff.nonce,candidateCodeDigest:staticPins.candidateCodeDigest,elfDigest:staticPins.elfDigest,
    inputSha256:staticPins.inputSha256,genesis:selected.genesis,profileDigest:selected.profile_digest,runId:'1',
    marketIds:marketRuns.map(row=>row.market_id),marketRuns,cohortRunIds:['1','2'],familyIds:reportFamilyIds,frozenInputs,
    bundlePath:handoff.path,bundleSha256:handoff.sha256,bundleLength:handoff.length});
}
/** Root preparation only. Select exact current public bytes through the existing
 * bounded C4 read/check owner; this DATA cannot issue readiness or native custody.
 * Materialization is separate and repeated gates never rewrite the selected pair.
 */
export async function readRootSelectedLocalCapture(repositoryRoot:string):Promise<Readonly<{
  schema:'fp005.local-selected-capture-data/v1';source_kind:'local-public-capture';
  handoff:CompletedInvocationHandoff;raw_base64:string;
}>>{
  const expected=await readRootFreshCompletedExpected(repositoryRoot);
  const port=await createRootBoundedReadPort(repositoryRoot,[
    {path:FP005_CURRENT_INVOCATION_PATH,maxBytes:FP005_HANDOFF_LIMIT},
    {path:expected.bundlePath,maxBytes:FP005_COMPLETED_BUNDLE_LIMIT,
      sha256:expected.bundleSha256,length:expected.bundleLength}]);
  const checked=await loadRootCurrentCompletedBundle(port,expected);
  requireRecordedBrowserCustody(checked);
  const handoff=c4Object(c4Parse(await port.readBounded(FP005_CURRENT_INVOCATION_PATH,FP005_HANDOFF_LIMIT),FP005_HANDOFF_LIMIT),
    ['schema','nonce','mode','path','sha256','length','candidate_code_digest','elf_digest','input_sha256']) as CompletedInvocationHandoff;
  const raw=await port.readBounded(expected.bundlePath,expected.bundleLength);
  c4Require(raw.length===expected.bundleLength && await c4Sha(raw)===expected.bundleSha256);
  // The existing checked bundle and the raw bytes remain the same invocation.
  c4Require(checked.bundle.invocation.nonce===handoff.nonce && handoff.sha256===expected.bundleSha256);
  const data=Object.freeze({schema:'fp005.local-selected-capture-data/v1' as const,
    source_kind:'local-public-capture' as const,handoff,raw_base64:Buffer.from(raw).toString('base64')});
  c4Require(Buffer.byteLength(JSON.stringify(data),'utf8')<=FP005_LOCAL_REPORT_LIMIT);
  await port.verifyUnchanged();
  return data;
}
// END FP005 NORMAL EXACT ROOT READBACK.

// BEGIN FP005 C4 HISTORICAL MATERIAL PAIR CONSUMER.
/** Comparison DATA only. Historical namespace/config values remain historical;
 * current code, ELF and frozen inputs come from the independent current recipe.
 * This never authenticates a historical native run or issues LocalReady.
 */
function c4StablePublic(value:any):any {
  return Array.isArray(value)?value.map(c4StablePublic):value!==null&&typeof value==='object'
    ?Object.fromEntries(Object.keys(value).sort().map(key=>[key,c4StablePublic(value[key])])):value;
}
async function c4PublicDigest(value:unknown):Promise<string> {
  return c4Sha(Buffer.from(JSON.stringify(c4StablePublic(value)),'utf8'));
}
function c4PublicEqual(left:unknown,right:unknown):void {
  c4Require(JSON.stringify(c4StablePublic(left))===JSON.stringify(c4StablePublic(right)));
}
export async function checkHistoricalMaterialPair(localBytes:Uint8Array,domainBytes:Uint8Array,
  current:CompletedBundleExpected,cases:Record<string,any>):Promise<CheckedCompletedBundle> {
  const local=c4Object(c4Parse(localBytes,FP005_LOCAL_REPORT_LIMIT),
    ['schema','evidence_class','source_kind','n','owner','bindings','selection','cases_sha256',
      'domain_sha256','sources','completed_bundle_ref','inventory','families','timing',
      'operator_rehearsal','limitations','completed_bundle_capture']);
  const domain=c4Object(c4Parse(domainBytes,FP005_PUBLIC_REPORT_LIMIT),
    ['schema','evidence_class','source_kind','n','owner','bindings','selection','cases_sha256',
      'completed_bundle_ref','source_inventory_sha256','rows']);
  c4Require(local.schema==='fp005.local-selection/v1' && domain.schema==='fp005.numeric-selection/v1'
    && local.source_kind==='local-public-capture' && domain.source_kind===local.source_kind
    && local.evidence_class==='simulated' && domain.evidence_class===local.evidence_class
    && local.owner==='fp005.cp6.checked/v1' && domain.owner===local.owner && local.n===1);
  c4Require(await c4PublicDigest(cases)===local.cases_sha256
    && await c4PublicDigest(domain)===local.domain_sha256
    && await c4PublicDigest(local.sources)===domain.source_inventory_sha256);
  for(const key of ['bindings','selection','cases_sha256','completed_bundle_ref'])
    c4PublicEqual(local[key],domain[key]);
  const capture=c4Object(local.completed_bundle_capture,
    ['schema','handoff','encoding','raw_base64','sha256','length']);
  c4Require(capture.schema==='fp005.local-public-capture/v1' && capture.encoding==='base64'
    && typeof capture.raw_base64==='string'
    && capture.raw_base64.length<=Math.ceil(FP005_COMPLETED_BUNDLE_LIMIT/3)*4);
  const raw=Buffer.from(capture.raw_base64,'base64');
  c4Digest(capture.sha256);c4Integer(capture.length);
  c4Require(raw.length>0 && raw.length<=FP005_COMPLETED_BUNDLE_LIMIT
    && raw.toString('base64')===capture.raw_base64 && raw.length===capture.length
    && await c4Sha(raw)===capture.sha256);
  const handoff=c4Object(capture.handoff,
    ['schema','nonce','mode','path','sha256','length','candidate_code_digest','elf_digest','input_sha256']);
  c4Digest(handoff.nonce);
  c4Require(handoff.schema==='fp005.cp6.invocation/v1' && handoff.mode==='NORMAL'
    && handoff.path===`.local/fp005/normal-invocation-${handoff.nonce}/completed-bundle.json`
    && handoff.sha256===capture.sha256 && handoff.length===capture.length
    && handoff.candidate_code_digest===current.candidateCodeDigest
    && handoff.elf_digest===current.elfDigest && handoff.input_sha256===current.inputSha256);
  const historical=c4Object(c4Parse(raw,FP005_COMPLETED_BUNDLE_LIMIT),
    ['schema','evidence_class','n','invocation','bindings','inventory','artifacts','families',
      'numeric_rows','cleanup','export','operator_rehearsal']);
  // The existing C4 checker remains the only completed structure owner. It
  // checks historical IDs as DATA and challenges current code/ELF/input pins.
  const checked=await checkCompletedBundle(raw,{...current,nonce:handoff.nonce,
    genesis:historical.bindings.genesis,profileDigest:historical.bindings.profile_digest,
    runId:historical.bindings.run_id,marketIds:historical.bindings.market_ids,
    marketRuns:historical.bindings.market_runs,cohortRunIds:historical.bindings.cohort_run_ids});
  const bundle=checked.bundle;
  c4PublicEqual(local.selection,bundle.invocation);c4PublicEqual(local.inventory,bundle.inventory);
  c4PublicEqual(local.bindings,Object.fromEntries(['candidate_code_digest','elf_digest','genesis',
    'profile_digest','run_id','market_ids'].map(key=>[key,historical.bindings[key]])));
  c4PublicEqual(local.operator_rehearsal,bundle.operator_rehearsal);
  c4PublicEqual(local.timing,{elapsed_ms:bundle.invocation.end_ms-bundle.invocation.start_ms});
  c4Array(local.limitations);c4Require(local.limitations.every((value:unknown)=>
    typeof value==='string' && value.length>0 && value.length<=1024));
  const sources=[{ref:'completed-bundle',sha256:capture.sha256,byte_length:raw.length,
    source_kind:local.source_kind,taint:[]},...bundle.artifacts.map(item=>({ref:item.id,
      sha256:item.sha256,byte_length:item.length,source_kind:local.source_kind,taint:[]}))];
  c4Require(sources.length<=1024);c4PublicEqual(local.sources,sources);
  c4PublicEqual(local.completed_bundle_ref,{ref:'completed-bundle',sha256:capture.sha256});
  const byId=new Map(bundle.artifacts.map(item=>[item.id,item]));
  const reference=(id:string)=>{const item=byId.get(id);c4Require(item);return {ref:id,sha256:item.sha256};};
  c4PublicEqual(local.families,bundle.families.map(item=>({id:item.id,status:'format-linked',
    evidence_refs:item.artifact_ids.map(reference)})));
  c4Require(Array.isArray(cases.numeric_expectations?.rows)
    && cases.numeric_expectations.rows.length===current.frozenInputs.length
    && domain.n===current.frozenInputs.length);
  const expectedById=new Map<string,Record<string,any>>();
  for(const value of cases.numeric_expectations.rows){c4Require(value && typeof value.id==='string'
    && !expectedById.has(value.id));expectedById.set(value.id,value);}
  const rows=[];
  for(const item of bundle.numeric_rows){const frozen=expectedById.get(item.expected_case_id);
    c4Require(frozen && frozen.expected_class===item.expected_class);
    rows.push({id:frozen.id,expected_class:frozen.expected_class,
      expected_input_sha256:await c4PublicDigest(frozen),row_ref:reference(item.receipt_artifact_id)});}
  c4PublicEqual(domain.rows,rows);
  // Raw finality/accounting and recorded custody are challenged by their
  // existing independent owners; this function does not mint their authority.
  return checked;
}
/** Current sources are read from the WT. Only the two exact binary aliases come
 * from the separately required fresh NORMAL instance, selected by its handoff.
 * No old ignored bundle or directory scan participates in historical selection.
 */
export async function readRootHistoricalMaterialPair(repositoryRoot:string):Promise<CheckedCompletedBundle>{
  const fresh=await readRootFreshCompletedExpected(repositoryRoot);
  const port=await createRootBoundedReadPort(repositoryRoot,[
    {path:FP005_CURRENT_INVOCATION_PATH,maxBytes:FP005_HANDOFF_LIMIT},
    {path:fresh.bundlePath,maxBytes:FP005_COMPLETED_BUNDLE_LIMIT,
      sha256:fresh.bundleSha256,length:fresh.bundleLength},
    {path:'research/fp005/normal-inventory.json',maxBytes:4*1024*1024},
    {path:'research/fp005/acceptance-cases.json',maxBytes:4*1024*1024},
    {path:'reports/fp005/local-demo.json',maxBytes:FP005_LOCAL_REPORT_LIMIT},
    {path:'reports/fp005/numeric-domain.json',maxBytes:FP005_PUBLIC_REPORT_LIMIT}]);
  const actualFresh=await loadRootCurrentCompletedBundle(port,fresh);
  requireRecordedBrowserCustody(actualFresh);
  const definitions=c4Object(c4Parse(await port.readBounded('research/fp005/normal-inventory.json',
    4*1024*1024),4*1024*1024),['schema','entries']);
  c4Require(definitions.schema==='fp005.normal-inventory-definitions/v1');
  const current=await deriveRootStaticCompletedPins(repositoryRoot,definitions.entries,
    'candidate-elf','acceptance-input',fresh.nonce);
  c4Require(current.candidateCodeDigest===fresh.candidateCodeDigest
    && current.elfDigest===fresh.elfDigest && current.inputSha256===fresh.inputSha256);
  const casesBytes=await port.readBounded('research/fp005/acceptance-cases.json',4*1024*1024);
  c4Require(await c4Sha(casesBytes)===current.inputSha256);
  const cases=c4Parse(casesBytes,4*1024*1024) as Record<string,any>;
  c4Require(Array.isArray(cases.numeric_expectations?.rows) && cases.numeric_expectations.rows.length===16);
  const result=await checkHistoricalMaterialPair(
    await port.readBounded('reports/fp005/local-demo.json',FP005_LOCAL_REPORT_LIMIT),
    await port.readBounded('reports/fp005/numeric-domain.json',FP005_PUBLIC_REPORT_LIMIT),
    {...fresh,...current},cases);
  requireRecordedBrowserCustody(result);
  await port.verifyUnchanged();
  return result;
}
// END FP005 C4 HISTORICAL MATERIAL PAIR CONSUMER.

/** Root executes these public synthetic controls before and after integration.
 * The worker prepares SOURCE only; no native, browser or money execution.
 */
export async function runHistoricalMaterialPairControls(syntheticParent:string):Promise<void>{
  const fs=await import('node:fs/promises');const {join,isAbsolute}=await import('node:path');
  c4ReadRefuse(isAbsolute(syntheticParent) && await fs.realpath(syntheticParent)===syntheticParent);
  const controls:Array<{id:string;run:()=>Promise<void>}>=[];
  const add=(id:string,run:()=>Promise<void>)=>controls.push({id,run});
  const syntheticCases={numeric_expectations:{rows:[{id:'first_gross_10m',
    expected_class:'arithmetic_mechanism',input:{synthetic:true},expected:{synthetic:true}}]}};
  async function pair():Promise<{local:any;domain:any}>{
    const bundle=c4Golden();const raw=c4Bytes(bundle);const digest=await c4Sha(raw);
    const source_kind='local-public-capture';
    const sources=[{ref:'completed-bundle',sha256:digest,byte_length:raw.length,source_kind,taint:[]},
      ...bundle.artifacts.map(item=>({ref:item.id,sha256:item.sha256,byte_length:item.length,source_kind,taint:[]}))];
    const reference=(ref:string)=>({ref,sha256:bundle.artifacts.find(item=>item.id===ref)!.sha256});
    const common={evidence_class:'simulated',source_kind,owner:'fp005.cp6.checked/v1',
      bindings:Object.fromEntries(['candidate_code_digest','elf_digest','genesis','profile_digest','run_id',
        'market_ids'].map(key=>[key,(bundle.bindings as any)[key]])),selection:bundle.invocation,
      cases_sha256:await c4PublicDigest(syntheticCases),completed_bundle_ref:{ref:'completed-bundle',sha256:digest}};
    const domain={schema:'fp005.numeric-selection/v1',...common,n:1,
      source_inventory_sha256:await c4PublicDigest(sources),rows:[{id:'first_gross_10m',
        expected_class:'arithmetic_mechanism',expected_input_sha256:await c4PublicDigest(syntheticCases.numeric_expectations.rows[0]),
        row_ref:reference('synthetic-raw')}]};
    const handoff={schema:'fp005.cp6.invocation/v1',nonce:bundle.invocation.nonce,mode:'NORMAL',
      path:`.local/fp005/normal-invocation-${bundle.invocation.nonce}/completed-bundle.json`,sha256:digest,
      length:raw.length,candidate_code_digest:bundle.bindings.candidate_code_digest,
      elf_digest:bundle.bindings.elf_digest,input_sha256:bundle.invocation.input_sha256};
    return {domain,local:{schema:'fp005.local-selection/v1',...common,n:1,
      domain_sha256:await c4PublicDigest(domain),sources,inventory:bundle.inventory,
      families:bundle.families.map(item=>({id:item.id,status:'format-linked',evidence_refs:item.artifact_ids.map(reference)})),
      timing:{elapsed_ms:1},operator_rehearsal:bundle.operator_rehearsal,
      limitations:['Synthetic comparison control; actual native n0.'],
      completed_bundle_capture:{schema:'fp005.local-public-capture/v1',handoff,encoding:'base64',
        raw_base64:Buffer.from(raw).toString('base64'),sha256:digest,length:raw.length}}};
  }
  const check=(value:{local:any;domain:any},current=c4Expected())=>
    checkHistoricalMaterialPair(c4Bytes(value.local),c4Bytes(value.domain),current,syntheticCases);
  add('c4-historical-exact-embedded-pair-no-old-bundle',async()=>{
    const result=await check(await pair());assert.equal(result.familyCount,12);
    assert.equal(result.localReadyCandidate,false);assert.equal(result.operatorRehearsalStatus,'pending');
  });
  for(const key of ['candidateCodeDigest','elfDigest','inputSha256'] as const)
    add('c4-historical-current-'+key+'-drift',async()=>{
      await assert.rejects(check(await pair(),{...c4Expected(),[key]:'99'.repeat(32)}));
    });
  add('c4-historical-fresh-namespace-not-historical-namespace',async()=>{
    const result=await check(await pair(),{...c4Expected(),nonce:'77'.repeat(32),genesis:'fresh-genesis',
      profileDigest:'88'.repeat(32),marketIds:['cc'.repeat(32),'dd'.repeat(32)],
      marketRuns:[{run_id:'1',market_id:'cc'.repeat(32)},{run_id:'2',market_id:'dd'.repeat(32)}]});
    assert.equal(result.bundle.invocation.nonce,'11'.repeat(32));
    assert.deepEqual(result.bundle.bindings.market_ids,['aa'.repeat(32),'bb'.repeat(32)]);
  });
  add('c4-historical-rehashed-domain-ref-equivocation',async()=>{
    const value=await pair();value.domain.rows[0].row_ref.ref='completed-bundle';
    value.local.domain_sha256=await c4PublicDigest(value.domain);await assert.rejects(check(value));
  });
  add('c4-historical-family-reference-equivocation',async()=>{
    const value=await pair();value.local.families[0].evidence_refs=[];await assert.rejects(check(value));
  });
  add('c4-historical-raw-artifact-hash-mismatch',async()=>{
    const value=await pair();const bundle=JSON.parse(Buffer.from(value.local.completed_bundle_capture.raw_base64,'base64').toString('utf8'));
    bundle.artifacts[0].raw_base64='e10=';const raw=c4Bytes(bundle);const digest=await c4Sha(raw);
    const capture=value.local.completed_bundle_capture;Object.assign(capture,{raw_base64:Buffer.from(raw).toString('base64'),sha256:digest,length:raw.length});
    Object.assign(capture.handoff,{sha256:digest,length:raw.length});await assert.rejects(check(value));
  });
  add('c4-historical-missing-numeric-row',async()=>{
    const value=await pair();value.domain.rows=[];value.local.domain_sha256=await c4PublicDigest(value.domain);
    await assert.rejects(check(value));
  });
  add('c4-historical-rehearsal-and-readiness-not-inferred',async()=>{
    const value=await pair();value.local.operator_rehearsal={status:'MET',n:1};await assert.rejects(check(value));
  });
  add('c4-historical-report-and-domain-independent-bounds',async()=>{
    const value=await pair();
    await assert.rejects(checkHistoricalMaterialPair(
      new Uint8Array(FP005_LOCAL_REPORT_LIMIT+1),c4Bytes(value.domain),c4Expected(),syntheticCases));
    await assert.rejects(checkHistoricalMaterialPair(
      c4Bytes(value.local),new Uint8Array(FP005_PUBLIC_REPORT_LIMIT+1),c4Expected(),syntheticCases));
  });
  add('c4-historical-current-wt-source-challenge',async()=>{
    const root=await fs.mkdtemp(join(syntheticParent,'c4-history-public-'));
    try{
      const nonce='66'.repeat(32);const invocation=`.local/fp005/normal-invocation-${nonce}`;
      await fs.mkdir(join(root,invocation,'binary'),{recursive:true});await fs.mkdir(join(root,'public'));
      await fs.writeFile(join(root,'public/source.ts'),'old-source');
      await fs.writeFile(join(root,'public/cases.json'),'{}');
      await fs.writeFile(join(root,invocation,'binary/keeper-main'),'synthetic-main');
      await fs.writeFile(join(root,invocation,'binary/program.elf'),'synthetic-elf');
      const definitions:RootStaticInventoryEntry[]=[
        {id:'source',path:'public/source.ts',kind:'source',maxBytes:64},
        {id:'acceptance-input',path:'public/cases.json',kind:'input',maxBytes:64},
        {id:'candidate-main',path:'binary/keeper-main',kind:'binary',maxBytes:64},
        {id:'candidate-elf',path:'binary/program.elf',kind:'elf',maxBytes:64}];
      const before=await deriveRootStaticCompletedPins(root,definitions,'candidate-elf','acceptance-input',nonce);
      await fs.writeFile(join(root,'public/source.ts'),'new-source');
      const after=await deriveRootStaticCompletedPins(root,definitions,'candidate-elf','acceptance-input',nonce);
      assert.notEqual(after.candidateCodeDigest,before.candidateCodeDigest);
      assert.equal(after.elfDigest,before.elfDigest);assert.equal(after.inputSha256,before.inputSha256);
      assert.deepEqual(after.inventory.map(row=>row.path),['binary/keeper-main','binary/program.elf','public/cases.json','public/source.ts']);
      await assert.rejects(deriveRootStaticCompletedPins(root,definitions,'candidate-elf','acceptance-input','../foreign'));
    } finally{await fs.rm(root,{recursive:true,force:true});}
  });
  let passed=0,failed=0;
  for(const control of controls){try{await control.run();passed++;process.stdout.write('PASS '+control.id+'\n');}
    catch(error){failed++;process.stdout.write('FAIL '+control.id+': '+String(error)+'\n');}}
  process.stdout.write(JSON.stringify({schema:'fp005.c4.historical-controls/v1',evidence_class:'model',
    declared:controls.length,passed,failed,actual_normal_n:0,actual_native_n:0,readiness:'UNKNOWN'})+'\n');
  if(failed)process.exitCode=1;
}
