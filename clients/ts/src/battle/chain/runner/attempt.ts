/** What a persisted attempt asks the program for: the arguments of its Battle instruction, decoded
 * from the packet's message. A command run again with other arguments while an earlier attempt of
 * its key can still land must not resend that attempt's bytes as its own (review 3b-3 #8 and 3b-4). */
import { getCompiledTransactionMessageDecoder } from '@solana/kit';
import type { JournalRecord } from '../../../journal.js';
import { decodeBase64 } from '../../../transaction.js';
import {
  CANCEL_DISCRIMINATOR, CREATE_BATTLE_DISCRIMINATOR, getCancelInstructionDataDecoder, getCreateBattleInstructionDataDecoder,
  getInitConfigInstructionDataDecoder, getJoinInstructionDataDecoder, getSetConfigInstructionDataDecoder, getSubmitPickInstructionDataDecoder,
  INIT_CONFIG_DISCRIMINATOR, JOIN_DISCRIMINATOR, SET_CONFIG_DISCRIMINATOR, SUBMIT_PICK_DISCRIMINATOR, WITHDRAW_FEE_DISCRIMINATOR,
  type CreateBattleInstructionData,
} from '../generated/instructions/index.js';

export type AttemptArgs =
  | Readonly<{ op: 'join'; tickets: number }>
  | Readonly<{ op: 'pick'; outcome: number }>
  | Readonly<{ op: 'create'; args: CreateBattleInstructionData }>
  | Readonly<{ op: 'cancel'; reason: number }>
  /** `treasury`: account 3 (config, admin, new admin, treasury). */
  | Readonly<{ op: 'set-config'; admin: string; keeper: string; treasury: string }>
  /** `mint`, `treasury`: accounts 4 and 5 (config, payer, upgrade authority, program data, mint, treasury, system). */
  | Readonly<{ op: 'init-config'; admin: string; keeper: string; mint: string; treasury: string }>
  | Readonly<{ op: 'withdraw-fee' }>;

const startsWith = (data: Uint8Array, d: ArrayLike<number>) => data.length >= d.length && Array.from(d).every((x, i) => data[i] === x);

/** The arguments a persisted attempt carries (join tickets, pick outcome, create parameters, cancel
 * reason, Config values), or null (another instruction, or an unreadable packet: callers treat that
 * as other arguments). */
export function attemptArgs(r: JournalRecord, program: string): AttemptArgs | null {
  try {
    const p = JSON.parse(r.packet!) as { messageBase64: string };
    const m = getCompiledTransactionMessageDecoder().decode(decodeBase64(p.messageBase64));
    if (m.version !== 'legacy') return null; // Battle packets are legacy messages
    for (const ix of m.instructions) {
      if (m.staticAccounts[ix.programAddressIndex] !== program) continue;
      const data = Uint8Array.from(ix.data ?? []);
      const account = (i: number) => { const k = m.staticAccounts[ix.accountIndices?.[i] ?? -1]; if (k === undefined) throw new Error('account'); return String(k); };
      if (startsWith(data, JOIN_DISCRIMINATOR)) return { op: 'join', tickets: getJoinInstructionDataDecoder().decode(data).tickets };
      if (startsWith(data, SUBMIT_PICK_DISCRIMINATOR)) return { op: 'pick', outcome: getSubmitPickInstructionDataDecoder().decode(data).outcome };
      if (startsWith(data, CREATE_BATTLE_DISCRIMINATOR)) return { op: 'create', args: getCreateBattleInstructionDataDecoder().decode(data) };
      if (startsWith(data, CANCEL_DISCRIMINATOR)) return { op: 'cancel', reason: getCancelInstructionDataDecoder().decode(data).reason };
      if (startsWith(data, SET_CONFIG_DISCRIMINATOR)) {
        const a = getSetConfigInstructionDataDecoder().decode(data);
        return { op: 'set-config', admin: String(a.admin), keeper: String(a.keeper), treasury: account(3) };
      }
      if (startsWith(data, INIT_CONFIG_DISCRIMINATOR)) {
        const a = getInitConfigInstructionDataDecoder().decode(data);
        return { op: 'init-config', admin: String(a.admin), keeper: String(a.keeper), mint: account(4), treasury: account(5) };
      }
      if (startsWith(data, WITHDRAW_FEE_DISCRIMINATOR)) return { op: 'withdraw-fee' };
    }
  } catch { /* unreadable */ }
  return null;
}

export type CreateArgsInput = Readonly<{
  battleId: bigint; matchId: ArrayLike<number>; rulesHash: ArrayLike<number>; entryAmount: bigint;
  minPlayers: number; joinDeadline: bigint; windowSecs: bigint; deltaSecs: bigint;
}>;
const sameBytes = (a: ArrayLike<number>, b: ArrayLike<number>) => a.length === b.length && Array.from(a).every((x, i) => x === b[i]);

/** Whether a persisted create attempt carries exactly these battle parameters. */
export function sameCreateArgs(r: JournalRecord, program: string, p: CreateArgsInput): boolean {
  const a = attemptArgs(r, program);
  if (!a || a.op !== 'create') return false;
  const x = a.args;
  return x.battleId === p.battleId && sameBytes(x.matchId, p.matchId) && sameBytes(x.rulesHash, p.rulesHash) && x.entryAmount === p.entryAmount
    && x.minPlayers === p.minPlayers && x.joinDeadline === p.joinDeadline && x.windowSecs === p.windowSecs && x.deltaSecs === p.deltaSecs;
}
