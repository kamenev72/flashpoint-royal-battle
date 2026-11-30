// What a viewer can check on one Battle account alone (FP-066 step 4): the money and the rules the
// program enforced, recomputed from the public bytes. Each check mirrors the code that wrote the
// fields (programs/battle/src/logic.rs, engine.rs). A failed check means the account disagrees with
// the rules as this page reads them; it is shown, never hidden, and nothing on the page depends on it.
import type {Battle} from '@flashpoint/client/battle/generated';
import {BATTLE_STATE, FREE_SLOT, HALFTIME_STEP, MAX_ROUNDS, MAX_STEPS, ROUND_STATUS} from '../source/types';
import {CELLS, MAX_OPEN, MAX_OUTCOMES, REASON, bonusEligible, cellPick, roundFee, split} from './rules';
import type {VaultRead} from '../source/devnet-read';

export type VerifyId = 'entries' | 'fees' | 'payout' | 'refunds' | 'vault' | 'crowd' | 'rounds' | 'order';
/** `pending`: the check applies only in a later state (the payout after finalize); `na`: it never will (a refund in a finalized battle, a payout in a cancelled one). */
export type VerifyStatus = 'pass' | 'fail' | 'pending' | 'na';
export type VerifyResult = Readonly<{id: VerifyId; status: VerifyStatus; detail: string}>;

const pass = (id: VerifyId, detail: string): VerifyResult => Object.freeze({id, status: 'pass', detail});
const fail = (id: VerifyId, detail: string): VerifyResult => Object.freeze({id, status: 'fail', detail});
const pending = (id: VerifyId, detail: string): VerifyResult => Object.freeze({id, status: 'pending', detail});
const na = (id: VerifyId, detail: string): VerifyResult => Object.freeze({id, status: 'na', detail});

/** `n word` or `n words`. */
const count = (n: number, word: string): string => `${n} ${word}${n === 1 ? '' : 's'}`;

/** Tickets bought times the ticket price: every unit that entered the vault (logic::buy_tickets). */
export function entriesPaid(b: Battle): bigint {
  return BigInt(b.tickets) * b.entryAmount;
}

function started(b: Battle): boolean {
  return b.startedAt !== 0n || b.state === BATTLE_STATE.live || b.state === BATTLE_STATE.ended || b.state === BATTLE_STATE.final;
}

/** The applied steps in application order: round indexes and the halftime marker. */
function appliedSteps(b: Battle): readonly number[] {
  return Array.from(b.steps.slice(0, Math.min(b.stepsLen, MAX_STEPS)));
}

/** pot + fees == tickets × price while live; before the start the pot is 0; a cancel returns the fees (logic::start, cancel). */
function checkEntries(b: Battle): VerifyResult {
  const paid = entriesPaid(b);
  const sum = `${count(b.tickets, 'ticket')} × ${b.entryAmount} = ${paid}`;
  switch (b.state) {
    case BATTLE_STATE.joining:
      return b.pot === 0n && b.feeTotal === 0n ? pass('entries', `${sum}; the pot is set at the start`) : fail('entries', `before the start pot ${b.pot} and fees ${b.feeTotal} must be 0`);
    case BATTLE_STATE.cancelled:
      if (b.feeTotal !== 0n) return fail('entries', `a cancelled battle keeps no fee, fees ${b.feeTotal}`);
      // Cancelled before the start (too few players, or a cancel while joining) the pot was never set;
      // cancelled after it, the pot is every ticket's price again (logic::start, cancel).
      if (started(b) ? b.pot !== paid : b.pot !== 0n) return fail('entries', `cancelled ${started(b) ? 'after' : 'before'} the start: pot ${b.pot}, expected ${started(b) ? paid : 0n}`);
      return pass('entries', `${sum}; every ticket is refunded at its price`);
    case BATTLE_STATE.live:
    case BATTLE_STATE.ended:
    case BATTLE_STATE.final:
      return b.pot + b.feeTotal === paid ? pass('entries', `pot ${b.pot} + fees ${b.feeTotal} = ${sum}`) : fail('entries', `pot ${b.pot} + fees ${b.feeTotal} ≠ ${sum}`);
    default:
      return fail('entries', `unknown battle state ${b.state}`);
  }
}

/**
 * Each counted round took floor(pot × 2%) of the pot as it stood when the round applied, in the
 * order of `steps` (logic::resolve_round, engine::round_fee); every other round took nothing.
 */
