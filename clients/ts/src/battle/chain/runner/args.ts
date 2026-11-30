/** The CLI grammar (`tools/battle/battle.mjs`), checked before any file or network access: a closed
 * flag set per command, each flag once, canonical decimals inside the program's bounds, addresses
 * and the 32-byte rules hash checked. Every chain command names exactly one endpoint:
 * - loopback: `--rpc <literal 127.0.0.1 or [::1] URL with a port> --genesis <hash>`, optionally
 *   `--upgrade-authority <ADDRESS|none>` (then the program is admitted by its real key too); the
 *   devnet and mainnet-beta genesis hashes are refused over `--rpc` (category `genesis`);
 * - devnet: `--cluster devnet --upgrade-authority <ADDRESS|none>`: the genesis of `BATTLE_DEVNET`
 *   and its public URL, never a URL or genesis from the command line (the operator's own RPC comes
 *   from the environment, `devnetRpcFromEnv`, and must answer that genesis).
 * A refusal names the category only. `CLI_GRAMMAR` is the table the localhost cycle mirrors
 * (tests/fixtures/battle-cli-grammar.json). */
import { address } from '@solana/kit';
import { BATTLE_DEVNET, MAINNET_BETA_GENESIS_HASH } from './cluster.js';
import { RunnerRefusal } from './refusal.js';

export const COMMANDS = ['check', 'create', 'run', 'join', 'top-up', 'pick', 'claim', 'refund', 'init-config', 'set-config', 'cancel', 'withdraw-fee'] as const;
export type Command = (typeof COMMANDS)[number];

const ACCOUNT = ['mint', 'keypair', 'state'] as const;
const BATTLE = [...ACCOUNT, 'battle-id'] as const;
const OPTIONAL = ['cu-price', 'progress'] as const;
/** Every chain command may bound its run (`run`: its wall bound; the others: default
 * PLAYER_TIMEOUT_MS, above the blockhash expiry horizon). */
const BOUNDED = [...OPTIONAL, 'max-wall-s'] as const;
/** The endpoint flags; which combine is `CLI_GRAMMAR.endpoint`. */
const ENDPOINT = ['rpc', 'genesis', 'cluster', 'upgrade-authority'] as const;
type CommandFlags = Readonly<{ required: readonly string[]; optional: readonly string[]; endpoint: boolean }>;
const FLAGS: Readonly<Record<Command, CommandFlags>> = {
  check: { required: ['journal', 'births'], optional: [], endpoint: false },
  create: { required: [...BATTLE, 'journal', 'births', 'entry-amount', 'min-players', 'join-deadline', 'rules-hash'], optional: BOUNDED, endpoint: true },
  run: { required: [...BATTLE, 'journal', 'births'], optional: BOUNDED, endpoint: true },
  join: { required: [...BATTLE, 'keeper', 'tickets'], optional: BOUNDED, endpoint: true },
  'top-up': { required: [...BATTLE, 'keeper', 'to'], optional: BOUNDED, endpoint: true },
  pick: { required: [...BATTLE, 'keeper', 'round', 'outcome'], optional: BOUNDED, endpoint: true },
  claim: { required: [...BATTLE, 'keeper'], optional: BOUNDED, endpoint: true },
  refund: { required: [...BATTLE, 'keeper'], optional: BOUNDED, endpoint: true },
  // The admin (`--keypair`, named again by `--admin`) pays and becomes the Config admin; the
  // program's upgrade authority co-signs (decision D2).
  'init-config': { required: [...ACCOUNT, 'admin', 'keeper', 'upgrade-authority-keypair'], optional: BOUNDED, endpoint: true },
  // The current admin pays; the new admin's key co-signs iff it is another key.
  'set-config': { required: [...ACCOUNT, 'new-admin', 'new-keeper'], optional: [...BOUNDED, 'new-admin-keypair'], endpoint: true },
  // `--keeper` is the Config keeper: with its key, a match reason; with any other key, `timeout`.
  cancel: { required: [...BATTLE, 'keeper', 'reason'], optional: BOUNDED, endpoint: true },
  'withdraw-fee': { required: BATTLE, optional: BOUNDED, endpoint: true },
};
/** Flags without a value. */
const SWITCHES = ['progress'] as const;

