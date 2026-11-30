/** The Battle devnet RPC (FP-065 step 4c, operator decision 2026-11-20 «own transport»): the SDK's
 * one lossless bounded transport (`examples/direct.ts`: JSON-RPC 2.0 envelope and id, 2 MiB request
 * and response, no redirect, no credentials, no referrer, fatal UTF-8, JSON shape bounds, exact u64,
 * one overall deadline per call) at the fixed devnet URL, or at the operator's own devnet RPC named
 * by `BATTLE_DEVNET_RPC_URL` (step 4d-4, operator decision 2026-11-20 «Поставь его в env»: an https
 * host name; the URL is a secret, kept only inside the transport, never in a report), paced by ONE
 * pacer per endpoint per process (every devnet RPC this module builds shares it, whatever
 * constructor is used). A second RPC of the operator, `BATTLE_DEVNET_RPC_FALLBACK_URL` (step 4d-10,
 * operator 2026-11-24: OrbitFlare as a fallback; a secret too), stands behind the first: a call the
 * first endpoint fails moves to it (`failoverTransport`). The cluster is then bound by its genesis
 * hash (`BATTLE_DEVNET`), on each endpoint before it serves, and the program by its real key
 * (`admit.ts`), whichever URL answers.
 *
 * Request budget. Public devnet is said to allow about 100 requests per 10 s per IP and 40 per 10 s
 * per method (figures quoted from memory). One process starts a request at most every 400 ms: 25
 * per 10 s. Every chain read is two calls, `getEpochInfo` and then `getMultipleAccounts`, so a
 * process that only polls makes up to 12.5 of each per 10 s: these two methods bind first. Hence
 * at most THREE CLI processes at once (one keeper and two player commands): 75 requests per 10 s in
 * all, at most 37.5 per method. Battle 1 (2026-11-20, n = 1, `reports/battle/devnet-runs.md`)
 * throttled exactly that on the public RPC, three processes on one IP: there the runbook asks for
 * ONE CLI process per IP, and three only on an own RPC. The same pacing holds on the operator's own
 * RPC (a free Helius plan is said to allow about 10 requests per second, a figure not measured:
 * three processes make at most 7.5); battle 2 ran three on it on time. The genesis hash, which
 * every send and reconcile checks, is read once per process (kept after the admission read, the URL
 * being fixed for the process): `getGenesisHash` costs one request per process (one per endpoint
 * with a fallback). Only the CLI's `endpointChain`, `endpointRunOptions`, `devnetRpcFromEnv` (with
 * `DEVNET_RPC_ENV`, `DEVNET_RPC_FALLBACK_ENV`, `PUBLIC_DEVNET_RPC`, `RPC_DETAILS`) and
 * `battleDevnetRpc` are exported by the runner; the options below are a test seam (URLs, fetch,
 * clock, deadline) the package does not export. */
import { createRpc, createSolanaRpcApi, type Rpc, type RpcTransport, type SolanaRpcApi } from '@solana/kit';
import { createLoopbackRpc, createLosslessFixedDevnetTransport, createLosslessHttpsTransport } from '../../../../examples/direct.js';
import type { CliEndpoint } from './args.js';
import { kitBattleChain, type BattleChainPort } from './chain.js';
import { BATTLE_DEVNET } from './cluster.js';
import { RunnerRefusal } from './refusal.js';

/** Per call: the lossless transport's one overall deadline. */
export const DEVNET_TIMEOUT_MS = 10_000;
/** Request starts at least `intervalMs` apart in one process. A throttling answer (HTTP 429 or 5xx)
 * or a call that hit its deadline delays the next start by `backoffMs`, doubling to `backoffMaxMs`,
 * reset by the next success (decision D4). Any other refusal (another HTTP status, a redirect, a
 * response outside the transport's bounds) surfaces at once and keeps the plain spacing; so does a
 * JSON-RPC error answer (HTTP 200). */
export const DEVNET_PACE = Object.freeze({ intervalMs: 400, backoffMs: 1_000, backoffMaxMs: 16_000 });
/** On devnet every runner reconciles an attempt in flight at most this often. */
export const DEVNET_RECONCILE_EVERY_MS = 3_000;