function checkFees(b: Battle): VerifyResult {
  if (!started(b)) return b.feeTotal === 0n && b.roundsLen === 0 ? pass('fees', 'no round has applied') : fail('fees', 'fees or rounds before the start');
  let pot = entriesPaid(b);
  let total = 0n;
  const applied = new Set<number>();
  for (const step of appliedSteps(b)) {
    if (step === HALFTIME_STEP) continue;
    const r = b.rounds[step];
    if (r === undefined) return fail('fees', `step names round ${step}, which does not exist`);
    applied.add(step);
    const expected = r.reason === REASON.counted ? roundFee(pot) : 0n;
    if (r.fee !== expected) return fail('fees', `round ${step + 1}: fee ${r.fee}, expected ${expected} (2% of pot ${pot}, rounded down)`);
    pot -= expected;
    total += expected;
  }
  for (let k = 0; k < MAX_ROUNDS; k += 1) {
    const r = b.rounds[k];
    if (r !== undefined && !applied.has(k) && r.fee !== 0n) return fail('fees', `round ${k + 1} has not applied but holds fee ${r.fee}`);
  }
  // A cancel gives the fees back (pot += fee_total, fee_total = 0); the per-round fees stay recorded.
  if (b.state === BATTLE_STATE.cancelled) return pass('fees', `${count(applied.size, 'applied round')} took ${total} before the cancel; returned to the pot`);
  if (b.feeTotal !== total) return fail('fees', `fees ${b.feeTotal} ≠ the sum of round fees ${total}`);
  if (b.pot !== pot) return fail('fees', `pot ${b.pot} ≠ ${pot} after the round fees`);
  return pass('fees', `${count(applied.size, 'applied round')} took ${total} in all`);
}

/** prize × surviving tickets + dust + fees == tickets × price; prize and dust are the equal split (logic::finalize, engine::split). */
function checkPayout(b: Battle): VerifyResult {
  if (b.state !== BATTLE_STATE.final) {
    if (b.prize !== 0n || b.dust !== 0n || b.claimed !== 0 || b.feeWithdrawn !== 0) return fail('payout', `prize ${b.prize}, dust ${b.dust}, claims ${b.claimed} or a fee withdrawal before finalize`);
    return b.state === BATTLE_STATE.cancelled ? na('payout', 'a cancelled battle pays no prize') : pending('payout', 'the prize is fixed when the battle is finalized');
  }
  if (b.feeWithdrawn !== 0 && b.feeWithdrawn !== 1) return fail('payout', `fee_withdrawn ${b.feeWithdrawn}`);
  const share = split(b.pot, b.alive);
  if (share === null) return fail('payout', 'finalized without a surviving ticket');
  if (share.prize !== b.prize || share.dust !== b.dust) return fail('payout', `prize ${b.prize} and dust ${b.dust} ≠ split of pot ${b.pot} between ${b.alive} tickets (${share.prize}, ${share.dust})`);
  const paid = entriesPaid(b);
  const out = b.prize * BigInt(b.alive) + b.dust + b.feeTotal;
  if (out !== paid) return fail('payout', `${b.prize} × ${b.alive} + dust ${b.dust} + fees ${b.feeTotal} = ${out} ≠ ${paid}`);
  if (b.claimed > b.alive) return fail('payout', `${b.claimed} tickets claimed, only ${b.alive} survived`);
  return pass('payout', `${b.prize} × ${count(b.alive, 'surviving ticket')} + dust ${b.dust} + fees ${b.feeTotal} = ${paid}; ${b.claimed} claimed`);
}

/** A refund pays each ticket its price once, only in a cancelled battle (logic::refund). */
function checkRefunds(b: Battle): VerifyResult {
  if (b.state !== BATTLE_STATE.cancelled) {
    if (b.refunded !== 0) return fail('refunds', `${b.refunded} tickets refunded in a battle that is not cancelled`);
    // After full time nobody can cancel (logic::cancel refuses ENDED and FINAL), so refunds never come.
    if (b.state === BATTLE_STATE.ended || b.state === BATTLE_STATE.final) return na('refunds', 'after full time a battle cannot be cancelled, so it refunds nothing');
    return pending('refunds', 'refunds open only if the battle is cancelled');
  }
  if (b.claimed !== 0 || b.prize !== 0n) return fail('refunds', 'a cancelled battle pays no prize');
  return b.refunded <= b.tickets ? pass('refunds', `${b.refunded} of ${count(b.tickets, 'ticket')} refunded`) : fail('refunds', `${b.refunded} tickets refunded, only ${b.tickets} bought`);
}

/**
 * The two histograms hold the alive crowd: tickets and wallets per (lives, pick in each open slot),
 * summing to alive and alive_wallets; a wallet holds at least one ticket; no cell keeps a pick in a
 * free slot (engine::apply_round frees it).
 */