/** The grammar as data: per command its required and optional flags and whether it takes an
 * endpoint; the endpoint rule (exactly one of `--rpc` and `--cluster`; loopback needs `--genesis`;
 * devnet refuses `--genesis` and needs `--upgrade-authority`). */
export const CLI_GRAMMAR = deepFreeze({
  schema: 'fp065.battle-cli-grammar/v1',
  endpoint: {
    loopback: { required: ['rpc', 'genesis'], optional: ['upgrade-authority'] },
    devnet: { required: ['cluster', 'upgrade-authority'], optional: [] as string[] },
  },
  switches: [...SWITCHES],
  commands: Object.fromEntries(COMMANDS.map(c => [c, { required: [...FLAGS[c].required], optional: [...FLAGS[c].optional], endpoint: FLAGS[c].endpoint }])),
});
function deepFreeze<T>(v: T): T {
  if (v !== null && typeof v === 'object') { for (const x of Object.values(v)) deepFreeze(x); Object.freeze(v); }
  return v;
}

const U64_MAX = 18446744073709551615n, U32_MAX = 4294967295n;
/** `--reason`: the cancel reasons as the program numbers them (state.rs `cancel_reason`). */
export const CANCEL_REASONS = Object.freeze({ 'match-cancelled': 1, 'match-abandoned': 2, timeout: 4 } as const);

export type CliEndpoint =
  | Readonly<{ kind: 'loopback'; url: string; genesis: string }>
  | Readonly<{ kind: 'devnet'; url: string; genesis: string }>;
export type CliArgs = Readonly<{
  command: Command;
  /** Every command but `check`. */
  endpoint?: CliEndpoint;
  /** `--upgrade-authority`: an address, or null for `none` (a pin, not a missing flag). */
  upgradeAuthority?: string | null;
  mint?: string; keeper?: string; keypair?: string; state?: string;
  journal?: string; births?: string; battleId?: bigint; entryAmount?: bigint; minPlayers?: number;
  joinDeadline?: bigint; rulesHash?: Uint8Array; tickets?: number; to?: number; round?: number; outcome?: number;
  admin?: string; newAdmin?: string; newKeeper?: string; upgradeAuthorityKeypair?: string; newAdminKeypair?: string;
  reason?: 1 | 2 | 4;
  cuPrice: bigint; progress: boolean; maxWallS?: number;
}>;

function refuse(detail: string): never {
  throw new RunnerRefusal('arguments', detail);
}
function decimal(name: string, value: string, min: bigint, max: bigint): bigint {
  if (!/^(0|[1-9][0-9]{0,19})$/.test(value)) refuse(name);
  const n = BigInt(value);
  if (n < min || n > max) refuse(name);
  return n;
}
function small(name: string, value: string, min: number, max: number): number {
  return Number(decimal(name, value, BigInt(min), BigInt(max)));
}
function addr(name: string, value: string): string {
  try { return String(address(value)); } catch { return refuse(name); }
}
function path(name: string, value: string): string {
  if (value.includes('\0')) refuse(name);
  return value;
}

/** The literal loopback endpoint the SDK's loopback RPC admits (examples/direct.ts). */
export function loopbackUrl(value: string): string {
  const m = /^https?:\/\/(?:127\.0\.0\.1|\[::1\]):([1-9][0-9]{0,4})\/?$/.exec(value);
  if (!m || Number(m[1]) > 65535) refuse('rpc');
  return value;
}

