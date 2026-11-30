/** Browser mock and native generated fixtures; RAM signing is synthetic, no live RPC. */
import {createElement as h} from 'react';
import {createRoot} from 'react-dom/client';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {verifyNativeTerms,type MarketsProjection,type PreparedOperation} from '@flashpoint/client';
import projection from '../../../../clients/ts/tests/fixtures/market-projection.json';
import {App,type PurchaseRuntime} from '../../src/app';
import type {PurchaseDraft} from '../../src/purchases/trade-types';
import type {ChainAdmission} from '../../src/markets/market-model';
import {operationFixture} from './operations';
export const nativeProjection=projection as MarketsProjection;
export function simulatedQuote(draft:PurchaseDraft,chain:ChainAdmission){
 // Synthetic display identity only; native quote fingerprints remain SDK-owned.
 const input=JSON.stringify([String(draft.gross),draft.outcome,draft.toleranceBps,draft.referrer,chain.terms,chain.status,chain.epoch,chain.genesis,chain.sourceHealthy]);
 const fingerprint=Array.from({length:8},(_,seed)=>{let hash=2166136261^seed;for(let i=0;i<input.length;i++)hash=Math.imul(hash^input.charCodeAt(i),16777619);return (hash>>>0).toString(16).padStart(8,'0');}).join('');
 return {review:{fingerprint,question:chain.terms.question,outcomeLabel:chain.terms.outcomes[draft.outcome]!.label,referrer:draft.referrer,gross:draft.gross,fee:4001n,net:draft.gross-4001n,quotedShares:1n<<64n,minShares:18000000000000000000n,averagePrice:null,impactBps:null,solFee:5000n,rent:0n,solTotal:5000n,solCap:5000n,payerLamports:100000n,wallet:'synthetic sign-only wallet',network:'local test',mint:'test USDC',terms:chain.terms.termsHash,asOf:'simulated n=1',toleranceBps:draft.toleranceBps},prepared:{payer:'11111111111111111111111111111111',reviewFingerprint:fingerprint} as PreparedOperation};
}
export function simulatedChain(terms:ChainAdmission['terms'],status=0):ChainAdmission{return {terms,status,contextSlot:42n,epoch:0,genesis:'simulated',sourceHealthy:true,expiresAt:Date.now()+60_000};}
export function mount(){
 let count=0;
 const client=new QueryClient({defaultOptions:{queries:{retry:false}}});
 const runtime:PurchaseRuntime={invalidate:()=>{},getChain:async terms=>{await verifyNativeTerms(nativeProjection.markets.find(row=>row.market_id===terms.marketId)!);return simulatedChain(terms);},quote:async(draft,chain)=>simulatedQuote(draft,chain),submit:async()=>{document.getElementById('sign-count')!.textContent=String(++count);return operationFixture('reserved');},list:async()=>[operationFixture('confirmed',true)],track:async()=>{}};
 createRoot(document.getElementById('root')!).render(h(QueryClientProvider,{client},h('p',null,'Actual App fixture — simulated'),h(App,{endpoint:'http://127.0.0.1:4173',runtime}),h('output',{id:'sign-count','aria-label':'Sign count'},'0'),h('button',{onClick:()=>{client.setQueryData(['markets','http://127.0.0.1:4173'],{...nativeProjection,context_slot:'43'});}},'Simulate API tick')));
}

