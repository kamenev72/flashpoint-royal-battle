/** A sign-only wallet over keys held in memory (the CLI reads them from the files the operator
 * names; tests generate them). Every private key is imported non-extractable; Kit checks that each
 * public half belongs to it. It signs the reviewed wire and returns it, and never sends. The payer
 * is the first key (`address`); co-signers (init-config's upgrade authority, set-config's new admin)
 * sign only a message whose signer set is exactly the payer, first, and every co-signer. */
import {
  createKeyPairFromBytes, getAddressFromPublicKey, getCompiledTransactionMessageDecoder, getTransactionDecoder, getTransactionEncoder,
  partiallySignTransaction, type ReadonlyUint8Array,
} from '@solana/kit';
import type { SignOnlyWallet } from '../../../wallet.js';
import { RunnerRefusal } from './refusal.js';

export type BattleWallet = SignOnlyWallet & Readonly<{ cosigners: readonly string[] }>;

async function importKey(bytes: ReadonlyUint8Array): Promise<{ pair: CryptoKeyPair; address: string }> {
  if (bytes.length !== 64) throw new RunnerRefusal('keypair', 'length');
  let pair: CryptoKeyPair;
  try { pair = await createKeyPairFromBytes(bytes, false); } catch { throw new RunnerRefusal('keypair', 'pair'); }
  return { pair, address: String(await getAddressFromPublicKey(pair.publicKey)) };
}

export async function walletFromKeyBytes(bytes: ReadonlyUint8Array, cosigners: readonly ReadonlyUint8Array[] = []): Promise<BattleWallet> {
  const payer = await importKey(bytes);
  const co: { pair: CryptoKeyPair; address: string }[] = [];
  for (const c of cosigners) co.push(await importKey(c));
  const all = [payer.address, ...co.map(c => c.address)];
  if (new Set(all).size !== all.length) throw new RunnerRefusal('keypair', 'duplicate');
  const pairs = [payer.pair, ...co.map(c => c.pair)];
  const decoder = getTransactionDecoder(), encoder = getTransactionEncoder();
  return Object.freeze({
    address: payer.address,
    cosigners: Object.freeze(co.map(c => c.address)),
    async signTransaction(wire: Uint8Array): Promise<ReadonlyUint8Array> {
      const tx = decoder.decode(wire);
      if (co.length > 0) {
        const m = getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
        const signers = m.staticAccounts.slice(0, m.header.numSignerAccounts).map(String);
        if (signers[0] !== payer.address || signers.length !== all.length || !all.every(a => signers.includes(a))) throw new RunnerRefusal('keypair', 'signer set');
      }
      return encoder.encode(await partiallySignTransaction(pairs, tx));
    },
  });
}
