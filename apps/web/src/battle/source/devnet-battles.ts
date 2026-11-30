// Battles the viewer lists (FP-066 step 4): the battles FP-065 ran on devnet, as
// reports/battle/devnet-runs.md records them (tests/battle-devnet-read.test.ts: every battle listed
// here must be in that report).
// The match events of both were the synthetic journal fp065-localhost; the players were the operator's
// own wallets. A new battle joins this list when its report row lands.
export type DevnetBattle = Readonly<{address: string; title: string; note: string}>;

export const DEVNET_BATTLES: readonly DevnetBattle[] = Object.freeze([
  Object.freeze({address: 'GGEWjN2BuEb5UkmCZSCFzD41jEwPdpqQWtZnXsrSPU3L', title: 'Battle 1, 20 Nov 2026', note: 'Synthetic match events, operator wallets. Public RPC: the keeper ran late and 4 of 7 rounds were voided as opened late.'}),
  Object.freeze({address: 'EasbkK87oDbYrUkm49FjkvSTKsSRtWCEmKsrgSQDb1yX', title: 'Battle 2, 20 Nov 2026', note: 'Synthetic match events, operator wallets. Operator RPC: all 7 rounds as the journal expects.'}),
]);