export type DevnetPace = Readonly<{ intervalMs: number; backoffMs: number; backoffMaxMs: number }>;
/** The two endpoints of a devnet port with a fallback: the first (the operator's own RPC, or the
 * public one), then the fallback. */
export type DevnetRole = 'primary' | 'fallback';
/** The CLI's hooks into a devnet port with a fallback: `onSwitch` when the calls move to the other
 * endpoint (it served a call the active one could not), `onCheck` for each genesis check of an
 * endpoint (`true` once it answered the pin, `false` when a check got no answer). */
export type EndpointHooks = Readonly<{ onSwitch?: (to: DevnetRole) => void; onCheck?: (role: DevnetRole, ok: boolean) => void }>;
export type BattleDevnetOptions = Readonly<{
  /** The operator's own devnet RPC (a validated https URL, a secret); the public one without it. */
  url?: string;
  /** The operator's fallback devnet RPC (a validated https URL, a secret): calls the first endpoint
   * fails move to it (`failoverTransport`). */
  fallbackUrl?: string;
  /** With `fallbackUrl`: when the calls move, and each genesis check (`failoverTransport`). */
  hooks?: EndpointHooks;
  fetch?: typeof fetch; timeoutMs?: number;
  /** Test seam: a clock of its own (then a pacer of its own, not the process's). */
  sleep?: (ms: number) => Promise<void>; clockMs?: () => number;
}>;
export type Pacer = Readonly<{ run<T>(call: () => Promise<T>, throttled: (e: unknown) => boolean): Promise<T> }>;

const realSleep = (ms: number) => new Promise<void>(resolve => setTimeout(resolve, ms));

/** Request starts serialized through one promise chain (module export for tests only). A call that
 * waited for its turn re-checks the start after its sleep: a backoff set meanwhile by a concurrent
 * failure is never shortened. */
export function createPacer(pace: DevnetPace, sleep: (ms: number) => Promise<void>, clockMs: () => number): Pacer {
  let nextStart = -Infinity;
  let backoff = 0;
  let turn: Promise<void> = Promise.resolve();
  return Object.freeze({
    async run<T>(call: () => Promise<T>, throttled: (e: unknown) => boolean): Promise<T> {
      const mine = turn.then(async () => {
        for (let wait = nextStart - clockMs(); wait > 0; wait = nextStart - clockMs()) await sleep(wait);
        nextStart = Math.max(nextStart, clockMs() + pace.intervalMs);
      });
      turn = mine.catch(() => {});
      await mine;
      try {
        const result = await call();
        backoff = 0;
        return result;
      } catch (e) {
        if (throttled(e)) {
          backoff = backoff === 0 ? pace.backoffMs : Math.min(2 * backoff, pace.backoffMaxMs);
          nextStart = Math.max(nextStart, clockMs() + backoff);
        }
        throw e;
      }
    },
  });
}

const processPacers = new Map<DevnetRole, Pacer>();
/** The one pacer of this process for an endpoint (created on first use): each provider has its own
 * budget, and a backoff one sets never delays the other's calls. */
function sharedPacer(role: DevnetRole): Pacer {
  let pacer = processPacers.get(role);
  if (pacer === undefined) {
    pacer = createPacer(DEVNET_PACE, realSleep, () => Date.now());
    processPacers.set(role, pacer);
  }
  return pacer;
}

/** A transport whose calls go through `pacer` (module export for tests only). */
export function pacedTransport(inner: RpcTransport, pacer: Pacer, throttled: (e: unknown) => boolean): RpcTransport {
  return (<TResponse>(request: Parameters<RpcTransport>[0]): Promise<TResponse> => pacer.run(() => inner<TResponse>(request), throttled)) as RpcTransport;
}

/** A call the endpoint throttled (HTTP 429 or 5xx) or that hit its deadline: the pacer backs off. */
class DevnetThrottle extends Error {
  constructor(cause: unknown) {
    super('devnet throttled', { cause });
    this.name = 'DevnetThrottle';
  }
}
const isDeadline = (e: unknown) => e instanceof Error && /overall deadline/.test(e.message);

/** One endpoint's paced transport: the public URL (`url` undefined) or an https one. Each call sees
 * its own HTTP status through a fetch wrapper, so only a throttling answer or a deadline backs off. */
