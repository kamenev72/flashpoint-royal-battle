/** Exact slippage arithmetic; quote values come only from authenticated simulation. */
export const DEFAULT_TOLERANCE_BPS = 1000;
export const TOLERANCE_PRESETS = Object.freeze([100,500,1000,2000]);
export function tolerance(bps: number | undefined): number {
  if (typeof bps !== 'number' || !Number.isInteger(bps) || bps < 0 || bps > 2000) throw new Error('Tolerance must be an explicit integer in 0..2000 bps');
  return bps;
}
export function minimumShares(shares: bigint, bps: number | undefined): bigint {
  if (typeof shares !== 'bigint' || shares < 0n || shares >= 1n<<128n) throw new Error('Invalid u128 shares');
  return (shares*BigInt(10000-tolerance(bps))+9999n)/10000n;
}
export async function fingerprint(bytes: Uint8Array): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new Uint8Array(bytes));
  return Array.from(new Uint8Array(digest), v => v.toString(16).padStart(2,'0')).join('');
}
