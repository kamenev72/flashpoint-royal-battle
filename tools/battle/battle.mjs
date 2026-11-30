#!/usr/bin/env node
// FP-065 steps 3b, 4c, 4d-4 and 4d-10: the Battle keeper, player and admin CLI. Node glue only: every rule
// lives in the typed runner (`@flashpoint/client/battle/runner`), built by `sdk-dist`. Arguments are
// checked before any file or network access; key file paths are arguments and their bytes never
// leave memory. The endpoint is a literal loopback RPC (`--rpc`, `--genesis`) or devnet
// (`--cluster devnet`, its genesis compiled in): the operator's own RPC when the environment names
// one (`BATTLE_DEVNET_RPC_URL`: a secret, never printed or stored; the JSON line says only
// `"rpc":"env"`), else the public one (`"rpc":"public"`); loopback ignores the variable. The
// operator's fallback RPC (`BATTLE_DEVNET_RPC_FALLBACK_URL`, a secret too) stands behind it: the
// JSON line then adds `"rpc_fallback":true`, `rpc_fallback_ok` (the fallback answered the devnet
// genesis in this run) and `rpc_switches`, how often the calls moved between the two. With
// `--progress`, the first event on devnet is `{"event":"rpc","rpc":"env"|"public"}` (with
// `"fallback":true` when one is set), before any network call: a `run` shows which RPC it uses long
// before the match. With a fallback, `{"event":"rpc_check","rpc":"primary"|"fallback","ok":B}` says
// when an RPC's genesis check first passes or fails (and when that changes), and each move is
// `{"event":"rpc_switch","to":"fallback"|"primary"}`.
// `--upgrade-authority <ADDRESS|none>` (required on devnet) admits the program by its real key
// (`runner/admit.ts`).
//
// Commands: check; create, run (the keeper); join, top-up, pick, claim, refund (a player);
// init-config, set-config (the admin, on Config); cancel (the keeper for a match reason, anyone
// after the timeout); withdraw-fee (the admin). Outcome words and exit codes: `runner/commands.ts`
// (0 when the command's goal holds on chain: ok, created, exists, done with parity, cancelled,
// joined, confirmed, initialized, set, withdrawn, already; 1 for refused and stopped).
//
// A refusal before the first RPC call is one stderr line `battle refused: <category>`, for the
// state, keypair, error and rpc categories `battle refused: <category>: <detail>` with the detail
// from a closed set (the store's STATE_DETAILS, the runner's KEYPAIR_DETAILS, ERROR_DETAILS and
// RPC_DETAILS), with exit 1 and nothing on stdout; after it, exactly one JSON line goes to stdout,
// on failure too. No path, key, RPC URL or raw RPC payload is ever printed.
import { lstatSync } from 'node:fs';

const SCHEMA = 'fp065.battle-cli/v1';
const MAX_TEXT = 1 << 20, MAX_KEY = 1024;

/** category -> [closed detail set, fallback detail]; filled once the modules load. */
let closedDetails = {};
function refuseEarly(category, detail = '') {
  const closed = closedDetails[category];
  const shown = closed ? `${category}: ${closed[0].includes(detail) ? detail : closed[1]}` : category;
  process.stderr.write(`battle refused: ${shown}\n`);
  process.exit(1);
}

let runner, store_;
try {
  runner = await import('@flashpoint/client/battle/runner');
  store_ = await import('./store.mjs');
} catch {
  refuseEarly('sdk');
}
const { readPlainOrThrow, fileStore, STATE_DETAILS } = store_;
closedDetails = {
  state: [STATE_DETAILS, 'lock'], keypair: [runner.KEYPAIR_DETAILS, 'key'], error: [runner.ERROR_DETAILS, 'lossless JSON'], rpc: [runner.RPC_DETAILS, 'devnet rpc url'],
};
const { RunnerRefusal } = runner;
const refusedEarly = (e, fallback) => e instanceof RunnerRefusal ? refuseEarly(e.category, e.detail) : refuseEarly(fallback);

let args;
try { args = runner.parseCliArgs(process.argv.slice(2)); } catch (e) { refusedEarly(e, 'arguments'); }

/** The same before any RPC call: a failure is the early refusal `category` (with `detail`). */
function readPlain(path, max, category, detail = '') {
  try { return readPlainOrThrow(path, max); } catch { refuseEarly(category, detail); }
}