function endpointTransport(url: string | undefined, role: DevnetRole, options: BattleDevnetOptions): RpcTransport {
  const timeoutMs = options.timeoutMs ?? DEVNET_TIMEOUT_MS;
  const transport = (o: Readonly<{ timeoutMs: number; fetch?: typeof fetch }>) => url === undefined ? createLosslessFixedDevnetTransport(o) : createLosslessHttpsTransport(url, o);
  // Refuse a bad URL, deadline or fetch here, at construction, as the transport does.
  transport({ timeoutMs, ...(options.fetch ? { fetch: options.fetch } : {}) });
  const pacer = options.sleep || options.clockMs ? createPacer(DEVNET_PACE, options.sleep ?? realSleep, options.clockMs ?? (() => Date.now())) : sharedPacer(role);
  const inner = (async <TResponse>(request: Parameters<RpcTransport>[0]): Promise<TResponse> => {
    let status = 0;
    const base = options.fetch ?? globalThis.fetch;
    const observed = (async (url: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      const response = await base(url, init);
      status = response.status;
      return response;
    }) as typeof fetch;
    try {
      return await transport({ timeoutMs, fetch: observed })<TResponse>(request);
    } catch (e) {
      throw status === 429 || (status >= 500 && status <= 599) || isDeadline(e) ? new DevnetThrottle(e) : e;
    }
  }) as RpcTransport;
  return pacedTransport(inner, pacer, e => e instanceof DevnetThrottle);
}

/** Test seam (URLs, fetch, clock, deadline): not re-exported by runner/index.ts. With `fallbackUrl`,
 * the first endpoint (`url`, or the public one) and the fallback behind it. */
export function createBattleDevnetRpc(options: BattleDevnetOptions = {}): Rpc<SolanaRpcApi> {
  const primary = endpointTransport(options.url, 'primary', options);
  const transport = options.fallbackUrl === undefined ? primary
    : failoverTransport([primary, endpointTransport(options.fallbackUrl, 'fallback', options)], BATTLE_DEVNET.genesisHash, options.hooks);
  return createRpc({ api: createSolanaRpcApi({ defaultCommitment: 'finalized' }), transport });
}

const ROLES: readonly DevnetRole[] = Object.freeze(['primary', 'fallback']);
type RpcRequest = Parameters<RpcTransport>[0];
const methodOf = (request: RpcRequest): unknown => (request.payload as { method?: unknown } | null)?.method;

/** JSON-RPC error codes of a node that is behind: Agave's `minContextSlot` not reached (-32016)
 * and an unhealthy node (-32005). Another endpoint may already be there. */
const NODE_BEHIND: ReadonlySet<number> = new Set([-32016, -32005]);
const nodeBehind = (answer: unknown): boolean => {
  if (answer === null || typeof answer !== 'object' || !('error' in answer)) return false;
  const error = (answer as { error: unknown }).error;
  return error !== null && typeof error === 'object' && NODE_BEHIND.has(Number((error as { code?: unknown }).code));
};

/** Two endpoints as one transport (step 4d-10; module export for tests only). A call goes to the
 * active endpoint, the first one at the start. When that endpoint fails it (its transport throws:
 * no answer, an HTTP error status such as 429, 5xx or a refused key, a redirect, a deadline, an
 * answer outside the transport's bounds) or answers that its node is behind (`NODE_BEHIND`), the
 * same request goes once to the other endpoint. If that one serves it, it becomes the active one
 * (`onSwitch`) and stays so until it fails a call in turn. Otherwise the best answer comes back:
 * a node's answer before a failure, the first endpoint's before the other's (the first failure is
 * thrown when neither answered), and nothing moves unless only the other endpoint answered. Any
 * other JSON-RPC error answer (a blockhash a node lacks, a refused simulation) is that node's
 * answer: it goes back to the caller unchanged, with no switch. A retried request is the same
 * bytes: a send carries one signed packet with one signature, which lands at most once whichever
 * endpoint forwards it.
 *
 * Genesis. An endpoint serves no call before it answered the pinned genesis in this process
 * (`onCheck` with `true` once, `false` for each check that got no answer). The port's
 * `getGenesisHash` (admission) checks both endpoints, so another cluster's URL in either variable is
 * refused at the start of every command (`genesis`, `primary rpc` or `fallback rpc`), and answers
 * the pin once one of them answered it. An endpoint that failed that check (no answer, a JSON-RPC
 * error) is checked again right before its next call; if it then answers another genesis, that
 * call is refused `genesis` too (a send's refusal reaches the runner as a lost response, and the
 * next read stops the command: packets may then be in flight).
 *
 * Across endpoints the runner's rules hold as with one: every account read, simulation and
 * blockhash read carries `minContextSlot` (a node below it answers an error, never older state);
 * the finalized head (`getEpochInfo`) and signature statuses carry no floor, so a lagging node
 * answers a lower head or an older status without an error, which only makes the runner wait
 * longer: the expiry rule takes the slot and height of one head answer and needs a status answer
 * whose context slot is at or past that head's slot. */
