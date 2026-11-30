import type { ReadonlyUint8Array } from '@solana/kit';
import {captureOperationIdentity,decodeBase64,verifyPreparedOperation,verifySignedOperation,lifecycleIdentityMatches,type PreparedOperation,type SignedPacket,type OperationIdentity} from './transaction.js';
export interface SignOnlyWallet { readonly address:string; signTransaction(wire:Uint8Array):Promise<ReadonlyUint8Array> }
/** The wallet port signs only: it must never broadcast as part of this call. */
export async function signReviewedOperation(wallet:SignOnlyWallet,p:PreparedOperation,current:OperationIdentity):Promise<SignedPacket> {
 const now=captureOperationIdentity(current);
 if(!wallet||typeof wallet.signTransaction!=='function') throw new Error('signTransaction capability required');
 const signer=wallet.address,sign=wallet.signTransaction;
 if(!p.requiredSigners.includes(signer)) throw new Error('Wallet signer not required');
 function requireLive():void {
  const live=captureOperationIdentity(current);
  if(wallet.address!==signer||live.payer!==now.payer||live.genesisHash!==now.genesisHash||live.reviewFingerprint!==now.reviewFingerprint||live.devnetProfile?.canonicalIdentity!==now.devnetProfile?.canonicalIdentity||!lifecycleIdentityMatches(live,now))throw new Error('Wallet identity or review changed');
 }
 const prepared=await verifyPreparedOperation(p,now);
 requireLive();
 const signed=await sign.call(wallet,decodeBase64(prepared.wireBase64));
 requireLive();
 return verifySignedOperation(prepared,signed,now);
}
