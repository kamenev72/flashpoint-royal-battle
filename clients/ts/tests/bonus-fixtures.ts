/** Shared FP-064 test fixtures: the round-5 parity vectors the program's own parity test reads. */
import { readFileSync } from 'node:fs';
import { repoRoot } from '../tools/codegen.mjs';
import type { BonusFrozen, BonusScalars } from '../src/bonus.js';
import type { BuyRecord } from '../src/generated/index.js';

export type ParityWallet = { id: number; count: number; chain: string; pay: bigint; valve: bigint };
export type ParityMarket = { index: number; k: number; frozen: BonusFrozen; records: [number, BuyRecord][]; chain: string; scalars: BonusScalars; probed: boolean; wallets: ParityWallet[]; paid: bigint };

/** The round-5 vectors the program's parity test reads (programs/market/fixtures/bonus_parity.txt). */
export function parityMarkets(): ParityMarket[] {
  const markets: ParityMarket[] = [];
  const field = (words: string[], name: string) => words[words.indexOf(name) + 1]!;
  for (const line of readFileSync(repoRoot() + '/programs/market/fixtures/bonus_parity.txt', 'utf8').split('\n')) {
    const words = line.trim().split(/\s+/), last = markets[markets.length - 1]!;
    switch (words[0]) {
      case 'market': markets.push({ index: Number(words[1]), k: Number(field(words, 'k')), frozen: { winningOutcome: Number(field(words, 'w')), rFinal: BigInt(field(words, 'R')), sWinner: BigInt(field(words, 'S')), answerSince: Number(field(words, 'ans')) }, records: [], chain: '', scalars: { tau: 0n, k: 0n, lam: 0n }, probed: false, wallets: [], paid: 0n }); break;
      case 'rec': last.records.push([Number(words[1]), { outcome: Number(words[2]), since: Number(words[3]), shares: BigInt(words[4]!), gross: BigInt(words[5]!) }]); break;
      case 'chain': last.chain = words[1]!; break;
      // As the Rust parser: the first probe is the level the keeper finds and must be
      // accepted; the vectors' claims use its scalars.
      case 'probe': if (!last.probed) {
        if (words[8] !== 'accept') throw new Error(`market ${last.index}: first probe rejected`);
        last.scalars = { tau: BigInt(words[9]!), k: BigInt(words[10]!), lam: BigInt(words[11]!) }; last.probed = true;
      } break;
      case 'wallet': last.wallets.push({ id: Number(words[1]), count: Number(field(words, 'count')), chain: words[5]!, pay: BigInt(field(words, 'pay')), valve: BigInt(field(words, 'valve')) }); break;
      case 'end': last.paid = BigInt(field(words, 'paid')); break;
    }
  }
  return markets;
}