import {address,blockhash,createNoopSigner,getBase58Decoder,getProgramDerivedAddress,getTransactionDecoder,getTransactionEncoder,signBytes,type Address,type ReadonlyUint8Array} from '@solana/kit';
import {getTokenEncoder,getMintEncoder,TOKEN_PROGRAM_ADDRESS} from '@solana-program/token';
import * as g from '@flashpoint/client';
import {buildUnsignedBuy,reserveJournalAdmission,commitJournalSigned,transitionJournal,type JournalRecord,type SimulationResponse,type WireAccount,type JournalPort} from '@flashpoint/client';
import vectors from '../../../../clients/ts/tests/fixtures/abi-vectors.json';
import {createPurchaseRuntime} from '../../src/purchases/purchase-runtime';
import type {MandatoryDebitsRequest,MandatoryDebitsResponse} from '../../src/purchases/purchase-runtime';
export const key=(n:number)=>address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
function accountVector(name:string):string {const entry=vectors.vectors.find(v=>v.category==='account'&&v.name===name);if(!entry)throw Error('Missing native account vector '+name);return entry.hex;}
async function runtimeFixture(k=2,first=false,referral=false,version:'legacy'|0='legacy',signer?:Address,newReferral=false,terms?:ChainAdmission['terms']) {
  const program=key(1),buyer=signer??key(2),mint=key(3),buyerToken=key(4),payer=buyer,referrer=key(6);
  const original=g.getMarketDecoder().decode(Uint8Array.from(Buffer.from(accountVector('Market'),'hex')));
  const base=terms?{...original,marketId:Uint8Array.from(Buffer.from(terms.marketId,'hex')),termsHash:Uint8Array.from(Buffer.from(terms.termsHash,'hex'))}:original;
  const [market,marketBump]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),base.marketId]});
  const [position,positionBump]=await g.findPositionPda({market,buyer},{programAddress:program});const [vault,vaultBump]=await g.findVaultPda({market},{programAddress:program});
  const [config,configBump]=await g.findConfigPda({programAddress:program});
  const authority=(await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]}))[0];
  const [accrual,accrualBump]=await g.findReferralAccrualPda({market,referrer},{programAddress:program});
  const wire=(a:ReturnType<typeof key>,owner:ReturnType<typeof key>,data:ReadonlyUint8Array):WireAccount=>({address:a,owner,data});
  const pm={...base,version:1,bump:marketBump,vaultBump,k,status:0,epoch:2,admissionDeadlineSlot:0n,eventSeq:2n,reserveR:10n,feeLocked:0n,totalGross:10n,buyCount:1n,cashbackAccrued:0n,referralAccrued:0n,outcomes:Array.from({length:8},()=>({r:0n,s:0n,p:1n}))};
  const pp={version:1,bump:positionBump,market,authority:buyer,rentRefundTo:buyer,shares:Array<bigint>(8).fill(0n),grossPaid:0n,cashbackAccrued:0n,buyCount:0,settled:false,reserved:new Uint8Array(64)};
  const tc=(owner:ReturnType<typeof key>,amount:bigint)=>({mint,owner,amount,delegate:null,state:1,isNative:null,delegatedAmount:0n,closeAuthority:null});
  const configBase=g.getConfigDecoder().decode(Uint8Array.from(Buffer.from(accountVector('Config'),'hex')));
  const ra={version:1,bump:accrualBump,market,referrer,amount:0n,swept:false,rentRefundTo:payer,reserved:new Uint8Array(32)};
  const preState={market:wire(market,program,g.getMarketEncoder().encode(pm)),position:first?null:wire(position,program,g.getPositionEncoder().encode(pp)),buyerToken:wire(buyerToken,TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(buyer,10000n))),vault:wire(vault,TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(market,10n))),config:wire(config,program,g.getConfigEncoder().encode({...configBase,version:1,bump:configBump,usdcMint:mint})),mint:wire(mint,TOKEN_PROGRAM_ADDRESS,getMintEncoder().encode({mintAuthority:null,supply:10010n,decimals:6,isInitialized:true,freezeAuthority:null})),referralAccrual:referral&&!newReferral?wire(accrual,program,g.getReferralAccrualEncoder().encode(ra)):null};
  const setup=first?[g.getOpenPositionInstruction({payer:createNoopSigner(payer),market,authority:buyer,position},{programAddress:program})]:[];
  if(referral&&newReferral)setup.push(g.getOpenReferralAccrualInstruction({payer:createNoopSigner(payer),market,referrer,referralAccrual:accrual},{programAddress:program}));
  const build=buildUnsignedBuy({buy:{config,market,position,buyer:createNoopSigner(buyer),buyerToken,vault,usdcMint:mint,eventAuthority:authority,program,outcome:0,gross:100n,minShares:0n,expectedEpoch:2,clientIntentId:new Uint8Array(16),referrer:referral?referrer:null,referralAccrual:referral?accrual:undefined},programAddress:program,setupInstructions:setup,version,blockhash:blockhash(key(7)),lastValidBlockHeight:200n,feePayer:payer});
  const part=referral?1n:0n;
  const event={envelope:{schemaVersion:1,market,eventSeq:3n,slot:10n,unixTs:1n},authority:buyer,outcome:0,gross:100n,fee:2n,net:98n,shares:1001n,cashback:part,referrer:referral?referrer:null,referralAmount:part,epoch:2,clientIntentId:new Uint8Array(16),postR:108n,postS:1001n,postP:7n};
  const encoded=g.getBoughtEventEncoder().encode(event);
  const returned=(owner:ReturnType<typeof key>,data:ReadonlyUint8Array)=>({owner,data:[Buffer.from(data).toString('base64'),'base64'] as [string,string]});
  const response:SimulationResponse={context:{slot:10},value:{err:null,innerInstructions:[{index:build.buyIndex,instructions:[{programIdIndex:build.accountKeys.indexOf(program),accounts:[build.accountKeys.indexOf(authority)],data:getBase58Decoder().decode(encoded),stackHeight:2}]}],accounts:[returned(program,g.getMarketEncoder().encode({...pm,reserveR:108n,feeLocked:2n,totalGross:110n,buyCount:2n,eventSeq:3n,cashbackAccrued:part,referralAccrued:part,outcomes:pm.outcomes.map((o,i)=>i===0?{r:98n,s:1001n,p:7n}:o)})),returned(program,g.getPositionEncoder().encode({...pp,shares:[1001n,...Array<bigint>(7).fill(0n)],grossPaid:100n,cashbackAccrued:part,buyCount:1})),returned(TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(buyer,9900n))),returned(TOKEN_PROGRAM_ADDRESS,getTokenEncoder().encode(tc(market,110n))),...(referral?[returned(program,g.getReferralAccrualEncoder().encode({...ra,amount:part}))]:[])]}};
  return {context:{build,preState,minContextSlot:9,genesis:key(8),snapshotFingerprint:'synthetic-verified-snapshot'},response,event};
}