function checkCrowd(b: Battle): VerifyResult {
  if (b.hist.length !== CELLS || b.histWallets.length !== CELLS) return fail('crowd', 'histogram size');
  let tickets = 0;
  let wallets = 0;
  let twoLives = 0;
  for (let c = 0; c < CELLS; c += 1) {
    const t = b.hist[c]!;
    const w = b.histWallets[c]!;
    if (w > t || (t > 0) !== (w > 0)) return fail('crowd', `cell ${c}: ${t} tickets held by ${w} wallets`);
    if (t === 0) continue;
    for (let s = 0; s < MAX_OPEN; s += 1) {
      if (cellPick(c, s) !== 0 && b.slots[s] === FREE_SLOT) return fail('crowd', `cell ${c} keeps a pick in free slot ${s}`);
    }
    tickets += t;
    wallets += w;
    if (c >= CELLS / 2) twoLives += t;
  }
  if (tickets !== b.alive || wallets !== b.aliveWallets) return fail('crowd', `histograms hold ${tickets} tickets and ${wallets} wallets, the battle says ${b.alive} and ${b.aliveWallets}`);
  if (b.alive > b.tickets || b.aliveWallets > b.players) return fail('crowd', `alive ${b.alive}/${b.aliveWallets} above bought ${b.tickets}/${b.players}`);
  if (b.state === BATTLE_STATE.joining && (b.alive !== b.tickets || b.aliveWallets !== b.players)) return fail('crowd', 'before the start everyone is alive');
  if (started(b) && b.state !== BATTLE_STATE.cancelled && b.alive === 0) return fail('crowd', 'a counted round always leaves someone alive');
  return pass('crowd', `${b.aliveWallets} of ${count(b.players, 'wallet')} alive with ${b.alive} of ${count(b.tickets, 'ticket')}; ${count(twoLives, 'ticket')} with a second life`);
}

function tallyOf(tally: readonly number[]): readonly [number, number, number] {
  return [tally[0] ?? 0, tally[1] ?? 0, tally[2] ?? 0];
}

/** Each round's stored outcome follows from its tally and answer (logic::resolve_round, engine::reason, majority, bonus_eligible). */
function checkRound(b: Battle, k: number, timesApplied: number): string | null {
  const r = b.rounds[k]!;
  const name = `round ${k + 1}`;
  if (r.outcomes < 2 || r.outcomes > MAX_OUTCOMES) return `${name}: ${r.outcomes} outcomes`;
  const tally = tallyOf(r.tally);
  if (tally.slice(r.outcomes).some(t => t !== 0)) return `${name}: picks on an outcome it does not have`;
  const picked = tally.reduce((a, t) => a + t, 0);
  if (picked > b.tickets) return `${name}: ${picked} tickets picked, ${b.tickets} bought`;
  if (r.status === ROUND_STATUS.open) {
    if (timesApplied !== 0 || r.reason !== 0 || r.winner !== 0 || r.majority !== 0 || r.bonus !== 0) return `${name}: open but holds a result`;
    if (b.slots[r.slot] !== k) return `${name}: open but not in its slot`;
    return null;
  }
  if (r.status !== ROUND_STATUS.applied) return `${name}: status ${r.status}`;
  if (timesApplied !== 1) return `${name}: applied ${timesApplied} times in the step log`;
  if (r.winner > r.outcomes || r.majority > r.outcomes) return `${name}: answer or majority outside its outcomes`;
  const best = Math.max(...tally.slice(0, r.outcomes));
  if (picked === 0 ? r.majority !== 0 : r.majority === 0 || tally[r.majority - 1] !== best) return `${name}: majority ${r.majority} is not a most picked outcome`;
  if (r.eventTs < r.openTs + b.windowSecs + b.deltaSecs && r.winner !== 0) return `${name}: answered inside its first window plus margin, so it must be void`;
  switch (r.reason) {
    case REASON.void:
      if (r.winner !== 0) return `${name}: void with an answer`;
      break;
    case REASON.nobodyPicked:
      if (r.winner === 0 || picked !== 0) return `${name}: "nobody picked" needs an answer and no picks`;
      break;
    case REASON.counted:
    case REASON.everyoneWrong:
    case REASON.loneSurvivor:
      if (r.winner === 0 || r.majority === 0) return `${name}: reason ${r.reason} needs an answer and a majority`;
      break;
    default:
      return `${name}: reason ${r.reason}`;
  }
  if (r.bonus !== 0 && r.bonus !== 1) return `${name}: bonus ${r.bonus}`;
  const eligible = r.reason === REASON.counted && r.openHalf === 2 && bonusEligible(tally, r.winner);
  if ((r.bonus === 1) !== eligible) return `${name}: bonus ${r.bonus}, the rule gives ${eligible ? 1 : 0} (opened in half ${r.openHalf}, answer picked by ${tally[r.winner - 1] ?? 0} of ${picked} tickets)`;
  return null;
}

