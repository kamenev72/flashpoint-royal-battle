/** Actual App + IndexedDB. The host exposes only a fixed selected RAM signing port. */
import {createElement as h} from 'react';
import {createRoot} from 'react-dom/client';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {getBase16Decoder,getProgramDerivedAddress} from '@solana/kit';
import {createPurchaseRuntime} from '../../src/purchases/purchase-runtime';
import {createClaimRuntime,type ClaimDraft} from '../../src/claims/claim-runtime';
import {createIndexedDbJournal} from '../../src/wallet/indexeddb-journal';
import {App} from '../../src/app';
import {createLoopbackRpc,parseBoundedWireJson,getMandatoryDebits} from '../../../../clients/ts/examples/direct.ts';
import {createNativeMoneyChain,decodeEconomic,type MoneySnapshot} from './loopback-chain';
import {readPersistedOperation,decodeBase64,hashBytes,reconcileOperation,broadcastOperation,verifyNativeTerms,type JournalRecord,type PreparedOperation} from '@flashpoint/client';
import '../../src/styles/tokens.css';
import '../../src/styles/app.css';

export type BrowserBoot=Readonly<{ready:string;initialized:string;scenarioId:string;walletId:string;operation:'buy'|'settle_position'|'claim_referral';db:string;loseResponse:boolean}>;
declare global{interface Window{
 fp003Boot:()=>Promise<BrowserBoot>;
 fp003SelectedRequest:(request:Record<string,string>)=>Promise<string>;
 fp003BeforeSign:()=>Promise<void>;
 fp003Observed:{ready:boolean;signPrompts:number;sends:number;persistedBeforeSend:boolean;lostResponses:number;error:string|null};
 fp003Consumer:{records:()=>Promise<readonly JournalRecord[]>;track:(id:string)=>Promise<JournalRecord>;resend:(id:string)=>Promise<JournalRecord>;assertPersisted:(id:string)=>Promise<{messageDigest:string;wireDigest:string;signatureDigest:string;signatureLength:number}>;prepared:()=>PreparedOperation|null;submitPrepared:(id:string)=>Promise<void>;refresh:()=>Promise<void>;close:()=>void};
}}