function readText(path, category) {
  const buf = readPlain(path, MAX_TEXT, category);
  try { return new TextDecoder('utf-8', { fatal: true }).decode(buf); } catch { refuseEarly(category); }
}

/** A Solana CLI key file: a JSON array of 64 bytes. The buffer is wiped after use. */
function readKey(path) {
  const buf = readPlain(path, MAX_KEY, 'keypair', 'key file');
  let bytes;
  try {
    const v = JSON.parse(buf.toString('utf8'));
    if (!Array.isArray(v) || v.length !== 64 || !v.every(x => Number.isInteger(x) && x >= 0 && x <= 255)) throw new Error('shape');
    bytes = Uint8Array.from(v);
    v.fill(0);
  } catch {
    refuseEarly('keypair', 'key shape');
  } finally {
    buf.fill(0);
  }
  return bytes;
}

/** The state directory: a real directory of this user, writable by nobody else. */
function checkStateDir(dir) {
  try {
    const s = lstatSync(dir);
    if (!s.isDirectory() || (typeof process.getuid === 'function' && s.uid !== process.getuid()) || (s.mode & 0o022) !== 0) throw new Error('dir');
  } catch {
    refuseEarly('state', 'state dir');
  }
}

/** The devnet RPC of this process (`runner.devnetRpcFromEnv`), null off devnet: every JSON line
 * names its kind, `public` or `env`, and whether a fallback stands behind it, never a URL. */
let devnetRpc = null;
/** How often the calls moved between the first RPC and the fallback (`rpc_switch` events). */
let rpcSwitches = 0;
/** Each RPC's last genesis check (`rpc_check` events): true, false, or none yet. */
const rpcChecks = {};
function print(obj, code) {
  const rpc = devnetRpc ? { rpc: devnetRpc.kind, ...(devnetRpc.fallback ? { rpc_fallback: true, rpc_fallback_ok: rpcChecks.fallback === true, rpc_switches: rpcSwitches } : {}) } : {};
  process.stdout.write(JSON.stringify({ schema: SCHEMA, command: args.command, ...rpc, ...obj }, (_k, v) => typeof v === 'bigint' ? v.toString() : v) + '\n');
  process.exit(code);
}
function refusalOf(e) {
  if (e instanceof RunnerRefusal) return { category: e.category, detail: e.detail };
  return { category: 'error', detail: '' };
}

// ----- offline: check the journal and births file -----
if (args.command === 'check') {
  const journal = readText(args.journal, 'journal'), births = readText(args.births, 'births');
  try {
    const m = await runner.loadMatch(journal, births);
    print({ outcome: 'ok', journal_sha256: m.journalSha256, births_sha256: m.birthsSha256, births: m.births.length, skipped: m.skipped.length, plan: m.plan.length, closes: m.closes.length }, 0);
  } catch (e) {
    refusedEarly(e, 'births');
  }
}

// ----- everything else reads files, then talks to the RPC -----
// The lossless transport needs JSON.rawJSON (Node 22 or later): refused before any file or network.
if (!runner.losslessJsonAvailable()) refuseEarly('error', 'lossless JSON');
// The operator's own devnet RPC and its fallback, checked before any file or network (`battle
// refused: rpc: devnet rpc url` or `devnet fallback rpc url`); unset or empty: the public one, and
// no fallback. Loopback ignores both variables.
if (args.endpoint.kind === 'devnet') {
  try { devnetRpc = runner.devnetRpcFromEnv(process.env[runner.DEVNET_RPC_ENV], process.env[runner.DEVNET_RPC_FALLBACK_ENV]); } catch (e) { refusedEarly(e, 'rpc'); }
}
let match = null;
if (args.command === 'create' || args.command === 'run') {
  const journal = readText(args.journal, 'journal'), births = readText(args.births, 'births');
  try { match = await runner.loadMatch(journal, births); } catch (e) { refusedEarly(e, 'births'); }
}
// Every key file first (payer, then the co-signer), then the wallet and its offline identity checks.
const keys = runner.keyFilePaths(args).map(readKey);
let wallet;
try {
  wallet = await runner.walletFromKeyBytes(keys[0], keys.slice(1));
  runner.checkCommandKeys(args, wallet);
} catch (e) {
  refusedEarly(e, 'keypair');
} finally {
  for (const k of keys) k.fill(0);
}
checkStateDir(args.state);
const role = runner.commandRole(args.command);
const subject = await runner.commandSubject(args);
// Admission pins the program and the genesis to exactly this binding's (`commandBinding`).
let binding;
try { binding = runner.commandBinding(args, subject, wallet.address, match); } catch (e) { refusedEarly(e, 'arguments'); }
let store;
try { store = fileStore(args.state, `${role}-${subject}-${wallet.address}.json`); } catch (e) { refusedEarly(e, 'state'); }
// The state file as the lock found it: until this run opens it nobody writes it, so a `stopped`
// line printed before that (a stop during admission, a second signal) reads `in_flight` here.
let inFlightAtLock;
try { inFlightAtLock = runner.inFlightAtLock(args, binding, await store.load()); } catch { inFlightAtLock = undefined; }

