/** Exact wire and display arithmetic. No curve, payout or quote owner lives here. */
export const U64_MAX = (1n << 64n) - 1n;
export const U128_MAX = (1n << 128n) - 1n;
export type Locale = 'en' | 'ru';

export function atomic(value: string, bits: 64 | 128): bigint {
  if (typeof value !== 'string' || !/^(0|[1-9][0-9]*)$/.test(value)) throw new Error('Noncanonical atomic value');
  const result = BigInt(value);
  if (result > (bits === 64 ? U64_MAX : U128_MAX)) throw new Error('Atomic overflow');
  return result;
}

function bounded(value: bigint, max: bigint): bigint {
  if (typeof value !== 'bigint' || value < 0n || value > max) throw new Error('Atomic bounds');
  return value;
}

function punctuation(locale: Locale): { decimal: string; group: string } {
  if (locale !== 'en' && locale !== 'ru') throw new Error('Unsupported explicit locale');
  return locale === 'en' ? { decimal: '.', group: ',' } : { decimal: ',', group: '\u202f' };
}

export function parseUsdcInput(value: string, locale: Locale): bigint {
  const { decimal } = punctuation(locale);
  const grammar = decimal === '.' ? /^(0|[1-9][0-9]*)(?:\.([0-9]{1,6}))?$/ : /^(0|[1-9][0-9]*)(?:,([0-9]{1,6}))?$/;
  if (typeof value !== 'string') throw new Error('Amount must be a string');
  const match = grammar.exec(value);
  if (!match) throw new Error('Use a canonical decimal with at most six fractional digits');
  return bounded(BigInt(match[1]!) * 1_000_000n + BigInt((match[2] ?? '').padEnd(6, '0')), U64_MAX);
}

export function formatUsdc(value: bigint, locale: Locale): string {
  bounded(value, U64_MAX);
  const { decimal, group } = punctuation(locale);
  const whole = (value / 1_000_000n).toString().replace(/\B(?=(\d{3})+(?!\d))/g, group);
  return whole + decimal + (value % 1_000_000n).toString().padStart(6, '0');
}

/** Truncate for display only; precision is explicit and never fed into a quote. */
export function formatQ64(value: bigint, precision: number): string {
  bounded(value, U128_MAX);
  if (!Number.isInteger(precision) || precision < 0 || precision > 24) throw new Error('Display precision bounds');
  const denominator = 1n << 64n;
  const whole = value / denominator;
  if (precision === 0) return whole.toString();
  const fraction = (value % denominator) * 10n ** BigInt(precision) / denominator;
  return whole.toString() + '.' + fraction.toString().padStart(precision, '0');
}
