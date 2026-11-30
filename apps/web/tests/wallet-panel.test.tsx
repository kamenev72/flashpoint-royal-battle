import {act,cleanup,render,screen} from '@testing-library/react';
import {getWallets} from '@wallet-standard/app';
import type {Wallet,WalletAccount} from '@wallet-standard/base';
import type {StandardEventsChangeProperties} from '@wallet-standard/features';
import type {SolanaSignMessageInput,SolanaSignMessageOutput,SolanaSignTransactionInput,SolanaSignTransactionOutput} from '@solana/wallet-standard-features';
import {afterEach,describe,expect,it,vi} from 'vitest';
import {copy} from '../src/copy';
import {createLocalWalletClient,createWalletAccess,WalletPanel} from '../src/wallet/wallet-panel';

const GENESIS='11111111111111111111111111111111';
const CHAIN=`solana:${GENESIS}` as const;
// Exercise the pinned browser export in jsdom; the package's Node export is an inert SSR store.
vi.mock('@solana/kit-plugin-wallet',async()=>{
 return vi.importActual('../../../node_modules/@solana/kit-plugin-wallet/dist/index.browser.mjs');
});
const disposers:(()=>void)[]=[];
let nextName=0;
function deferred<T>() {let resolve!:(value:T)=>void;const promise=new Promise<T>(done=>{resolve=done;});return {promise,resolve};}
function fixture(options:{sign?:readonly ('legacy'|0|1)[];send?:readonly ('legacy'|0|1)[];message?:boolean;chains?:readonly `${string}:${string}`[];expected?:string}={sign:['legacy',0],message:true}) {
 const changes=new Set<(properties:StandardEventsChangeProperties)=>void>();
 const connect=vi.fn(async()=>({accounts}));
 const send=vi.fn(async()=>[{signature:new Uint8Array(64)}]);
 let messagePort=async(input:SolanaSignMessageInput):Promise<SolanaSignMessageOutput>=>({signedMessage:new Uint8Array(input.message),signature:new Uint8Array(64).fill(7)});
 let transactionPort=async(input:SolanaSignTransactionInput):Promise<SolanaSignTransactionOutput>=>({signedTransaction:new Uint8Array(input.transaction)});
 const signMessage=vi.fn((...inputs:SolanaSignMessageInput[])=>Promise.all(inputs.map(messagePort)));
 const signTransaction=vi.fn((...inputs:SolanaSignTransactionInput[])=>Promise.all(inputs.map(transactionPort)));
 const listed:Wallet['chains']=options.chains??[CHAIN],expected=options.expected??CHAIN;
 let chains:Wallet['chains']=listed;
 let features:Wallet['features']={
  'standard:connect':{version:'1.0.0',connect},
  'standard:disconnect':{version:'1.0.0',disconnect:async()=>{}},
  'standard:events':{version:'1.0.0',on:(_event:'change',listener:(properties:StandardEventsChangeProperties)=>void)=>{changes.add(listener);return ()=>{changes.delete(listener);};}},
  ...(options.message?{'solana:signMessage':{version:'1.0.0',signMessage}}:{}),
  ...(options.sign?{'solana:signTransaction':{version:'1.0.0',supportedTransactionVersions:[...options.sign],signTransaction}}:{}),
  ...(options.send?{'solana:signAndSendTransaction':{version:'1.0.0',supportedTransactionVersions:[...options.send],signAndSendTransaction:send}}:{}),
 };
 const makeAccount=(address=GENESIS):WalletAccount=>({address,publicKey:new Uint8Array(32),chains:listed,features:Object.keys(features) as WalletAccount['features']});
 let accounts:readonly WalletAccount[]=[makeAccount()];
 const wallet:Wallet={version:'1.0.0',name:`RAM wallet ${++nextName}`,icon:'data:image/svg+xml;base64,PHN2Zy8+',get chains(){return chains;},get features(){return features;},get accounts(){return accounts;}};
 const unregister=getWallets().register(wallet);
 const client=createLocalWalletClient(expected);
 const access=createWalletAccess(client,expected);
 disposers.push(()=>{access.dispose();unregister();(client as typeof client&Disposable)[Symbol.dispose]();});
 const emit=()=>{for(const listener of [...changes])listener({accounts,chains,features});};
 return {client,access,wallet,connect,send,signMessage,signTransaction,makeAccount,
  connectWallet:async()=>{await client.wallet.connect(client.wallet.getState().wallets.find(w=>w.name===wallet.name)!);},
  account:()=>accounts[0]!,
  setAccounts:(value:readonly WalletAccount[],notify=true)=>{accounts=value;if(notify)emit();},
  setChains:(value:Wallet['chains'],notify=true)=>{chains=value;if(notify)emit();},
  setFeatures:(value:Wallet['features'],notify=true)=>{features=value;if(notify)emit();},
  features:()=>features,emit,listeners:()=>changes.size,
  setMessage:(value:typeof messagePort)=>{messagePort=value;},setTransaction:(value:typeof transactionPort)=>{transactionPort=value;},
 };
}
afterEach(()=>{cleanup();for(const dispose of disposers.splice(0))dispose();vi.restoreAllMocks();});

