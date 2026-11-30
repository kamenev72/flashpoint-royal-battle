import {copy} from '../copy';
import {useState,useSyncExternalStore} from 'react';
import {address,getBase58Decoder} from '@solana/kit';
import {walletWithoutSigner,type ClientWithWallet,type WalletState} from '@solana/kit-plugin-wallet';
import type {SignOnlyWallet} from '@flashpoint/client';
import type {Wallet,WalletAccount} from '@wallet-standard/base';
import {getWalletAccountFeature} from '@wallet-standard/ui-features';
import {getWalletAccountForUiWalletAccount,getWalletForHandle} from '@wallet-standard/ui-registry';
import {SolanaSignMessage,SolanaSignTransaction,type SolanaSignMessageFeature,type SolanaSignTransactionFeature} from '@solana/wallet-standard-features';
import type {StandardEventsFeature} from '@wallet-standard/features';
import type {SignMessageWallet} from './auth-controller';

/** Discovery and identity stay with the existing Kit WalletStandard store. */
const WALLET_CHAIN=/^solana:(?:devnet|[1-9A-HJ-NP-Za-km-z]{32,44})$/;
/** `chain` comes from the SDK `walletChain` of an admitted profile: `solana:<genesis>` locally, `solana:devnet` on devnet. */
export function createLocalWalletClient(chain:string):ClientWithWallet {
 if(!WALLET_CHAIN.test(chain))throw Error('Verified wallet chain required');
 return walletWithoutSigner({chain:chain as `solana:${string}`,autoConnect:false,storage:null})({});
}
export type WalletAccess=Readonly<{
 getWallet:()=>SignOnlyWallet|null;
 getAuthWallet:()=>SignMessageWallet|null;
 getVersion:()=>0|'legacy'|null;
 subscribe:(listener:()=>void)=>()=>void;
 dispose:()=>void;
}>;
type MessageFeature=SolanaSignMessageFeature[typeof SolanaSignMessage];
type TransactionFeature=SolanaSignTransactionFeature[typeof SolanaSignTransaction];
type Connected=NonNullable<WalletState['connected']>;
type Capture={
 uiAccount:Connected['account'];uiWallet:Connected['wallet'];wallet:Wallet;account:WalletAccount;
 address:ReturnType<typeof address>;identity:string;message:MessageFeature|null;transaction:TransactionFeature|null;
 signMessage:MessageFeature['signMessage']|null;signTransaction:TransactionFeature['signTransaction']|null;
 version:0|'legacy'|null;
};
type Epoch={capture:Capture;wallet:SignOnlyWallet|null;auth:SignMessageWallet|null};
function refuse():never {throw Error('Wallet capability changed or unavailable');}
// These bounds are the existing auth wire and Solana transaction wire bounds.
function bytes(value:unknown,maximum:number,exact?:number):Uint8Array {
 if(!(value instanceof Uint8Array)||value.length===0||value.length>maximum||(exact!==undefined&&value.length!==exact))refuse();
 return new Uint8Array(value);
}

