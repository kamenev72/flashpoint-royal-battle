/** A typed stop of the keeper runner or the CLI: a category for the operator, never a path, a key
 * or raw RPC data. */
export type RunnerRefusalCategory =
  | 'arguments' | 'sdk' | 'journal' | 'births' | 'plan' | 'keypair' | 'state'
  | 'genesis' | 'admission' | 'chain' | 'rpc' | 'funds' | 'program-refused' | 'stalled'
  /** Not a refusal: a stop the operator asked for (a signal) reached a wait; the run reports 'stopped'. */
  | 'stopped';

export class RunnerRefusal extends Error {
  readonly category: RunnerRefusalCategory;
  /** Public detail only (an op key, a program error code, a plan reason). */
  readonly detail: string;
  constructor(category: RunnerRefusalCategory, detail = '') {
    super(`battle runner refused: ${category}${detail ? ` (${detail})` : ''}`);
    this.name = 'RunnerRefusal';
    this.category = category;
    this.detail = detail;
  }
}