export function parseCliArgs(argv: readonly string[]): CliArgs {
  const [command, ...rest] = argv;
  if (!command || !(COMMANDS as readonly string[]).includes(command)) refuse('command');
  const spec = FLAGS[command as Command];
  const allowed = new Set([...spec.required, ...spec.optional, ...(spec.endpoint ? ENDPOINT : [])]);
  const raw = new Map<string, string>();
  for (let i = 0; i < rest.length; i++) {
    const token = rest[i]!;
    if (!token.startsWith('--')) refuse('flag');
    const name = token.slice(2);
    if (!allowed.has(name) || raw.has(name)) refuse(name || 'flag');
    if ((SWITCHES as readonly string[]).includes(name)) { raw.set(name, ''); continue; }
    const value = rest[i + 1];
    if (value === undefined || value.startsWith('--') || value.length === 0 || value.length > 4096) refuse(name);
    raw.set(name, value);
    i += 1;
  }
  for (const name of spec.required) if (!raw.has(name)) refuse(name);
  if (spec.endpoint) {
    // Exactly one endpoint source; the devnet genesis is a constant, its program pin required.
    const rpc = raw.has('rpc'), cluster = raw.has('cluster');
    if (rpc === cluster) refuse('rpc');
    if (rpc && !raw.has('genesis')) refuse('genesis');
    if (cluster && raw.has('genesis')) refuse('genesis');
    if (cluster && !raw.has('upgrade-authority')) refuse('upgrade-authority');
  }
  const out: Record<string, unknown> = { command, cuPrice: 0n, progress: raw.has('progress') };
  let rpcUrl: string | undefined, genesis: string | undefined, devnet = false;
  for (const [name, value] of raw) {
    switch (name) {
      case 'rpc': rpcUrl = loopbackUrl(value); break;
      case 'genesis': genesis = addr(name, value); break;
      case 'cluster': if (value !== 'devnet') refuse(name); devnet = true; break;
      case 'upgrade-authority': out.upgradeAuthority = value === 'none' ? null : addr(name, value); break;
      case 'mint': out.mint = addr(name, value); break;
      case 'keeper': out.keeper = addr(name, value); break;
      case 'admin': out.admin = addr(name, value); break;
      case 'new-admin': out.newAdmin = addr(name, value); break;
      case 'new-keeper': out.newKeeper = addr(name, value); break;
      case 'keypair': case 'state': case 'journal': case 'births': out[name] = path(name, value); break;
      case 'upgrade-authority-keypair': out.upgradeAuthorityKeypair = path(name, value); break;
      case 'new-admin-keypair': out.newAdminKeypair = path(name, value); break;
      case 'reason':
        if (!Object.hasOwn(CANCEL_REASONS, value)) refuse(name);
        out.reason = CANCEL_REASONS[value as keyof typeof CANCEL_REASONS]; break;
      case 'battle-id': out.battleId = decimal(name, value, 0n, U64_MAX); break;
      case 'entry-amount': out.entryAmount = decimal(name, value, 1n, U64_MAX); break;
      case 'min-players': out.minPlayers = small(name, value, 2, 100_000); break;
      case 'join-deadline': out.joinDeadline = decimal(name, value, 1n, 2n ** 63n - 1n); break;
      case 'rules-hash':
        if (!/^[0-9a-f]{64}$/.test(value)) refuse(name);
        out.rulesHash = Uint8Array.from(value.match(/../g)!, h => parseInt(h, 16)); break;
      case 'tickets': out.tickets = Number(decimal(name, value, 1n, U32_MAX)); break;
      case 'to': out.to = Number(decimal(name, value, 1n, U32_MAX)); break;
      case 'round': out.round = small(name, value, 0, 23); break;
      case 'outcome': out.outcome = small(name, value, 1, 3); break;
      case 'cu-price': out.cuPrice = decimal(name, value, 0n, 100_000n); break;
      case 'max-wall-s': out.maxWallS = small(name, value, 1, 86_400); break;
      case 'progress': break;
      default: refuse(name);
    }
  }
  if (spec.endpoint) {
    if (devnet) out.endpoint = Object.freeze({ kind: 'devnet', url: BATTLE_DEVNET.url, genesis: BATTLE_DEVNET.genesisHash });
    else {
      // A loopback URL never reaches a public cluster's genesis: a local proxy to devnet would run
      // with neither the devnet pacing nor its program admission; mainnet-beta never.
      if (genesis === BATTLE_DEVNET.genesisHash) throw new RunnerRefusal('genesis', 'devnet over --rpc');
      if (genesis === MAINNET_BETA_GENESIS_HASH) throw new RunnerRefusal('genesis', 'mainnet-beta');
      out.endpoint = Object.freeze({ kind: 'loopback', url: rpcUrl!, genesis: genesis! });
    }
  }
  return Object.freeze(out) as CliArgs;
}