describe('production WalletStandard access — registered RAM wallets',()=>{
 it('does not connect or persist automatically and exposes stable sign-only and auth ports after an explicit connect',async()=>{
  const storage=vi.spyOn(Storage.prototype,'setItem'),f=fixture();
  expect(f.connect).not.toHaveBeenCalled();expect(storage).not.toHaveBeenCalled();
  expect(f.access.getWallet()).toBeNull();expect(f.access.getAuthWallet()).toBeNull();expect(f.access.getVersion()).toBeNull();
  await f.connectWallet();
  const wallet=f.access.getWallet(),auth=f.access.getAuthWallet();
  expect(wallet?.address).toBe(GENESIS);expect(auth?.address).toBe(GENESIS);
  expect(f.access.getWallet()).toBe(wallet);expect(f.access.getAuthWallet()).toBe(auth);expect(f.access.getVersion()).toBe(0);
  f.emit();expect(f.access.getWallet()).toBe(wallet);expect(f.access.getAuthWallet()).toBe(auth);
  expect(storage).not.toHaveBeenCalled();expect(f.send).not.toHaveBeenCalled();
 });
 it.each([{sign:['legacy'] as const,version:'legacy'},{sign:[0,'legacy'] as const,version:0},{sign:[1] as const,version:null}])('uses actual signTransaction versions $sign',async({sign,version})=>{
  const f=fixture({sign});await f.connectWallet();expect(f.access.getVersion()).toBe(version);
  expect(f.access.getWallet()!==null).toBe(version!==null);
 });
 it('does not narrow sign-only capability to the sign-and-send intersection',async()=>{
  const f=fixture({sign:['legacy',0],send:['legacy'],message:true});await f.connectWallet();
  expect(f.client.wallet.getState().connected?.supportedTransactionVersions.has(0)).toBe(false);
  expect(f.access.getVersion()).toBe(0);expect(f.access.getWallet()).not.toBeNull();expect(f.send).not.toHaveBeenCalled();
 });
 it('allows auth with only signMessage and rejects a send-only wallet for signing',async()=>{
  const f=fixture({send:[0],message:true});await f.connectWallet();
  expect(f.access.getWallet()).toBeNull();expect(f.access.getVersion()).toBeNull();expect(f.access.getAuthWallet()).not.toBeNull();
  await f.access.getAuthWallet()!.signMessage(new Uint8Array([1]));expect(f.send).not.toHaveBeenCalled();
 });
 it('requires account-scoped capabilities even when the wallet advertises them',async()=>{
  const f=fixture();f.setAccounts([{...f.account(),features:['standard:connect']}]);await f.connectWallet();
  expect(f.access.getWallet()).toBeNull();expect(f.access.getAuthWallet()).toBeNull();
 });
 it('passes the actual registered account, chain and copied original wire to signTransaction, without broadcasting',async()=>{
  const f=fixture();await f.connectWallet();const wire=new Uint8Array([1,2,3]);
  const result=await f.access.getWallet()!.signTransaction(wire);
  const input=f.signTransaction.mock.calls[0]![0]!;
  expect(input.account).toBe(f.account());expect(input.chain).toBe(CHAIN);expect(input.transaction).toEqual(wire);expect(input.transaction).not.toBe(wire);
  expect(result).toEqual(wire);expect(result).not.toBe(input.transaction);expect(f.send).not.toHaveBeenCalled();
 });
 it.each([undefined,'ed25519'] as const)('normalizes only the documented absent signatureType default (%s) and copies actual output',async(signatureType)=>{
  const f=fixture();await f.connectWallet();const signedMessage=new Uint8Array([9,8]),signature=new Uint8Array(64).fill(5);
  f.setMessage(async()=>({signedMessage,signature,...(signatureType?{signatureType}:{})}));
  const requested=new Uint8Array([1,2]);const output=await f.access.getAuthWallet()!.signMessage(requested);
  expect(f.signMessage.mock.calls[0]![0]!.account).toBe(f.account());
  expect(f.signMessage.mock.calls[0]![0]!.message).toEqual(requested);expect(f.signMessage.mock.calls[0]![0]!.message).not.toBe(requested);
  expect(output).toEqual({account:GENESIS,signedMessage:new Uint8Array([9,8]),signature:new Uint8Array(64).fill(5),signatureType:'ed25519'});
  signedMessage.fill(0);signature.fill(0);expect(output.signedMessage).toEqual(new Uint8Array([9,8]));expect(output.signature[0]).toBe(5);
 });
 it('forwards prefixed message bytes instead of fabricating the requested message',async()=>{
  const f=fixture();await f.connectWallet();f.setMessage(async input=>({signedMessage:new Uint8Array([99,...input.message]),signature:new Uint8Array(64)}));
  const output=await f.access.getAuthWallet()!.signMessage(new Uint8Array([1,2]));expect(output.signedMessage).toEqual(new Uint8Array([99,1,2]));
 });
 it.each(['unsupported type','short signature','oversized signed message','empty signed message','nonbytes message'])('refuses malformed signMessage output: %s',async fault=>{
  const f=fixture();await f.connectWallet();f.setMessage(async()=>({signedMessage:new Uint8Array([1]),signature:new Uint8Array(64),
   ...(fault==='unsupported type'?{signatureType:'rsa'}:{}),
   ...(fault==='short signature'?{signature:new Uint8Array(63)}:{}),
   ...(fault==='oversized signed message'?{signedMessage:new Uint8Array(4097)}:{}),
   ...(fault==='empty signed message'?{signedMessage:new Uint8Array()}:{}),
   ...(fault==='nonbytes message'?{signedMessage:[1]}:{}),
  } as SolanaSignMessageOutput));
  await expect(f.access.getAuthWallet()!.signMessage(new Uint8Array([1]))).rejects.toThrow();expect(f.send).not.toHaveBeenCalled();
 });
 it.each(['empty','oversized','nonbytes'])('refuses malformed transaction output: %s',async fault=>{
  const f=fixture();await f.connectWallet();f.setTransaction(async()=>({signedTransaction:fault==='empty'?new Uint8Array():fault==='oversized'?new Uint8Array(1233):[1]} as SolanaSignTransactionOutput));
  await expect(f.access.getWallet()!.signTransaction(new Uint8Array([1]))).rejects.toThrow();expect(f.send).not.toHaveBeenCalled();
 });
 it('revokes old ports synchronously on disconnect and allocates fresh ports on reconnect',async()=>{
  const f=fixture();await f.connectWallet();const wallet=f.access.getWallet()!,auth=f.access.getAuthWallet()!,seen:(unknown)[]=[];
  const off=f.access.subscribe(()=>seen.push(f.access.getWallet()));
  const disconnected=f.client.wallet.disconnect();expect(f.access.getWallet()).toBeNull();expect(f.access.getAuthWallet()).toBeNull();expect(seen.at(-1)).toBeNull();
  await disconnected;await expect(wallet.signTransaction(new Uint8Array([1]))).rejects.toThrow();await expect(auth.signMessage(new Uint8Array([1]))).rejects.toThrow();
  await f.connectWallet();expect(f.access.getWallet()).not.toBe(wallet);expect(f.access.getAuthWallet()).not.toBe(auth);off();off();
 });
 it('invalidates same-address replacement of the raw account object',async()=>{
  const f=fixture();await f.connectWallet();const original=f.access.getWallet()!,auth=f.access.getAuthWallet()!;
  f.setAccounts([f.makeAccount()]);expect(f.access.getWallet()).not.toBe(original);expect(f.access.getAuthWallet()).not.toBe(auth);
  await expect(original.signTransaction(new Uint8Array([1]))).rejects.toThrow();
 });
 it('detects silent same-address raw account replacement before a sign call',async()=>{
  const f=fixture();await f.connectWallet();const original=f.access.getWallet()!;f.setAccounts([f.makeAccount()],false);
  await expect(original.signTransaction(new Uint8Array([1]))).rejects.toThrow();expect(f.signTransaction).not.toHaveBeenCalled();
 });
 it.each(['wallet chain','account chain','message feature','transaction feature','transaction versions'])('invalidates capability drift synchronously: %s',async fault=>{
  const f=fixture();await f.connectWallet();const wallet=f.access.getWallet()!,auth=f.access.getAuthWallet()!,listener=vi.fn();f.access.subscribe(listener);
  if(fault==='wallet chain')f.setChains(['solana:wrong']);
  if(fault==='account chain')f.setAccounts([{...f.account(),chains:['solana:wrong']}]);
  if(fault==='message feature')f.setFeatures({...f.features(),'solana:signMessage':{version:'1.0.0',signMessage:async()=>[]}});
  if(fault==='transaction feature')f.setFeatures({...f.features(),'solana:signTransaction':{version:'1.0.0',supportedTransactionVersions:[0],signTransaction:async()=>[]}});
  if(fault==='transaction versions')f.setFeatures({...f.features(),'solana:signTransaction':{version:'1.0.0',supportedTransactionVersions:['legacy'],signTransaction:f.signTransaction}});
  expect(listener).toHaveBeenCalled();await expect(wallet.signTransaction(new Uint8Array([1]))).rejects.toThrow();await expect(auth.signMessage(new Uint8Array([1]))).rejects.toThrow();
 });
 it.each(['transaction','message'] as const)('discards pending %s output after same-address account replacement',async kind=>{
  const f=fixture();await f.connectWallet();const pending=deferred<never>();
  if(kind==='transaction')f.setTransaction(()=>pending.promise);else f.setMessage(()=>pending.promise);
  const result=kind==='transaction'?f.access.getWallet()!.signTransaction(new Uint8Array([1])):f.access.getAuthWallet()!.signMessage(new Uint8Array([1]));
  f.setAccounts([f.makeAccount()]);
  pending.resolve((kind==='transaction'?{signedTransaction:new Uint8Array([1])}:{signedMessage:new Uint8Array([1]),signature:new Uint8Array(64)}) as never);
  await expect(result).rejects.toThrow();expect(f.send).not.toHaveBeenCalled();
 });
 it('discards pending output after silent chain drift even without a provider event',async()=>{
  const f=fixture();await f.connectWallet();const pending=deferred<SolanaSignMessageOutput>();f.setMessage(()=>pending.promise);
  const result=f.access.getAuthWallet()!.signMessage(new Uint8Array([1]));f.setChains(['solana:wrong'],false);
  pending.resolve({signedMessage:new Uint8Array([1]),signature:new Uint8Array(64)});await expect(result).rejects.toThrow();
 });
 it('dispose is idempotent, unsubscribes raw events and revokes existing ports without disconnecting the client',async()=>{
  const f=fixture();await f.connectWallet();const wallet=f.access.getWallet()!,auth=f.access.getAuthWallet()!,count=f.listeners(),listener=vi.fn();f.access.subscribe(listener);
  f.access.dispose();expect(listener).toHaveBeenCalledTimes(1);expect(f.listeners()).toBe(count-1);f.access.dispose();
  expect(f.client.wallet.getState().status).toBe('connected');expect(f.access.getWallet()).toBeNull();expect(f.access.getAuthWallet()).toBeNull();expect(f.access.getVersion()).toBeNull();
  await expect(wallet.signTransaction(new Uint8Array([1]))).rejects.toThrow();await expect(auth.signMessage(new Uint8Array([1]))).rejects.toThrow();f.emit();expect(listener).toHaveBeenCalledTimes(1);
 });
 it('renders real admitted sign capability and preserves the safe read-only panel without access',async()=>{
  const f=fixture();await f.connectWallet();const view=render(<WalletPanel client={f.client} access={f.access}/>);
  expect(screen.getByText(copy.signBeforeSend)).toBeTruthy();
  act(()=>f.setFeatures({...f.features(),'solana:signTransaction':{version:'1.0.0',supportedTransactionVersions:[1],signTransaction:f.signTransaction}}));
  expect(screen.getByText(copy.signOnlyUnavailable)).toBeTruthy();
  view.rerender(<WalletPanel client={f.client}/>);expect(screen.getByText(copy.signOnlyUnavailable)).toBeTruthy();
 });
});