function checkRounds(b: Battle): VerifyResult {
  if (b.roundsLen > MAX_ROUNDS) return fail('rounds', `${b.roundsLen} rounds`);
  const steps = appliedSteps(b);
  const counts = new Map<number, number>();
  for (const step of steps) counts.set(step, (counts.get(step) ?? 0) + 1);
  if ((counts.get(HALFTIME_STEP) ?? 0) > 1) return fail('rounds', 'two halftime steps');
  for (const step of counts.keys()) if (step !== HALFTIME_STEP && step >= b.roundsLen) return fail('rounds', `step names round ${step + 1} of ${b.roundsLen}`);
  let open = 0;
  let counted = 0;
  let bonuses = 0;
  for (let k = 0; k < b.roundsLen; k += 1) {
    const problem = checkRound(b, k, counts.get(k) ?? 0);
    if (problem !== null) return fail('rounds', problem);
    const r = b.rounds[k]!;
    if (r.status === ROUND_STATUS.open) open += 1;
    if (r.reason === REASON.counted) counted += 1;
    if (r.bonus === 1) bonuses += 1;
  }
  for (let k = b.roundsLen; k < MAX_ROUNDS; k += 1) if (b.rounds[k] !== undefined && b.rounds[k]!.status !== 0) return fail('rounds', `round ${k + 1} beyond rounds_len is used`);
  const busy = Array.from(b.slots).filter(s => s !== FREE_SLOT).length;
  if (open !== b.openCount || busy !== b.openCount) return fail('rounds', `${open} open rounds, ${busy} busy slots, open_count ${b.openCount}`);
  return pass('rounds', `${count(b.roundsLen, 'round')}: ${counted} counted, ${b.roundsLen - open - counted} not counted, ${open} open; ${bonuses} gave a bonus life`);
}

/**
 * Rounds apply in canonical order: (answer time, round index) strictly increasing, the halftime step
 * between the halves, each round answered in the half it applied in (engine::in_canonical_order,
 * logic::resolve_round, halftime).
 */
function checkOrder(b: Battle): VerifyResult {
  let last: readonly [bigint, number] = [0n, 0];
  let half = 1;
  for (const step of appliedSteps(b)) {
    if (step === HALFTIME_STEP) {
      half = 2;
      continue;
    }
    const r = b.rounds[step];
    if (r === undefined) return fail('order', `step names round ${step + 1}`);
    if (!(r.eventTs > last[0] || (r.eventTs === last[0] && step + 1 > last[1]))) return fail('order', `round ${step + 1} applied out of order (answer time ${r.eventTs})`);
    if (r.answerHalf !== half) return fail('order', `round ${step + 1} answered in half ${r.answerHalf}, applied in half ${half}`);
    last = [r.eventTs, step + 1];
  }
  if (b.lastEventTs !== last[0] || b.lastRoundPlusOne !== last[1]) return fail('order', 'last applied round does not match the step log');
  if (!started(b) && b.phase !== 0) return fail('order', `phase ${b.phase} before the start`);
  if (started(b) && b.state !== BATTLE_STATE.cancelled && b.phase !== half) return fail('order', `phase ${b.phase}, the step log says half ${half}`);
  return pass('order', `${count(appliedSteps(b).length, 'step')} in canonical order`);
}

/**
 * What the vault must still hold: every ticket's price, less the prizes claimed (prize per claimed
 * ticket), the refunds (price per refunded ticket) and, once withdrawn, the fees and dust
 * (lib.rs claim_prize, refund, withdraw_fee; logic::take_fee).
 */
export function vaultExpected(b: Battle): bigint {
  const withdrawn = b.feeWithdrawn !== 0 ? b.feeTotal + b.dust : 0n;
  return entriesPaid(b) - b.prize * BigInt(b.claimed) - b.entryAmount * BigInt(b.refunded) - withdrawn;
}

/** The vault's token balance against the account's own books. Anyone can send tokens to a token account, so more is a surplus, never a failure. */
function checkVault(b: Battle, vault: VaultRead): VerifyResult {
  if ('problem' in vault) return fail('vault', vault.problem);
  const vaultAmount = vault.amount;
  const expected = vaultExpected(b);
  if (vaultAmount < expected) return fail('vault', `the vault holds ${vaultAmount}, the battle owes ${expected}`);
  const extra = vaultAmount - expected;
  return pass('vault', `the vault holds ${vaultAmount}${extra === 0n ? ', exactly what the battle owes' : `: ${expected} owed and ${extra} sent from outside`}`);
}

/**
 * Every check, in display order. `vault` is the vault read in the same bank as the battle (null when
 * there is no chain, as in MODEL). Pure: the same bytes give the same results.
 */
export function verifyBattle(b: Battle, vault: VaultRead | null = null): readonly VerifyResult[] {
  const vaultCheck = vault === null ? [] : [checkVault(b, vault)];
  return Object.freeze([checkEntries(b), checkFees(b), checkPayout(b), checkRefunds(b), ...vaultCheck, checkCrowd(b), checkRounds(b), checkOrder(b)]);
}