/** Sign-only ports capture real account features; controllers still own review and proof verification. */
export function createWalletAccess(client:ClientWithWallet,walletChain:string):WalletAccess {
 if(!WALLET_CHAIN.test(walletChain))throw Error('Verified wallet chain required');
 const chain=walletChain as `solana:${string}`,listeners=new Set<()=>void>();
 let disposed=false,epoch:Epoch|null=null;
 let events:{wallet:Wallet;feature:StandardEventsFeature['standard:events'];on:StandardEventsFeature['standard:events']['on'];off:()=>void}|null=null;

 function capture():Capture|null {
  try {
   const state=client.wallet.getState(),connected=state.connected;
   if(state.status!=='connected'||!connected)return null;
   const wallet=getWalletForHandle(connected.account),account=getWalletAccountForUiWalletAccount(connected.account);
   if(getWalletForHandle(connected.wallet)!==wallet||!wallet.accounts.includes(account)
    ||account.address!==connected.account.address||!wallet.chains.includes(chain)||!connected.wallet.chains.includes(chain)
    ||!account.chains.includes(chain)||!connected.account.chains.includes(chain)
    ||account.publicKey.length!==32||getBase58Decoder().decode(account.publicKey)!==account.address)return null;
   const selectedAddress=address(account.address);
   let message:MessageFeature|null=null,transaction:TransactionFeature|null=null,version:0|'legacy'|null=null;
   if(account.features.includes(SolanaSignMessage)&&connected.account.features.includes(SolanaSignMessage)) {
    const feature=getWalletAccountFeature(connected.account,SolanaSignMessage) as MessageFeature;
    if((feature.version==='1.0.0'||feature.version==='1.1.0')&&typeof feature.signMessage==='function')message=feature;
   }
   if(account.features.includes(SolanaSignTransaction)&&connected.account.features.includes(SolanaSignTransaction)) {
    const feature=getWalletAccountFeature(connected.account,SolanaSignTransaction) as TransactionFeature;
    const versions=feature.supportedTransactionVersions;
    if(feature.version==='1.0.0'&&typeof feature.signTransaction==='function'&&Array.isArray(versions)
     &&versions.every(value=>value==='legacy'||value===0||value===1)) {
     version=versions.includes(0)?0:versions.includes('legacy')?'legacy':null;
     if(version!==null)transaction=feature;
    }
   }
   const identity=JSON.stringify([selectedAddress,Array.from(account.publicKey),wallet.chains,account.chains,account.features,
    connected.wallet.chains,connected.account.chains,connected.account.features,Object.keys(wallet.features),
    message?.version??null,transaction?.version??null,transaction?.supportedTransactionVersions??null]);
   return {uiAccount:connected.account,uiWallet:connected.wallet,wallet,account,address:selectedAddress,identity,
    message,transaction,signMessage:message?.signMessage??null,signTransaction:transaction?.signTransaction??null,version};
  } catch {return null;}
 }
 function same(a:Capture|null,b:Capture|null):boolean {
  return a===b||!!a&&!!b&&a.uiAccount===b.uiAccount&&a.uiWallet===b.uiWallet&&a.wallet===b.wallet&&a.account===b.account
   &&a.identity===b.identity&&a.message===b.message&&a.transaction===b.transaction&&a.signMessage===b.signMessage&&a.signTransaction===b.signTransaction;
 }
 function notify():void {for(const listener of [...listeners])listener();}
 function requireCurrent(expected:Epoch):Capture {
  refresh();if(disposed||epoch!==expected)refuse();return expected.capture;
 }
 function makeEpoch(c:Capture):Epoch {
  const next:Epoch={capture:c,wallet:null,auth:null};
  if(c.transaction&&c.signTransaction)next.wallet=Object.freeze({address:c.address,async signTransaction(wire:Uint8Array) {
   const input=bytes(wire,1232);requireCurrent(next);
   const output=await c.signTransaction!.call(c.transaction!,{account:c.account,chain,transaction:input});
   requireCurrent(next);if(!Array.isArray(output)||output.length!==1)refuse();
   const signed=bytes(output[0]?.signedTransaction,1232);requireCurrent(next);return signed;
  }});
  if(c.message&&c.signMessage)next.auth=Object.freeze({address:c.address,async signMessage(message:Uint8Array) {
   const input=bytes(message,4096);requireCurrent(next);
   const output=await c.signMessage!.call(c.message!,{account:c.account,message:input});
   requireCurrent(next);if(!Array.isArray(output)||output.length!==1)refuse();
   const actual=output[0];if(!actual||(actual.signatureType!==undefined&&actual.signatureType!=='ed25519'))refuse();
   // WalletStandard signMessage explicitly defaults an absent type to Ed25519.
   // Preserve prefixed/modified bytes for the existing AuthController to reject.
   const signedMessage=bytes(actual.signedMessage,4096),signature=bytes(actual.signature,64,64);
   requireCurrent(next);return {account:c.address,signedMessage,signature,signatureType:'ed25519'};
  }});
  return next;
 }
 function syncEvents(c:Capture|null):void {
  const feature=c?.wallet.features['standard:events'] as StandardEventsFeature['standard:events']|undefined;
  if(events&&c?.wallet===events.wallet&&feature===events.feature&&feature?.on===events.on)return;
  events?.off();events=null;
  if(c&&feature?.version==='1.0.0'&&typeof feature.on==='function') {
   const on=feature.on,off=on.call(feature,'change',refresh);
   events={wallet:c.wallet,feature,on,off};
  }
 }
 function refresh():void {
  if(disposed)return;
  const next=capture(),changed=!same(epoch?.capture??null,next);
  if(changed)epoch=next?makeEpoch(next):null;
  syncEvents(next);if(changed)notify();
 }
 const unsubscribe=client.wallet.subscribe(refresh);
 refresh();
 return Object.freeze({
  getWallet(){refresh();return epoch?.wallet??null;},
  getAuthWallet(){refresh();return epoch?.auth??null;},
  getVersion(){refresh();return epoch?.capture.version??null;},
  subscribe(listener:()=>void){if(disposed)return ()=>{};listeners.add(listener);return ()=>{listeners.delete(listener);};},
  dispose(){if(disposed)return;disposed=true;epoch=null;unsubscribe();events?.off();events=null;notify();listeners.clear();},
 });
}

/** This panel connects/disconnects only; signing remains in the reviewed controllers. */
export function WalletPanel({client,access}:{client:ClientWithWallet|null;access?:WalletAccess}) {
 const [error,setError]=useState<string|null>(null);
 return client?<ConnectedPanel client={client} access={access} error={error} setError={setError}/>:<span>{copy.verifyLocalChain}</span>;
}
function ConnectedPanel({client,access,error,setError}:{client:ClientWithWallet;access?:WalletAccess;error:string|null;setError:(value:string|null)=>void}) {
 const state=useSyncExternalStore(client.wallet.subscribe,client.wallet.getState,client.wallet.getState);
 const canSign=useSyncExternalStore(access?.subscribe??(()=>()=>{}),()=>access?.getWallet()!==null&&access!==undefined,()=>false);
 async function action(run:()=>Promise<unknown>){setError(null);try{await run();}catch{setError(copy.walletConnectFailed);}}
 const connected=state.connected;
 return <section aria-label={copy.wallet}>{connected?<><p>{connected.account.address}</p><p>{canSign?copy.signBeforeSend:copy.signOnlyUnavailable}</p><button onClick={()=>void action(()=>client.wallet.disconnect())}>{copy.disconnectWallet}</button></>:state.wallets.map((wallet,index)=><button key={index} onClick={()=>void action(()=>client.wallet.connect(wallet))}>{copy.connectWallet} {wallet.name}</button>)}{!connected&&state.wallets.length===0&&<p>{copy.noWallet}</p>}{error&&<p role="alert">{error}</p>}</section>;
}
