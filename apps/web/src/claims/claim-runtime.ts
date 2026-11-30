/** Native claim preparation composes the SDK with the single durable controller. */
import {address,getTransactionEncoder,type Address,type Blockhash} from '@solana/kit';
import {encodeBase64,hashBytes,prepareOperation,requireDevnetProfile,requireDevnetQuoteAccounts,type BonusRecordsSource,type BuyRecord,type JournalPort,type JournalRecord,type OperationIdentity,type OperationRpcPort,type PreparedOperation,type SignOnlyWallet,type SimulationTransport,type WireAccount,type LocalRehearsalProfile,type DevnetProfile,type AdmittedLocalRehearsalQuoteAccounts,type AdmittedDevnetQuoteAccounts} from '@flashpoint/client';
import {createTransactionController} from '../wallet/transaction-controller';
import {mandatoryDebits,stable,type MandatoryDebitsRequest,type MandatoryDebitsResponse,type RentAccount} from '../purchases/purchase-admission';
import {admitClaim,bonusClaimNeed,captureBonusRecords,captureDraft,captureNative,claimPoststate,economicSnapshot,requireLifetime,simulationRequest} from './claim-admission';
import type {ClaimReviewSnapshot} from './claim-review';
import type {PurchasePorts,DevnetDebitBinding} from '../purchases/purchase-runtime';
/** `allow.valve` is the separate user action that claims a rule-1 position without records. */
export type ClaimDraft=Readonly<{kind:'settle_position';market:Address;allow?:Readonly<{valve:true}>}|{kind:'claim_referral';recipient:Address;amount:bigint}>;
export type ClaimPins=Readonly<{genesis:string;program:Address;mint:Address}>;
export type NativeClaimContext=Readonly<{genesis:string;program:Address;mint:Address;contextSlot:bigint;blockhash:Blockhash;lastValidBlockHeight:bigint;blockHeight:bigint;expiresAt:number;config:WireAccount;mintAccount:WireAccount;quoteCommitment?:'confirmed';quoteProfile?:LocalRehearsalProfile|DevnetProfile;quoteAdmission?:AdmittedLocalRehearsalQuoteAccounts|AdmittedDevnetQuoteAccounts}>;
// FP-064: the position's claim cursor (null when absent) and the bank clock (unix seconds) plan rule-1 claims.
export type NativeClaimSnapshot=NativeClaimContext&Readonly<{marketAccount:WireAccount;position:WireAccount;destination:WireAccount;vault:WireAccount;claimCursor?:WireAccount|null;clockUnix?:bigint}|{ledger:WireAccount;recipient:WireAccount;referralVault:WireAccount}>;
export type ClaimPorts=Readonly<{journal:JournalPort;rpc:OperationRpcPort;getWallet:()=>SignOnlyWallet|null;getNativeState:(draft:ClaimDraft,selectedWallet:Address,purpose?:'operation')=>Promise<NativeClaimSnapshot>;simulation:SimulationTransport;getMandatoryDebits:PurchasePorts['getMandatoryDebits'];version?:'legacy'|0;bonusRecords?:BonusRecordsSource}>;
export type ClaimRuntime=Readonly<{invalidate:()=>void;read:()=>ClaimReviewSnapshot|null;prepare:(draft:ClaimDraft)=>Promise<{prepared:PreparedOperation;review:ClaimReviewSnapshot}>;submit:(id:string,scope:string,prepared:PreparedOperation)=>Promise<JournalRecord>;list:()=>Promise<readonly JournalRecord[]>;track:(id:string)=>Promise<JournalRecord>;resend:(id:string)=>Promise<JournalRecord>}>;
const immutablePrepared=(prepared:PreparedOperation):PreparedOperation=>{const copy=structuredClone(prepared);return Object.freeze({...copy,requiredSigners:Object.freeze([...copy.requiredSigners])});};
const debitsRequest=(prepared:Pick<PreparedOperation,'messageBase64'|'messageSha256'|'payer'|'genesisHash'>,minContextSlot:bigint,rentAccounts:readonly Readonly<RentAccount>[]):MandatoryDebitsRequest=>Object.freeze({messageBase64:prepared.messageBase64,messageSha256:prepared.messageSha256,payer:prepared.payer,genesis:prepared.genesisHash,minContextSlot,rentAccounts:Object.freeze([...rentAccounts])});
export function createClaimRuntime(ports:ClaimPorts,expected:ClaimPins):ClaimRuntime{
 const pins=Object.freeze({genesis:address(expected.genesis),program:address(expected.program),mint:address(expected.mint)}),version=ports.version??0;
 let generation=0;
 type Active={draft:ClaimDraft;snapshot:NativeClaimSnapshot;nativeEconomics:string;wallet:SignOnlyWallet;walletAddress:Address;identity:OperationIdentity;prepared:PreparedOperation;review:ClaimReviewSnapshot;request:MandatoryDebitsRequest;rentAccounts:readonly Readonly<RentAccount>[];debitBinding?:DevnetDebitBinding;debitEconomics:string;cap:bigint|null;known:boolean};
 let active:Active|null=null;
 const invalidate=()=>{generation++;active=null;};
 const requireDebitBinding=(binding:DevnetDebitBinding|undefined)=>{
  if(!binding)return;
  const profile=requireDevnetProfile(binding.profile),proof=requireDevnetQuoteAccounts(binding.quoteAccounts,profile,0);
  requireDevnetQuoteAccounts(proof,profile,proof.contextSlot);
  const configured=Object.getOwnPropertyDescriptor(ports.rpc,'configuredProfile');
  if(!configured||!('value' in configured)||configured.value!==profile)throw Error('Original devnet debit binding required');
 };
 const requireLive=(token:number,wallet:SignOnlyWallet,walletAddress:Address,snapshot?:NativeClaimSnapshot)=>{
  if(token!==generation||ports.getWallet()!==wallet||wallet.address!==walletAddress)throw Error('Review invalidated: wallet or generation');
  if(snapshot)requireLifetime(snapshot,pins);
 };
 const current=()=>{if(!active)return null;try{requireLive(generation,active.wallet,active.walletAddress,active.snapshot);return active;}catch{return null;}};
 const controller=createTransactionController({journal:ports.journal,rpc:ports.rpc,getWallet:ports.getWallet,getIdentity:()=>{const live=current();return live?.known?live.identity:null;}});
 return Object.freeze({invalidate,read:()=>current()?.review??null,list:()=>ports.journal.list(),track:controller.track,resend:controller.resend,
  async prepare(input:ClaimDraft){
   invalidate();const token=generation,draft=captureDraft(input),wallet=ports.getWallet();if(!wallet||typeof wallet.signTransaction!=='function')throw Error('Sign-only wallet required');const walletAddress=address(wallet.address);
   try{
    const observed=await ports.getNativeState(draft,walletAddress,'operation');requireLive(token,wallet,walletAddress);
    const snapshot=captureNative(observed,draft);requireLifetime(snapshot,pins);
    let debitBinding:DevnetDebitBinding|undefined;
    if(snapshot.quoteProfile?.mode==='devnet'){
     const profile=requireDevnetProfile(snapshot.quoteProfile),quoteAccounts=requireDevnetQuoteAccounts(snapshot.quoteAdmission,profile,0);
     requireDevnetQuoteAccounts(quoteAccounts,profile,quoteAccounts.contextSlot,snapshot.config,snapshot.mintAccount);
     debitBinding=Object.freeze({profile,quoteAccounts});requireDebitBinding(debitBinding);
    }
    // FP-064: a rule-1 winner's records come from the injected source; the valve, chosen apart, plans without them.
    const need=bonusClaimNeed(draft,snapshot);let records:readonly BuyRecord[]|null=null;
    if(need&&need!=='waiting'&&draft.kind==='settle_position'&&!draft.allow&&ports.bonusRecords){
     const observed=await ports.bonusRecords.walletRecords(draft.market,walletAddress);requireLive(token,wallet,walletAddress,snapshot);
     records=captureBonusRecords(observed,draft.market,walletAddress,need.buyCount);
    }
    // The valve pays less and cannot be undone: it is refused while the records claim works.
    if(need&&need!=='waiting'&&draft.kind==='settle_position'&&draft.allow?.valve&&ports.bonusRecords){
     const source=ports.bonusRecords,usable=await (async()=>{try{const list=captureBonusRecords(await source.walletRecords(draft.market,walletAddress),draft.market,walletAddress,need.buyCount);await admitClaim({kind:'settle_position',market:draft.market},snapshot,walletAddress,pins,version,list);return true;}catch{return false;}})();
     requireLive(token,wallet,walletAddress,snapshot);if(usable)throw Error('Buy records are available: claim with them, not the valve');
    }
    const admitted=await admitClaim(draft,snapshot,walletAddress,pins,version,records);requireLive(token,wallet,walletAddress,snapshot);requireDebitBinding(debitBinding);
    // The exact same unsigned wire is simulated and later prepared for the wallet.
    const wireBase64=encodeBase64(getTransactionEncoder().encode(admitted.transaction));
    const response=await ports.simulation(simulationRequest(admitted,snapshot,wireBase64));requireLive(token,wallet,walletAddress,snapshot);requireDebitBinding(debitBinding);
    const result=await claimPoststate(admitted,draft,snapshot,response),messageSha256=await hashBytes(admitted.messageBytes);requireLive(token,wallet,walletAddress,snapshot);
    // Only the feed that opens a rule-1 claim cursor pays rent; it comes back when the cursor closes.
    const bonus=admitted.bonus,rentAccounts=bonus?.rent??[];
    const request=debitsRequest({messageBase64:encodeBase64(admitted.messageBytes),messageSha256,payer:walletAddress,genesisHash:pins.genesis},result.contextSlot,rentAccounts);
    requireDebitBinding(debitBinding);
    const proof=await (debitBinding?ports.getMandatoryDebits(request,debitBinding):ports.getMandatoryDebits(request));requireLive(token,wallet,walletAddress,snapshot);requireDebitBinding(debitBinding);
    const debits=mandatoryDebits(request,proof),cap=debits.total;
    const fingerprint=await hashBytes(new TextEncoder().encode(stable({draft,pins,wallet:walletAddress,version,messageBase64:request.messageBase64,native:economicSnapshot(snapshot),poststate:result.poststate,economics:debits.economics,cap,...(bonus?{bonus:{path:bonus.path,step:bonus.step,steps:bonus.steps,kind:bonus.kind,winnings:bonus.winnings,cashback:bonus.cashback,rent:bonus.rent}}:{}),...(snapshot.quoteProfile?.mode==='devnet'?{quoteCommitment:'confirmed',devnetQuoteProfile:snapshot.quoteProfile.canonicalIdentity,devnetQuoteAccounts:snapshot.quoteAdmission!.accountFingerprint}:{})})));requireLive(token,wallet,walletAddress,snapshot);
    const identity=Object.freeze({payer:walletAddress,genesisHash:pins.genesis,reviewFingerprint:fingerprint,...(snapshot.quoteProfile?.mode==='devnet'?{devnetProfile:requireDevnetProfile(snapshot.quoteProfile)}:{})});
    const prepared=await prepareOperation({...identity,transaction:admitted.transaction,reviewedMessageBytes:admitted.messageBytes,requiredSigners:[walletAddress],programAddress:pins.program,blockhash:snapshot.blockhash,lastValidBlockHeight:snapshot.lastValidBlockHeight});requireLive(token,wallet,walletAddress,snapshot);
    // The existing journal admits at most128 URL-safe characters. Hash the full identity.
    const scope='claim_'+await hashBytes(new TextEncoder().encode(stable({pins,wallet:walletAddress,kind:draft.kind,account:result.account})));requireLive(token,wallet,walletAddress,snapshot);
    const review:ClaimReviewSnapshot=Object.freeze({fingerprint,kind:draft.kind,amount:result.amount,winnings:result.winnings,cashback:result.cashback,refund:result.refund,recipient:result.recipient,ledgerBalance:result.ledgerBalance,account:result.account,scope,wallet:walletAddress,network:pins.genesis,mint:pins.mint,asOf:`${snapshot.quoteCommitment??'finalized'} slot ${result.contextSlot}`,solFee:debits.fee,rent:debits.rent,solTotal:debits.total,solCap:cap,payerLamports:debits.balance,...(bonus?{bonus:Object.freeze({path:bonus.path,step:bonus.step,steps:bonus.steps,final:bonus.kind==='final',createsCursor:bonus.rent.length>0,planned:bonus.planned})}:{})});
    active={draft,snapshot,nativeEconomics:economicSnapshot(snapshot),wallet,walletAddress,identity,prepared:immutablePrepared(prepared),review,request,rentAccounts,debitBinding,debitEconomics:debits.economics,cap,known:cap!==null&&debits.balance!==null&&debits.balance>=cap};
    return {prepared,review};
   }catch(error){if(generation===token)invalidate();throw error;}
  },
  async submit(id:string,scope:string,input:PreparedOperation){
   // Full caller packet is captured before any await; its fingerprint alone is insufficient.
   const prepared=immutablePrepared(input),admitted=current(),token=generation;
   if(!admitted||!admitted.known||scope!==admitted.review.scope||stable(prepared)!==stable(admitted.prepared))throw Error('Review invalidated: full packet or scope');
   try{
    requireDebitBinding(admitted.debitBinding);
    const observed=await ports.getNativeState(admitted.draft,admitted.walletAddress,'operation');requireLive(token,admitted.wallet,admitted.walletAddress,admitted.snapshot);requireDebitBinding(admitted.debitBinding);
    const latest=captureNative(observed,admitted.draft);requireLifetime(latest,pins);
    if(active!==admitted||latest.quoteProfile!==admitted.snapshot.quoteProfile||economicSnapshot(latest)!==admitted.nativeEconomics||latest.contextSlot<admitted.snapshot.contextSlot||latest.blockHeight<admitted.snapshot.blockHeight||latest.blockHeight>admitted.snapshot.lastValidBlockHeight)throw Error('Native review changed');
    const minimum=latest.contextSlot>admitted.request.minContextSlot?latest.contextSlot:admitted.request.minContextSlot;
    const proof=await (admitted.debitBinding?ports.getMandatoryDebits(debitsRequest(prepared,minimum,admitted.rentAccounts),admitted.debitBinding):ports.getMandatoryDebits(debitsRequest(prepared,minimum,admitted.rentAccounts)));requireLive(token,admitted.wallet,admitted.walletAddress,admitted.snapshot);requireDebitBinding(admitted.debitBinding);
    const debits=mandatoryDebits(debitsRequest(prepared,minimum,admitted.rentAccounts),proof);
    if(active!==admitted||!current()||admitted.cap===null||debits.total!==admitted.cap||debits.balance===null||debits.balance<admitted.cap||debits.economics!==admitted.debitEconomics)throw Error('Mandatory debits changed; new review required');
   }catch(error){if(generation===token)invalidate();throw error;}
   return controller.submit({id,scope,prepared});
  }
 });
}
