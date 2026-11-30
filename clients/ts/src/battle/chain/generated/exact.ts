/** Generated generic codec policy; no field layout is defined here. */
import { getU64Encoder, getU128Encoder, getI64Encoder, getI128Encoder, getBytesEncoder, fixEncoderSize, transformEncoder, type Decoder, type Encoder, type ReadonlyUint8Array } from '@solana/kit';
const bigintOnly = (value: bigint): bigint => {
  if (typeof value !== 'bigint') throw new Error('Wide ABI integers require BigInt');
  return value;
};
export const getExactU64Encoder = () => transformEncoder(getU64Encoder(), bigintOnly);
export const getExactU128Encoder = () => transformEncoder(getU128Encoder(), bigintOnly);
export const getExactI64Encoder = () => transformEncoder(getI64Encoder(), bigintOnly);
export const getExactI128Encoder = () => transformEncoder(getI128Encoder(), bigintOnly);
export const getExactBytesEncoder = (size: number) => transformEncoder(fixEncoderSize(getBytesEncoder(), size), (value: ReadonlyUint8Array) => {
  if (!(value instanceof Uint8Array) || value.length !== size) throw new Error('Fixed ABI bytes length');
  return value;
});
export function canonicalDecoder<T, D extends Decoder<T>>(decoder: D, encoder: Encoder<T>): D {
  const read = (bytes: ReadonlyUint8Array, offset = 0): [T, number] => {
    const [value, next] = decoder.read(bytes, offset);
    const encoded = encoder.encode(value);
    if (next - offset !== encoded.length || encoded.some((v, i) => v !== bytes[offset + i])) throw new Error('Noncanonical ABI bytes');
    return [value, next];
  };
  return {...decoder, read, decode(bytes: ReadonlyUint8Array, offset = 0) {
    const [value, next] = read(bytes, offset);
    if (next !== bytes.length) throw new Error('Trailing ABI bytes');
    return value;
  }} as D;
}
