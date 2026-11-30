import {copy} from '../copy';
import { formatUsdc, U64_MAX, U128_MAX } from '@flashpoint/client';
export type MoneyValueProps = Readonly<{amount: bigint | null; unit: 'USDC' | 'SOL' | 'shares' | 'tokens'; label?: string}>;
/** Exact finite decimal for a Q64 rational; never a rounded quote or Number. */
function shares(value: bigint): string {
  if (value < 0n || value > U128_MAX) throw new Error('Share bounds');
  const denominator = 1n << 64n;
  const remainder = value % denominator;
  const fraction = (remainder * 5n ** 64n).toString().padStart(64, '0').replace(/0+$/, '');
  return (value / denominator).toString() + (fraction ? '.' + fraction : '');
}
function sharesUnbounded(value: bigint): string {
  const denominator = 1n << 64n;
  const fraction = ((value % denominator) * 5n ** 64n).toString().padStart(64, '0').replace(/0+$/, '');
  return (value / denominator).toString() + (fraction ? '.' + fraction : '');
}
export function MoneyValue({amount, unit, label}: MoneyValueProps) {
  let value: string = copy.unknown;
  if (amount !== null) {
    if (unit === 'USDC') value = formatUsdc(amount, 'en');
    else if (unit === 'shares') value = shares(amount);
    // 1 curve share = 1,000 tokens (FP-060 step 5 unit); the exact Q64 rational times 1,000 is still finite.
    else if (unit === 'tokens') { shares(amount); value = sharesUnbounded(amount * 1000n); }
    else {
      if (amount < 0n || amount > U64_MAX) throw new Error('SOL bounds');
      value = (amount / 1_000_000_000n).toString() + '.' + (amount % 1_000_000_000n).toString().padStart(9, '0');
    }
  }
  return <span className="money-value" aria-label={label}>{value} {unit}</span>;
}