export function failoverTransport(endpoints: readonly [RpcTransport, RpcTransport], pinnedGenesis: string, hooks: EndpointHooks = {}): RpcTransport {
  const checked = [false, false];
  let active = 0, seq = 0;
  /** Endpoint `i`'s genesis, read until it answers: the pin admits it; another one is refused. A
   * call that fails or a JSON-RPC error answer throws a plain error (an endpoint failure). */
  async function check(i: number, signal: AbortSignal | undefined): Promise<void> {
    if (checked[i]) return;
    seq += 1;
    const payload = { jsonrpc: '2.0', id: `fp065-genesis-${seq}`, method: 'getGenesisHash', params: [] };
    let genesis: unknown;
    try {
      const answer = await endpoints[i]!<{ result?: unknown }>(signal ? { payload, signal } : { payload });
      genesis = answer !== null && typeof answer === 'object' ? answer.result : undefined;
      if (typeof genesis !== 'string') throw new Error('genesis unanswered');
    } catch (e) {
      hooks.onCheck?.(ROLES[i]!, false);
      throw e;
    }
    if (genesis !== pinnedGenesis) throw new RunnerRefusal('genesis', `${ROLES[i]!} rpc`);
    checked[i] = true;
    hooks.onCheck?.(ROLES[i]!, true);
  }
  /** The calls move to `i` only when the call that `first` could not serve went there. */
  function moveTo(i: number, first: number): void {
    if (i === first || active === i) return;
    active = i;
    hooks.onSwitch?.(ROLES[i]!);
  }
  return (async <TResponse>(request: RpcRequest): Promise<TResponse> => {
    if (methodOf(request) === 'getGenesisHash') {
      const settled = await Promise.allSettled([0, 1].map(i => check(i, request.signal)));
      for (const s of settled) if (s.status === 'rejected' && s.reason instanceof RunnerRefusal) throw s.reason;
      if (!checked[0] && !checked[1]) throw (settled[0] as PromiseRejectedResult).reason;
      return { jsonrpc: '2.0', id: (request.payload as { id?: unknown }).id, result: pinnedGenesis } as TResponse;
    }
    const first = active;
    let failure: unknown = null;
    let behind: Readonly<{ i: number; answer: TResponse }> | null = null;
    for (const i of [first, 1 - first]) {
      try {
        await check(i, request.signal);
        const answer = await endpoints[i]!<TResponse>(request);
        if (!nodeBehind(answer)) {
          moveTo(i, first);
          return answer;
        }
        behind ??= { i, answer };
      } catch (e) {
        if (e instanceof RunnerRefusal) throw e;
        if (i === first) failure = e;
      }
    }
    if (behind !== null) {
      moveTo(behind.i, first);
      return behind.answer;
    }
    throw failure;
  }) as RpcTransport;
}

/** Test seam: the devnet port, its genesis memoized once it answered the devnet genesis. */
export function createBattleDevnetChain(options: BattleDevnetOptions = {}): BattleChainPort {
  return kitBattleChain(createBattleDevnetRpc(options), { pinnedGenesis: BATTLE_DEVNET.genesisHash });
}

/** The devnet RPC with no options: the fixed URL, the global fetch, the real clock. */
export function battleDevnetRpc(): Rpc<SolanaRpcApi> {
  return createBattleDevnetRpc();
}