export async function mount(){
 const boot=await window.fp003Boot(),observed=window.fp003Observed={ready:false,signPrompts:0,sends:0,persistedBeforeSend:false,lostResponses:0,error:null};
 try{
  // This port cannot choose a different wallet, scenario, operation, admin action, or fault.
  const restricted=async(request:Record<string,string>)=>{
   if(!['money_snapshot','money_readback','sign_only'].includes(request.op!)||request.scenario_id!==boot.scenarioId||request.wallet_id!==boot.walletId||request.op==='sign_only'&&request.operation_kind!==boot.operation)throw Error('Browser selected signing binding refused');
   return window.fp003SelectedRequest({...request});
  };
  const chain=createNativeMoneyChain(restricted,{parse:parseBoundedWireJson,rpc:createLoopbackRpc,debits:getMandatoryDebits}),init=await chain.init(boot.ready,boot.initialized);
  let snapshot:MoneySnapshot=await chain.snapshot(boot.scenarioId,boot.walletId),prepared:PreparedOperation|null=null;
  if(snapshot.operation!==boot.operation)throw Error('Browser operation source mismatch');
  const nativeMarket=decodeEconomic(snapshot.accounts).market,marketId=getBase16Decoder().decode(nativeMarket.marketId),verifiedTerms=await verifyNativeTerms(snapshot.terms,{mode:'direct'});
  const [marketPda,marketBump]=await getProgramDerivedAddress({programAddress:init.pins.program,seeds:[new TextEncoder().encode('market'),new Uint8Array(nativeMarket.marketId)]});
  if(!/^[a-f0-9]{64}$/.test(marketId)||marketId!==snapshot.terms.market_id||verifiedTerms.marketId!==marketId||marketPda!==snapshot.market||nativeMarket.bump!==marketBump||snapshot.accounts.market?.wire.address!==snapshot.market||snapshot.accounts.market.wire.owner!==init.pins.program||snapshot.accounts.market.wire.executable!==false)throw Error('Browser decoded native Market/catalogue/PDA binding refused');
  const journal=await createIndexedDbJournal({name:boot.db}),nativeWallet=chain.signer(snapshot),wallet={address:nativeWallet.address,async signTransaction(wire:Uint8Array){observed.signPrompts++;await window.fp003BeforeSign();return nativeWallet.signTransaction(new Uint8Array(wire));}};
  let lose=boot.loseResponse;
  const rpc={...chain.operationRpc,async sendTransaction(wire:Uint8Array){
   const rows=await journal.list(),packet=await Promise.all(rows.filter(row=>row.packet!==null).map(row=>readPersistedOperation(journal,row.id))),digest=await hashBytes(wire);
   if(!packet.some(row=>row.packet.wireSha256===digest&&row.packet.wireBase64===btoa(Array.from(wire,b=>String.fromCharCode(b)).join(''))))throw Error('Signed packet not durable before send');
   observed.persistedBeforeSend=true;observed.sends++;
   const signature=await chain.operationRpc.sendTransaction(new Uint8Array(wire));
   if(lose){lose=false;observed.lostResponses++;throw Error('Simulated lost response after actual native send');}
   return signature;
  }};
  const purchase=createPurchaseRuntime({journal,rpc,getWallet:()=>wallet,getChain:terms=>chain.getChain(snapshot,terms),quoteContext:async draft=>chain.buyContext(snapshot,draft),getMandatoryDebits:chain.debits});
  const claims=createClaimRuntime({journal,rpc,getWallet:()=>wallet,getNativeState:(draft,selected)=>chain.nativeClaim(snapshot,draft,selected),simulation:chain.simulation,getMandatoryDebits:chain.debits,version:0},{genesis:init.pins.genesis,program:init.pins.program,mint:init.mint});
  const runtime={...purchase,quote:async(...input:Parameters<typeof purchase.quote>)=>{const result=await purchase.quote(...input);prepared=result.prepared;return result;}};
  const client=new QueryClient({defaultOptions:{queries:{retry:false}}}),root=createRoot(document.getElementById('root')!);
  const render=()=>root.render(h(QueryClientProvider,{client},h('p',null,'Actual native App fixture — simulated'),h(App,{endpoint:null,catalogue:[snapshot.terms],runtime,
   claims:{runtime:claims,market:snapshot.market,marketId,status:snapshot.operation==='buy'?'loading':snapshot.operation==='settle_position'?'ready':'settled',referralBalance:decodeEconomic(snapshot.accounts).ledger.balance,pendingUnswept:decodeEconomic(snapshot.accounts).accrual?.swept?0n:decodeEconomic(snapshot.accounts).accrual?.amount??0n}
  })));
  window.fp003Consumer={
   records:()=>journal.list(),track:id=>reconcileOperation(journal,rpc,id),resend:id=>broadcastOperation(journal,rpc,id),prepared:()=>prepared,
   assertPersisted:async id=>{const row=await readPersistedOperation(journal,id);const signatureBytes=decodeBase64(row.packet.wireBase64).slice(1,65);return {messageDigest:row.packet.messageSha256,wireDigest:row.packet.wireSha256,signatureDigest:await hashBytes(signatureBytes),signatureLength:signatureBytes.length};},
   submitPrepared:async id=>{
    const current=await runtime.getChain(verifiedTerms);if(!current)throw Error('No actual chain admission');
    const result=await runtime.quote({gross:snapshot.gross,outcome:snapshot.outcome,toleranceBps:200,referrer:snapshot.referrer},current);prepared=result.prepared;
    if(!prepared)throw Error('No actual App preparation');await runtime.submit(id,'buy-'+prepared.payer+'-'+verifiedTerms.marketId,prepared);
   },
   refresh:async()=>{purchase.invalidate();claims.invalidate();snapshot=await chain.snapshot(boot.scenarioId,boot.walletId);render();},
   close:()=>{journal.close();root.unmount();client.clear();}
  };
  render();observed.ready=true;
 }catch(error){observed.error=error instanceof Error?error.message:'Native App fixture failed';throw error;}
}
