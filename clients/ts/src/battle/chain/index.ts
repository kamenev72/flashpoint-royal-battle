/** Battle chain client: generated ABI (`./generated`), admission (Config, mint, cluster, and the
 * deployed program by its real key), player, keeper and admin operations, the keeper's plan executor
 * and the measured compute-unit limits. Exported as `@flashpoint/client/battle`, apart from the
 * market ABI whose names it shares. `program.ts` is re-exported by name: its pin-taking check
 * (`checkBattleProgram`) stays a module export for tests. */
export * from './generated/index.js';
export * from './admission.js';
export * from './operations.js';
export * from './keeper.js';
export * from './admin.js';
export * from './driver.js';
export * from './cu.js';
export { admitBattleProgram, BATTLE_ELF, findBattleProgramDataPda, LOADER_V3, MAX_PROGRAM_DATA } from './program.js';
export type { BattleDeployment, ProgramExpectation, ProgramObservation } from './program.js';
