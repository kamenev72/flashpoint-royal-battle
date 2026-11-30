/** Canonical wire consumption: reject trailing bytes and non-Borsh tags. */
import type { ReadonlyUint8Array } from '@solana/kit';
export function decodeCanonical<T>(codec: {decode(bytes: ReadonlyUint8Array): T; encode(value: T): ReadonlyUint8Array}, bytes: ReadonlyUint8Array): T {
  const decoded = codec.decode(bytes);
  const encoded = codec.encode(decoded);
  if (encoded.length !== bytes.length || encoded.some((v, i) => v !== bytes[i])) throw new Error('Noncanonical ABI bytes');
  return decoded;
}
