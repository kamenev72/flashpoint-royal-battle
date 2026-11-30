/** Compute-unit limits of the Battle instructions, equal to `flashpoint_battle::cu` (Rust owns
 * them; `tests/battle-chain-operations.test.ts` compares them with
 * `reports/battle/cu_profile.json`). Shapes with SPL Token calls include their cost on a real
 * validator (Agave 3.1.10, measured by `battle_localhost`), which LiteSVM understates.
 * `createAtaIdempotent` covers the associated-token create that claim and refund prepend. */
export const BATTLE_CU = Object.freeze({
  initConfig: 72_000,
  setConfig: 7_000,
  createBattle: 86_000,
  join: 63_000,
  addTickets: 22_000,
  startBattle: 3_000,
  openRound: 6_000,
  closeWindow: 6_000,
  submitPick: 9_000,
  resolveRound: 54_000,
  halftime: 6_000,
  endMatch: 6_000,
  finalize: 3_000,
  claimPrize: 23_000,
  cancel: 6_000,
  refund: 22_000,
  withdrawFee: 20_000,
  createAtaIdempotent: 45_000,
} as const);
export type BattleCuShape = keyof typeof BATTLE_CU;