/** The environment variable that names the operator's own devnet RPC (step 4d-4). */
export const DEVNET_RPC_ENV = 'BATTLE_DEVNET_RPC_URL';
/** The environment variable that names the operator's fallback devnet RPC (step 4d-10). */
export const DEVNET_RPC_FALLBACK_ENV = 'BATTLE_DEVNET_RPC_FALLBACK_URL';
/** The closed set of early `rpc` refusal details (`battle refused: rpc: <detail>`). */
export const RPC_DETAILS: readonly string[] = Object.freeze(['devnet rpc url', 'devnet fallback rpc url']);
/** Which devnet RPC a CLI process uses: the compiled-in public one, or the operator's own one
 * (`env`), with `fallback` when the operator's fallback RPC stands behind it. No URL is a property
 * of it (JSON, inspect, a spread and every report see only `kind` and `fallback`): they are held
 * here, for `endpointChain` alone. */
export type DevnetRpc = Readonly<{ kind: 'public' | 'env'; fallback?: true }>;
export const PUBLIC_DEVNET_RPC: DevnetRpc = Object.freeze({ kind: 'public' });
const envUrls = new WeakMap<DevnetRpc, Readonly<{ url?: string; fallbackUrl?: string }>>();

/** One variable's URL: unset or empty, none; else an https URL of a host name, refused otherwise
 * (`rpc`, `detail`; the URL in no part of it). */
function envUrl(value: string | undefined, detail: string): string | undefined {
  if (value === undefined || value === '') return undefined;
  try { createLosslessHttpsTransport(value); } catch { throw new RunnerRefusal('rpc', detail); }
  return value;
}

/** The devnet RPC of `value` (`BATTLE_DEVNET_RPC_URL`) and `fallback`
 * (`BATTLE_DEVNET_RPC_FALLBACK_URL`), the variables' values: both unset or empty, the public one;
 * `value` set, the operator's own one (`env`), else the public one; `fallback` set, the fallback
 * behind it. Each set value is an https URL of a host name (no userinfo, no fragment, no IP
 * literal, no localhost), refused otherwise ('rpc', 'devnet rpc url' or 'devnet fallback rpc url';
 * the URL in no part of it). Runs no network call (the CLI calls it before any, after its lossless
 * JSON check). */
export function devnetRpcFromEnv(value: string | undefined, fallback?: string): DevnetRpc {
  const url = envUrl(value, 'devnet rpc url');
  const fallbackUrl = envUrl(fallback, 'devnet fallback rpc url');
  if (url === undefined && fallbackUrl === undefined) return PUBLIC_DEVNET_RPC;
  const rpc: DevnetRpc = Object.freeze({ kind: url === undefined ? 'public' as const : 'env' as const, ...(fallbackUrl === undefined ? {} : { fallback: true as const }) });
  envUrls.set(rpc, Object.freeze({ ...(url === undefined ? {} : { url }), ...(fallbackUrl === undefined ? {} : { fallbackUrl }) }));
  return rpc;
}

/** The chain port of a parsed CLI endpoint: the paced devnet port at `rpc`'s URLs, or the loopback
 * one (which ignores `rpc` and `hooks`). An `env` RPC, or one with `fallback`, not made by
 * `devnetRpcFromEnv` is refused. */
export function endpointChain(endpoint: CliEndpoint, rpc: DevnetRpc = PUBLIC_DEVNET_RPC, hooks: EndpointHooks = {}): BattleChainPort {
  if (endpoint.kind !== 'devnet') return kitBattleChain(createLoopbackRpc(endpoint.url));
  const urls = envUrls.get(rpc);
  if (urls === undefined) {
    if (rpc.kind === 'public' && rpc.fallback === undefined) return createBattleDevnetChain();
    throw new RunnerRefusal('rpc', rpc.kind === 'env' ? 'devnet rpc url' : 'devnet fallback rpc url');
  }
  return createBattleDevnetChain({
    ...(urls.url === undefined ? {} : { url: urls.url }),
    ...(urls.fallbackUrl === undefined ? {} : { fallbackUrl: urls.fallbackUrl, hooks }),
  });
}

/** Runner options an endpoint implies (devnet: throttled reconciles). */
export function endpointRunOptions(endpoint: CliEndpoint): Readonly<{ reconcileEveryMs?: number }> {
  return endpoint.kind === 'devnet' ? Object.freeze({ reconcileEveryMs: DEVNET_RECONCILE_EVERY_MS }) : Object.freeze({});
}
