/** Native CP3 simulation and CP4 durable controller compose without another sender. */
import {getPositionDecoder,getMarketDecoder,simulateBuyQuote,simulateFinalBuy,prepareOperation,requireDevnetProfile,requireDevnetQuoteAccounts,getMandatoryDebits as sdkMandatoryDebits,verifyChainTerms,getBuyInstruction,getBuyInstructionDataDecoder,encodeBase64,hashBytes,type QuoteContext,type SimulationTransport,type JournalPort,type OperationRpcPort,type SignOnlyWallet,type OperationIdentity,type ImmutableTerms,type PreparedOperation,type BuyPreState,type WireAccount} from '@flashpoint/client';
import {estimatePayout,lateBonusFlag} from './payout-estimate';
import {createTransactionController} from '../wallet/transaction-controller';
import type {PurchaseRuntime} from '../app';
import {admissionReason,type ChainAdmission} from '../markets/market-model';
import type {PurchaseDraft} from './trade-types';
import {canonicalBuy,mandatoryDebits,stable,u64,type MandatoryDebitsRequest,type MandatoryDebitsResponse} from './purchase-admission';
export type {MandatoryDebitsRequest,MandatoryDebitsResponse} from './purchase-admission';
// Reuse the SDK owner's exact binding rather than introduce another wire contract.
export type DevnetDebitBinding=NonNullable<Parameters<typeof sdkMandatoryDebits>[3]>;
export type PurchasePorts=Readonly<{journal:JournalPort;rpc:OperationRpcPort;getWallet:()=>SignOnlyWallet|null;getChain:(terms:ImmutableTerms)=>Promise<ChainAdmission>;quoteContext:(draft:PurchaseDraft,chain:ChainAdmission)=>Promise<{context:QuoteContext;transport:SimulationTransport;mint:string}>;getMandatoryDebits:(request:MandatoryDebitsRequest,binding?:DevnetDebitBinding)=>Promise<MandatoryDebitsResponse>;walletSlot?:React.ReactNode}>;
// Copy byte views into this runtime realm; native generated codecs use Uint8Array guards.
const copyAccount=(account:WireAccount):WireAccount=>({...account,data:new Uint8Array(account.data)});
const copyPreState=(s:BuyPreState):BuyPreState=>({...s,market:copyAccount(s.market),position:s.position?copyAccount(s.position):null,buyerToken:copyAccount(s.buyerToken),vault:copyAccount(s.vault),config:copyAccount(s.config),mint:copyAccount(s.mint),referralAccrual:s.referralAccrual?copyAccount(s.referralAccrual):s.referralAccrual});
const immutablePrepared=(prepared:PreparedOperation):PreparedOperation=>{const copy=structuredClone(prepared);return Object.freeze({...copy,requiredSigners:Object.freeze([...copy.requiredSigners])});};
function debitRequest(prepared:Pick<PreparedOperation,'messageBase64'|'messageSha256'|'payer'|'genesisHash'>,minContextSlot:bigint,rentAccounts:MandatoryDebitsRequest['rentAccounts']):MandatoryDebitsRequest {
 return Object.freeze({messageBase64:prepared.messageBase64,messageSha256:prepared.messageSha256,payer:prepared.payer,genesis:prepared.genesisHash,minContextSlot,rentAccounts:Object.freeze(rentAccounts.map(a=>Object.freeze({...a})))});
}
export function createPurchaseRuntime(ports:PurchasePorts):PurchaseRuntime {
 let current:OperationIdentity|null=null;
 let active:{chain:ChainAdmission;source:ChainAdmission;snapshot:ChainAdmission;terms:string;debitsKnown:boolean;prepared:PreparedOperation;request:MandatoryDebitsRequest;debitBinding?:DevnetDebitBinding;economics:string;cap:bigint|null}|null=null;
 let generation=0;
 const invalidate=()=>{generation++;current=null;active=null;};
 const requireGeneration=(token:number)=>{if(token!==generation)throw Error('Review invalidated');};
 const requireDebitBinding=(binding:DevnetDebitBinding|undefined)=>{
  if(!binding)return;
  const profile=requireDevnetProfile(binding.profile),proof=requireDevnetQuoteAccounts(binding.quoteAccounts,profile,0);
  requireDevnetQuoteAccounts(proof,profile,proof.contextSlot);
  const configured=Object.getOwnPropertyDescriptor(ports.rpc,'configuredProfile');
  if(!configured||!('value' in configured)||configured.value!==profile)throw Error('Original devnet debit binding required');
 };
 const matches=(chain:ChainAdmission,snapshot:ChainAdmission,terms:string)=>admissionReason(chain)===null&&Number.isFinite(chain.expiresAt)&&chain.genesis===snapshot.genesis&&chain.epoch===snapshot.epoch&&JSON.stringify(chain.terms)===terms;
 const getIdentity=()=>current&&active&&active.debitsKnown&&matches(active.chain,active.snapshot,active.terms)&&matches(active.source,active.snapshot,active.terms)&&admissionReason(active.snapshot)===null?current:null;
 const controller=createTransactionController({journal:ports.journal,rpc:ports.rpc,getWallet:ports.getWallet,getIdentity});
 return Object.freeze({invalidate,getPayer:()=>ports.getWallet()?.address??null,walletSlot:ports.walletSlot,getChain:ports.getChain,list:()=>ports.journal.list(),track:async(id:string)=>{await controller.track(id);},submit:async(id:string,scope:string,prepared:PreparedOperation)=>{
  // Capture the complete caller packet synchronously, before the first chain/debit await.
  const captured=immutablePrepared(prepared),identity=getIdentity(),admitted=active,token=generation;
  if(!identity||!admitted||captured.messageSha256!==admitted.prepared.messageSha256||stable(captured)!==stable(admitted.prepared))throw Error('Review invalidated');
  try{
   requireDebitBinding(admitted.debitBinding);
   const latest=await ports.getChain(admitted.snapshot.terms);requireGeneration(token);requireDebitBinding(admitted.debitBinding);
   if(current!==identity||active!==admitted||!matches(latest,admitted.snapshot,admitted.terms)||!getIdentity())throw Error('Review admission changed');
   admitted.chain=latest;u64(latest.contextSlot);
   const minimum=latest.contextSlot>admitted.request.minContextSlot?latest.contextSlot:admitted.request.minContextSlot;
   const request=debitRequest(captured,minimum,admitted.request.rentAccounts);
   const response=await (admitted.debitBinding?ports.getMandatoryDebits(request,admitted.debitBinding):ports.getMandatoryDebits(request));requireGeneration(token);requireDebitBinding(admitted.debitBinding);
   const refreshed=mandatoryDebits(request,response);
   if(!getIdentity()||active!==admitted||refreshed.total===null||refreshed.balance===null||admitted.cap===null||refreshed.balance<admitted.cap||refreshed.total!==admitted.cap||refreshed.economics!==admitted.economics)throw Error('Mandatory debits changed; new review required');
  }catch(error){if(generation===token)invalidate();throw error;}
  // The existing controller guards admission/expiry after verify, reserve and wallet awaits.
  return controller.submit({id,scope,prepared:captured});
 },quote:async(draft:PurchaseDraft,chain:ChainAdmission)=>{
  invalidate();const token=generation,snapshot=structuredClone(chain),terms=JSON.stringify(snapshot.terms);draft={...draft};
  const wallet=ports.getWallet();if(!wallet)throw Error('Sign-only wallet required');
  if(!matches(chain,snapshot,terms))throw Error('Market admission required');
  u64(snapshot.contextSlot);
  const loaded=await ports.quoteContext(draft,snapshot);requireGeneration(token);
  // Capture private identities and exact original Config/mint before caller-owned getters.
  const capturedContext=Object.getOwnPropertyDescriptor(loaded,'context');
  if(!capturedContext||!capturedContext.enumerable||!('value' in capturedContext))throw Error('Quote context data property required');
  const originalContext:QuoteContext=capturedContext.value,descriptors=Object.getOwnPropertyDescriptors(originalContext);
  for(const name of ['devnetProfile','devnetAdmission','quoteCommitment','localRehearsalProfile','localRehearsalQuoteAdmission']){
   const descriptor=descriptors[name];
   if(descriptor&&(!descriptor.enumerable||!('value' in descriptor)))throw Error('Quote admission data property required');
  }
  let debitBinding:DevnetDebitBinding|undefined;
  if(descriptors.devnetProfile?.value!==undefined||descriptors.devnetAdmission?.value!==undefined){
   const profile=requireDevnetProfile(descriptors.devnetProfile?.value),quoteAccounts=requireDevnetQuoteAccounts(descriptors.devnetAdmission?.value,profile,0);
   const preState=descriptors.preState;
   if(descriptors.quoteCommitment?.value!=='confirmed'||!preState||!preState.enumerable||!('value' in preState)||!preState.value||typeof preState.value!=='object')throw Error('Original confirmed quote required');
   const rows=Object.getOwnPropertyDescriptors(preState.value),config=rows.config,mintAccount=rows.mint;
   if(!config||!mintAccount||!config.enumerable||!mintAccount.enumerable||!('value' in config)||!('value' in mintAccount))throw Error('Quote accounts data property required');
   requireDevnetQuoteAccounts(quoteAccounts,profile,quoteAccounts.contextSlot,config.value,mintAccount.value);
   debitBinding=Object.freeze({profile,quoteAccounts});requireDebitBinding(debitBinding);
  }
  const source={...originalContext,preState:copyPreState(originalContext.preState)},mint=loaded.mint,transport=loaded.transport;
  const canonical=await canonicalBuy(source.build,source.preState,wallet.address);requireGeneration(token);
  const context={...source,build:canonical.build};
  const buy=getBuyInstructionDataDecoder().decode(getBuyInstruction(context.build.input.buy,{programAddress:context.build.input.programAddress}).data!);
  if((buy.referrer.__option==='Some'?buy.referrer.value:null)!==draft.referrer||mint!==context.build.input.buy.usdcMint)throw Error('Quote display mismatch');
  if(context.genesis!==snapshot.genesis||context.build.input.feePayer!==wallet.address||buy.gross!==draft.gross||buy.outcome!==draft.outcome||buy.expectedEpoch!==snapshot.epoch||context.toleranceBps!==draft.toleranceBps)throw Error('Quote context mismatch');
  await verifyChainTerms(context.preState.market,context.build.input.programAddress,snapshot.terms);requireGeneration(token);
  requireDebitBinding(debitBinding);
  const initial=await simulateBuyQuote(context,transport);requireGeneration(token);requireDebitBinding(debitBinding);
  const final=await simulateFinalBuy(context,initial,transport);requireGeneration(token);requireDebitBinding(debitBinding);
  const finalCanonical=await canonicalBuy(final.build,context.preState,wallet.address);requireGeneration(token);
  if(getBuyInstructionDataDecoder().decode(getBuyInstruction(finalCanonical.build.input.buy,{programAddress:finalCanonical.build.input.programAddress}).data!).minShares!==final.quote.minShares)throw Error('Final minimum mismatch');
  const messageSha256=await hashBytes(finalCanonical.build.messageBytes);requireGeneration(token);
  const finalSlot=BigInt(final.quote.context.slot),minimum=finalSlot>snapshot.contextSlot?finalSlot:snapshot.contextSlot;
  const request=debitRequest({messageBase64:encodeBase64(finalCanonical.build.messageBytes),messageSha256,payer:wallet.address,genesisHash:snapshot.genesis},minimum,finalCanonical.rentAccounts);
  requireDebitBinding(debitBinding);
  const response=await (debitBinding?ports.getMandatoryDebits(request,debitBinding):ports.getMandatoryDebits(request));requireGeneration(token);requireDebitBinding(debitBinding);
  const debits=mandatoryDebits(request,response),cap=debits.total;
  const fingerprint=await hashBytes(new TextEncoder().encode(stable({quote:final.quote.reviewFingerprint,messageSha256,payer:wallet.address,genesis:snapshot.genesis,economics:debits.economics,cap})));requireGeneration(token);
  const identity=Object.freeze({payer:wallet.address,genesisHash:snapshot.genesis,reviewFingerprint:fingerprint,...(context.devnetProfile?{devnetProfile:requireDevnetProfile(context.devnetProfile)}:{})});
  const prepared=await prepareOperation({...identity,transaction:finalCanonical.build.transaction,reviewedMessageBytes:finalCanonical.build.messageBytes,requiredSigners:[wallet.address],programAddress:finalCanonical.build.input.programAddress,blockhash:finalCanonical.build.input.blockhash,lastValidBlockHeight:finalCanonical.build.input.lastValidBlockHeight});requireGeneration(token);
  if(ports.getWallet()!==wallet||!matches(chain,snapshot,terms)||admissionReason(snapshot)!==null)throw Error('Wallet or source changed');
  const market=getMarketDecoder().decode(context.preState.market.data),ruleFlag=lateBonusFlag(market),estimate=estimatePayout({gross:draft.gross,prev:context.preState.position?getPositionDecoder().decode(context.preState.position.data).shares[draft.outcome]!:0n,preP:market.outcomes[draft.outcome]!.p,event:final.quote.event});
  const debitsKnown=cap!==null&&debits.balance!==null&&debits.balance>=cap;
  active={chain,source:chain,snapshot,terms,debitsKnown,prepared:immutablePrepared(prepared),request,debitBinding,economics:debits.economics,cap};current=identity;
  return {prepared,review:Object.freeze({fingerprint:identity.reviewFingerprint,question:snapshot.terms.question,outcomeLabel:snapshot.terms.outcomes.find(o=>o.index===draft.outcome)!.label,referrer:draft.referrer,gross:draft.gross,fee:final.quote.fee,cashback:final.quote.cashback,net:final.quote.net,quotedShares:final.quote.shares,minShares:final.quote.minShares,...estimate,...ruleFlag,averagePrice:estimate.averagePriceMicroPerShare,solFee:debits.fee,rent:debits.rent,solTotal:debits.total,solCap:cap,payerLamports:debits.balance,wallet:wallet.address,network:snapshot.genesis,mint,terms:snapshot.terms.termsHash,asOf:`${context.quoteCommitment??'finalized'} slot ${final.quote.context.slot}`,toleranceBps:draft.toleranceBps})};
 }});
}