export async function nativeRuntimeFixture(validWallet=false,options:{first?:boolean;referral?:boolean;newReferral?:boolean;version?:'legacy'|0;terms?:ChainAdmission['terms']}={}) {
 const pair=validWallet?await crypto.subtle.generateKey({name:'Ed25519'},false,['sign','verify']):null;
 const signer=pair?address(getBase58Decoder().decode(new Uint8Array(await crypto.subtle.exportKey('raw',pair.publicKey)))):undefined;
 const {context,response}=await runtimeFixture(options.terms?.outcomes.length??2,options.first??false,options.referral??false,options.version??'legacy',signer,options.newReferral??false,options.terms);
 const market=g.getMarketDecoder().decode(context.preState.market.data);
 const terms=options.terms??{question:'Synthetic',period:'Local',rules:'Local',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}],score:null,evidence:'simulated' as const,termsHash:Buffer.from(market.termsHash).toString('hex'),marketId:Buffer.from(market.marketId).toString('hex')};
 const chain:ChainAdmission={terms,status:0,contextSlot:9n,epoch:2,genesis:context.genesis,sourceHealthy:true,expiresAt:Date.now()+60000};
 let live=chain,signs=0,reserves=0,commits=0,sends=0;
 let reserveWait:Promise<void>|undefined,signWait:Promise<void>|undefined;
 const wallet={address:context.build.input.feePayer,signTransaction:async(wire:Uint8Array)=>{signs++;if(!pair)throw Error('synthetic prompt');if(signWait)await signWait;const tx=getTransactionDecoder().decode(wire);const signature=await signBytes(pair.privateKey,tx.messageBytes);return getTransactionEncoder().encode({...tx,signatures:{[wallet.address]:signature}});}};
 let duringReserve=()=>{};
 const rows=new Map<string,JournalRecord>();
 const journal:JournalPort={reserve:async binding=>{reserves++;const result=reserveJournalAdmission(binding,[...rows.values()]);rows.set(result.record.id,result.record);duringReserve();if(reserveWait)await reserveWait;return result;},get:async id=>rows.get(id)??null,list:async()=>[...rows.values()],commitSigned:async(id,revision,packet,digest)=>{commits++;const record=commitJournalSigned(rows.get(id)!,revision,packet,digest);rows.set(id,record);return record;},transition:async(id,revision,state,status)=>{const record=transitionJournal(rows.get(id)!,revision,state,status);rows.set(id,record);return record;}};
 const requests:MandatoryDebitsRequest[]=[];
 let debitChange:(proof:MandatoryDebitsResponse)=>void=()=>{};let debitWait:Promise<void>|undefined,chainWait:Promise<void>|undefined;
 const getMandatoryDebits=async(request:MandatoryDebitsRequest):Promise<MandatoryDebitsResponse>=>{requests.push(structuredClone(request));const proof:MandatoryDebitsResponse={messageSha256:request.messageSha256,payer:request.payer,genesis:request.genesis,fee:{contextSlot:request.minContextSlot,value:5000n},accounts:{contextSlot:request.minContextSlot,payerLamports:100000n,rentAccounts:request.rentAccounts.map(a=>({...a,exists:false,owner:null,executable:false,dataLength:0,lamports:0n,rentMinimum:20000n}))}};debitChange(proof);if(debitWait)await debitWait;return proof;};
 let loaded={context:{...context,toleranceBps:200},transport:async()=>response,solFee:5000n as bigint|null,rent:0n as bigint|null,mint:String(context.build.input.buy.usdcMint)};
 let quoteContext=async()=>loaded;
 const rpc={getGenesisHash:async()=>chain.genesis,sendTransaction:async(wire:Uint8Array)=>{sends++;const tx=getTransactionDecoder().decode(wire);return getBase58Decoder().decode(tx.signatures[wallet.address]!);},getSignatureStatus:async()=>null};
 const runtime=createPurchaseRuntime({journal,rpc,getWallet:()=>wallet,getChain:async()=>{if(chainWait)await chainWait;return live;},getMandatoryDebits,quoteContext:()=>quoteContext()});
 const draft={gross:100n,outcome:0,toleranceBps:200,referrer:options.referral?String(key(6)):null as string|null};
 return {runtime,chain,draft,loaded,rows,requests,wallet,setDebitChange:(fn:typeof debitChange)=>{debitChange=fn;},waitDebits:(wait:Promise<void>)=>{debitWait=wait;},waitChain:(wait:Promise<void>)=>{chainWait=wait;},setLive:(next:ChainAdmission)=>{live=next;},onReserve:(fn:()=>void)=>{duringReserve=fn;},waitReserve:(wait:Promise<void>)=>{reserveWait=wait;},waitSign:(wait:Promise<void>)=>{signWait=wait;},setQuoteContext:(fn:typeof quoteContext)=>{quoteContext=fn;},counts:()=>({signs,reserves}),effects:()=>({commits,sends})};
}