// The first SIGINT/SIGTERM/SIGHUP stops at the next step; a second one prints the one JSON line
// ('stopped', with `in_flight`) and exits at once. Exiting between two steps is safe: the state is
// written before every send, atomically, and the exit handler removes only this process's own lock.
let stop = false;
let openState = null;
/** The one `stopped` line: `in_flight` from the open state, or from the state file as the lock
 * found it; none for `run` and for a state this command cannot read (`inFlightAtLock`). */
function printStopped(extra = {}) {
  const inFlight = openState ? runner.commandInFlight(args, openState) : inFlightAtLock;
  print({ outcome: 'stopped', ...runner.subjectField(args.command, subject), ...extra, ...(inFlight !== undefined ? { in_flight: inFlight } : {}) }, 1);
}
for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
  process.on(sig, () => {
    if (stop) printStopped({ signal: sig });
    stop = true;
  });
}
const progress = args.progress ? e => process.stderr.write(JSON.stringify(e) + '\n') : undefined;
// The first progress event names the devnet RPC's kind, never its URL (step 4d-5), and a fallback.
if (progress && devnetRpc) progress({ event: 'rpc', rpc: devnetRpc.kind, ...(devnetRpc.fallback ? { fallback: true } : {}) });
const rpcHooks = {
  onSwitch: to => {
    rpcSwitches += 1;
    progress?.({ event: 'rpc_switch', to });
  },
  onCheck: (role, ok) => {
    if (rpcChecks[role] === ok) return;
    rpcChecks[role] = ok;
    progress?.({ event: 'rpc_check', rpc: role, ok });
  },
};
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const clockMs = () => Date.now();
// Set before admission: every read retry, admission's included, stops at it (`run`: its own bound).
const deadlineAt = args.command === 'run'
  ? (args.maxWallS ? clockMs() + args.maxWallS * 1000 : Infinity)
  : clockMs() + (args.maxWallS ? args.maxWallS * 1000 : runner.PLAYER_TIMEOUT_MS);
const shouldStop = () => stop || clockMs() > deadlineAt;

try {
  // The transport, only now: no refusal above touches the network.
  const port = runner.endpointChain(args.endpoint, devnetRpc ?? undefined, rpcHooks);
  let admission;
  try {
    admission = await runner.admitForCommand(port, runner.admissionInput(args, wallet), { sleep, shouldStop });
  } catch (e) {
    if (e instanceof RunnerRefusal && e.category === 'stopped') printStopped();
    print({ outcome: 'refused', refusal: e instanceof RunnerRefusal ? refusalOf(e) : { category: 'admission', detail: '' } }, 1);
  }
  const { admitted, deployment } = admission;
  const evidence = deployment ? { deployment: runner.deploymentReport(deployment) } : {};
  const state = await runner.RunnerState.open(store, binding);
  openState = state;
  const report = await runner.runCommand(
    { args, chain: port, wallet, state, subject, admitted, deployment, match, reviewFingerprint: await runner.reviewFingerprintOf(binding) },
    { sleep, clockMs, deadlineAt, shouldStop: () => stop, ...(progress ? { progress } : {}), ...runner.endpointRunOptions(args.endpoint) });
  print({ ...report, ...evidence }, runner.exitCode(args.command, report));
} catch (e) {
  if (e instanceof RunnerRefusal && e.category === 'stopped') printStopped();
  print({ outcome: 'refused', refusal: refusalOf(e) }, 1);
}