describe('wallet chain of the admitted profile',()=>{
 it('captures a wallet that lists solana:devnet when the devnet chain is expected and signs on that chain',async()=>{
  const f=fixture({sign:['legacy',0],message:true,chains:['solana:devnet'],expected:'solana:devnet'});await f.connectWallet();
  const wallet=f.access.getWallet();expect(wallet).not.toBeNull();expect(f.access.getAuthWallet()).not.toBeNull();
  await wallet!.signTransaction(new Uint8Array([1,2,3]));
  expect(f.signTransaction).toHaveBeenCalledTimes(1);expect(f.signTransaction.mock.calls[0]![0]!.chain).toBe('solana:devnet');
 });
 it.each([
  {name:'a mainnet-only wallet on devnet',chains:['solana:mainnet'] as const,expected:'solana:devnet'},
  {name:'a genesis-only wallet on devnet',chains:[CHAIN] as const,expected:'solana:devnet'},
  {name:'a devnet wallet on a local validator',chains:['solana:devnet'] as const,expected:CHAIN},
 ])('does not offer $name',async({chains,expected})=>{
  const f=fixture({sign:['legacy',0],message:true,chains,expected});
  expect(f.client.wallet.getState().wallets.find(w=>w.name===f.wallet.name)).toBeUndefined();
  await expect(f.connectWallet()).rejects.toThrow();
  expect(f.connect).not.toHaveBeenCalled();expect(f.access.getWallet()).toBeNull();expect(f.access.getAuthWallet()).toBeNull();
  expect(f.signTransaction).not.toHaveBeenCalled();
 });
 it.each(['devnet','solana:mainnet','solana:','solana:devnet ',GENESIS])('refuses the malformed chain %s before discovery',chain=>{
  expect(()=>createLocalWalletClient(chain)).toThrow('Verified wallet chain required');
 });
});

