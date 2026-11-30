/** Unsigned generated Buy messages and authenticated bounded simulation. No signer invocation. */
import { appendTransactionMessageInstructions, compileTransaction, compileTransactionMessage, createTransactionMessage, getBase58Encoder, getBase64Decoder, getProgramDerivedAddress, getTransactionEncoder, setTransactionMessageFeePayer, setTransactionMessageLifetimeUsingBlockhash, type Address, type Blockhash, type Instruction, type ReadonlyUint8Array } from '@solana/kit';
import { getBuyInstruction, getBuyInstructionDataDecoder, parseBoughtEvent, BOUGHT_EVENT_DISCRIMINATOR, findPositionPda, findVaultPda, findConfigPda, findReferralAccrualPda, getConfigDecoder, getReferralAccrualDecoder, OPEN_POSITION_DISCRIMINATOR, OPEN_REFERRAL_ACCRUAL_DISCRIMINATOR, type BuyInput, type BoughtEvent } from './generated/index.js';
import { getMintCodec, TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { owned, marketAccount, positionAccount, tokenAccount, canonicalClassicSplBytes, rpcAccount, requireDevnetAccounts, requireDevnetQuoteAccounts, requireLocalRehearsalQuoteAccounts, type AdmittedLocalRehearsalQuoteAccounts, type AdmittedDevnetAccounts, type AdmittedDevnetQuoteAccounts, type BuyPreState } from './accounts.js';
import { fingerprint, minimumShares, tolerance } from './quote.js';
import { bonusChainStep, encodeMarketBonus, encodePositionChain, marketBonus, openSecsAt, positionChain, RULE_LATE_BONUS } from './bonus.js';
import { localhostRpc, requireDevnetProfile, requireLocalRehearsalProfile, type LocalRehearsalProfile, type DevnetProfile } from './config.js';
export type BuildBuy = Readonly<{buy: BuyInput; programAddress: Address; setupInstructions?: readonly Instruction[]; version:'legacy'|0; blockhash:Blockhash; lastValidBlockHeight:bigint; feePayer:Address}>;
export function buildUnsignedBuy(input: BuildBuy) {
  const buy=getBuyInstruction(input.buy,{programAddress:input.programAddress});
  const setup=input.setupInstructions??[];
  const message=appendTransactionMessageInstructions([...setup,buy],setTransactionMessageLifetimeUsingBlockhash({blockhash:input.blockhash,lastValidBlockHeight:input.lastValidBlockHeight},setTransactionMessageFeePayer(input.feePayer,createTransactionMessage({version:input.version}))));
  const transaction=compileTransaction(message); const compiled=compileTransactionMessage(message);
  return {transaction,messageBytes:transaction.messageBytes,wireBase64:getBase64Decoder().decode(getTransactionEncoder().encode(transaction)),buyIndex:setup.length,accountKeys:compiled.staticAccounts,input};
}
export type BuiltBuy = ReturnType<typeof buildUnsignedBuy>;
export type SimulationInnerInstruction = {programIdIndex?:number;programId?:string;accounts?:number[]|string[];data?:string;stackHeight?:number|null;program?:string;parsed?:{type:string;info:Record<string,unknown>}};
export type SimulationResponse = {context:{slot:number};value:{err:unknown;innerInstructions?:null|{index:number;instructions:SimulationInnerInstruction[]}[];accounts?:null|({owner:string;data:[string,string];executable?:boolean}|null)[]}};
export type SimulationRequest = Readonly<{method:'simulateTransaction';params:readonly [string,{encoding:'base64';sigVerify:false;innerInstructions:true;commitment:'finalized'|'confirmed';replaceRecentBlockhash:false;minContextSlot:number;accounts:{encoding:'base64';addresses:Address[]}}]}>;
export type SimulationTransport = (request:SimulationRequest)=>Promise<SimulationResponse>;
const devnetTransportProfiles = new WeakMap<SimulationTransport, DevnetProfile>();
/** Literal-loopback transport. A caller may instead inject its admitted normal RPC transport. */
export function loopbackSimulationTransport(endpoint:string):SimulationTransport {
  return boundedSimulationTransport(localhostRpc(endpoint));
}

/** Explicit configured devnet transport. Profile pins still require independent chain admission. */
export function devnetSimulationTransport(profile:DevnetProfile):SimulationTransport {
  const selected = requireDevnetProfile(profile), transport = boundedSimulationTransport(selected.rpcUrl);
  devnetTransportProfiles.set(transport, selected); return transport;
}

const simulationTimeoutMs = 10_000;
const simulationResponseCap = 1_048_576;

function beforeDeadline<T>(signal:AbortSignal,operation:()=>Promise<T>):Promise<T> {
  return new Promise((resolve,reject)=>{
    const aborted=()=>{signal.removeEventListener('abort',aborted);reject(new DOMException('RPC transport aborted','AbortError'));};
    if(signal.aborted){aborted();return;}
    signal.addEventListener('abort',aborted,{once:true});
    const done=(result:T)=>{signal.removeEventListener('abort',aborted);resolve(result);};
    const failed=(error:unknown)=>{signal.removeEventListener('abort',aborted);reject(error);};
    try {operation().then(done,failed);} catch(error) {failed(error);}
  });
}

function boundedSimulationTransport(url:string):SimulationTransport {
  return async request=>{
    try {
      const signal=AbortSignal.timeout(simulationTimeoutMs),deadline=performance.now()+simulationTimeoutMs;
      const checkDeadline=()=>{if(signal.aborted || performance.now()>=deadline) throw new DOMException('RPC transport aborted','AbortError');};
      const response=await beforeDeadline(signal,()=>fetch(url,{method:'POST',redirect:'error',credentials:'omit',headers:{'content-type':'application/json'},body:JSON.stringify({jsonrpc:'2.0',id:1,method:'simulateTransaction',params:request.params}),signal}));
      if(response.redirected || !response.ok || !response.body) {
        void response.body?.cancel().catch(()=>{});throw new Error('RPC transport failed');
      }
      const reader=response.body.getReader();const chunks:Uint8Array[]=[];let length=0;
      try {
        for (;;) {
          checkDeadline();const next=await beforeDeadline(signal,()=>reader.read());if(next.done) break;
          if(next.value.byteLength>simulationResponseCap-length) throw new Error('RPC response too large');
          length+=next.value.byteLength;chunks.push(next.value);
        }
      } catch(error) {void reader.cancel().catch(()=>{});throw error;} finally {reader.releaseLock();}
      checkDeadline();
      const bytes=new Uint8Array(length);let offset=0;
      for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.byteLength;}
      let result;
      try {result=JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes));} catch {throw new Error('RPC malformed response');}
      checkDeadline();
      if(!result || typeof result!=='object' || Array.isArray(result) || result.jsonrpc!=='2.0' || result.id!==1 || Object.hasOwn(result,'result')===Object.hasOwn(result,'error')) throw new Error('RPC malformed response');
      if(Object.hasOwn(result,'error')) {
        const error=result.error;
        if(!error || typeof error!=='object' || Array.isArray(error) || !Number.isSafeInteger(error.code) || typeof error.message!=='string') throw new Error('RPC malformed response');
        throw new Error('RPC simulation error');
      }
      if(!result.result || typeof result.result!=='object' || Array.isArray(result.result)) throw new Error('RPC malformed response');
      return result.result;
    } catch(error) {
      if(error instanceof Error && ['AbortError','TimeoutError'].includes(error.name)) throw new Error('RPC transport aborted');
      if(error instanceof Error && ['RPC transport failed','RPC response too large','RPC malformed response','RPC simulation error'].includes(error.message)) throw new Error(error.message);
      throw new Error('RPC transport failed');
    }
  };
}
export type QuoteContext = Readonly<{build:BuiltBuy;preState:BuyPreState;minContextSlot:number;genesis:string;snapshotFingerprint:string;toleranceBps?:number;devnetProfile?:DevnetProfile;devnetAdmission?:AdmittedDevnetAccounts|AdmittedDevnetQuoteAccounts;quoteCommitment?:'confirmed';localRehearsalProfile?:LocalRehearsalProfile;localRehearsalQuoteAdmission?:AdmittedLocalRehearsalQuoteAccounts}>;
type DevnetQuoteBinding = {mode:'devnet';commitment:'finalized';profile:DevnetProfile;proof:AdmittedDevnetAccounts}|{mode:'devnet';commitment:'confirmed';profile:DevnetProfile;proof:AdmittedDevnetQuoteAccounts}|{mode:'local-rehearsal';commitment:'confirmed';profile:LocalRehearsalProfile;proof:AdmittedLocalRehearsalQuoteAccounts};
function quoteAdmission(context: QuoteContext, transport: SimulationTransport): DevnetQuoteBinding | undefined {
  const localProfile=Object.getOwnPropertyDescriptor(context,'localRehearsalProfile'),localProof=Object.getOwnPropertyDescriptor(context,'localRehearsalQuoteAdmission'),commitment=Object.getOwnPropertyDescriptor(context,'quoteCommitment');
  const profileDescriptor=Object.getOwnPropertyDescriptor(context,'devnetProfile'),proofDescriptor=Object.getOwnPropertyDescriptor(context,'devnetAdmission');
  const transportProfile=devnetTransportProfiles.get(transport);
  if(localProfile||localProof||(commitment&&!profileDescriptor&&!proofDescriptor)){
    try {
      if(!localProfile||!localProof||!commitment||[localProfile,localProof,commitment].some(d=>!d.enumerable||!('value' in d))||commitment.value!=='confirmed'||profileDescriptor||proofDescriptor||transportProfile)throw new Error();
      const profile=requireLocalRehearsalProfile(localProfile.value);
      if(context.genesis!==profile.expectedGenesisHash||context.build.input.programAddress!==profile.programAddress)throw new Error();
      const proof=requireLocalRehearsalQuoteAccounts(localProof.value,profile,context.minContextSlot,context.preState.config,context.preState.mint);
      return {mode:'local-rehearsal',commitment:'confirmed',profile,proof};
    }catch{throw new Error('Confirmed local quote admission refused');}
  }
  if(!profileDescriptor&&!proofDescriptor&&!transportProfile)return undefined;
  try {
    if(!profileDescriptor||!proofDescriptor||!('value' in profileDescriptor)||!('value' in proofDescriptor)||!profileDescriptor.enumerable||!proofDescriptor.enumerable)throw new Error();
    const profile=requireDevnetProfile(profileDescriptor.value);
    if((transportProfile&&transportProfile!==profile)||context.genesis!==profile.expectedGenesisHash||context.build.input.programAddress!==profile.programAddress)throw new Error();
    if(commitment){
      if(!commitment.enumerable||!('value' in commitment)||commitment.value!=='confirmed')throw new Error();
      const proof=requireDevnetQuoteAccounts(proofDescriptor.value,profile,context.minContextSlot,context.preState.config,context.preState.mint);
      return {mode:'devnet',commitment:'confirmed',profile,proof};
    }
    const proof=requireDevnetAccounts(proofDescriptor.value,profile,context.minContextSlot,context.preState.config,context.preState.mint);
    return {mode:'devnet',commitment:'finalized',profile,proof};
  }catch{throw new Error('Devnet quote admission refused');}
}
function requireUnchangedAdmission(context: QuoteContext, transport: SimulationTransport, admission?: DevnetQuoteBinding): void {
  const current=quoteAdmission(context,transport);
  if(current?.profile!==admission?.profile||current?.proof!==admission?.proof||current?.commitment!==admission?.commitment)throw new Error('Devnet quote admission refused');
}
const equalBytes=(a:ReadonlyUint8Array,b:ReadonlyUint8Array)=>a.length===b.length&&a.every((v,i)=>v===b[i]);
const stable=(value:unknown)=>JSON.stringify(value,(_,v)=>typeof v==='bigint'?v.toString():v);
// Slot and wall-clock time are simulation provenance, not reviewed economics.
const economicEvent=(event:BoughtEvent)=>({...event,envelope:{schemaVersion:event.envelope.schemaVersion,market:event.envelope.market,eventSeq:event.envelope.eventSeq}});
const sameOption=(a:BoughtEvent['referrer'],b:ReturnType<typeof getBuyInstructionDataDecoder> extends {decode(v:ReadonlyUint8Array):infer T}?T extends {referrer:infer R}?R:never:never)=>JSON.stringify(a)===JSON.stringify(b);
export async function simulateBuyQuote(context:QuoteContext,transport:SimulationTransport) {
  const admission = quoteAdmission(context, transport);
  const {build,preState}=context; const input=build.input; const ix=getBuyInstruction(input.buy,{programAddress:input.programAddress});
  // Rebuild to reject mutation of the input, bytes or instruction metadata after construction.
  const rebuilt=buildUnsignedBuy(input);
  if(!equalBytes(build.messageBytes,rebuilt.messageBytes) || build.wireBase64!==rebuilt.wireBase64 || build.buyIndex!==rebuilt.buyIndex || JSON.stringify(build.accountKeys)!==JSON.stringify(rebuilt.accountKeys)) throw new Error('Changed message');
  const args=getBuyInstructionDataDecoder().decode(ix.data); const keys=ix.accounts.map(a=>a.address);
  const marketKey=keys[1]!, positionKey=keys[2]!, buyer=keys[3]!, buyerToken=keys[4]!, vault=keys[5]!, mint=keys[6]!, authority=keys[9]!;
  if(keys[10]!==input.programAddress) throw new Error('Program identity mismatch');
  const [expectedPosition,positionBump]=await findPositionPda({market:marketKey,buyer},{programAddress:input.programAddress});
  const [expectedVault,vaultBump]=await findVaultPda({market:marketKey},{programAddress:input.programAddress});
  const [eventAuthority]=await getProgramDerivedAddress({programAddress:input.programAddress,seeds:[new TextEncoder().encode('__event_authority')]});
  if(positionKey!==expectedPosition || vault!==expectedVault || authority!==eventAuthority) throw new Error('PDA identity mismatch');
  owned(preState.config,keys[0]!,input.programAddress);
  const [configKey,configBump]=await findConfigPda({programAddress:input.programAddress});
  const config=getConfigDecoder().decode(preState.config.data);
  if(keys[0]!==configKey || config.version!==1 || config.bump!==configBump || config.usdcMint!==mint || keys[7]!==TOKEN_PROGRAM_ADDRESS) throw new Error('Config or mint identity mismatch');
  owned(preState.mint,mint,TOKEN_PROGRAM_ADDRESS);
  const mintCodec=getMintCodec(); const mintValue=mintCodec.decode(preState.mint.data);
  if(mintValue.decimals!==6 || !mintValue.isInitialized || !canonicalClassicSplBytes(preState.mint.data,mintCodec.encode(mintValue))) throw new Error('Invalid classic mint');
  const preMarket=marketAccount(preState.market,marketKey,input.programAddress);
  const [expectedMarket,marketBump]=await getProgramDerivedAddress({programAddress:input.programAddress,seeds:[new TextEncoder().encode('market'),preMarket.marketId]});
  if(marketKey!==expectedMarket || preMarket.bump!==marketBump || preMarket.vaultBump!==vaultBump) throw new Error('Market PDA identity mismatch');
  const prePosition=preState.position?positionAccount(preState.position,positionKey,input.programAddress,marketKey,buyer):null;
  if(prePosition && prePosition.bump!==positionBump) throw new Error('Position PDA identity mismatch');
  // FP-064: a rule-1 buy appends its record to the market and position chains.
  const preRule=marketBonus(preMarket);
  const prePositionChain=prePosition?positionChain(preRule.rule,prePosition):new Uint8Array(32);
  const setup=input.setupInstructions??[];
  if(!prePosition) {
    const opens=setup.filter(instruction=>instruction.programAddress===input.programAddress && instruction.data && equalBytes(instruction.data,OPEN_POSITION_DISCRIMINATOR));
    const accounts=opens[0]?.accounts;
    if(opens.length!==1 || !accounts || accounts.length!==5 || accounts[1]?.address!==marketKey || accounts[2]?.address!==buyer || accounts[3]?.address!==positionKey || accounts[4]?.address!=='11111111111111111111111111111111') throw new Error('Missing or invalid position setup');
  }
  const preBuyer=tokenAccount(preState.buyerToken,buyerToken,mint,buyer); const preVault=tokenAccount(preState.vault,vault,mint,marketKey);
  if(preMarket.status!==0 || preMarket.epoch!==args.expectedEpoch || args.outcome>=preMarket.k || args.gross<=0n || preBuyer.amount<args.gross) throw new Error('Stale, paused, or invalid input');
  if(!Number.isSafeInteger(context.minContextSlot)||context.minContextSlot<0 || !context.genesis || !context.snapshotFingerprint) throw new Error('Missing quote context');
  if(preMarket.admissionDeadlineSlot!==0n && BigInt(context.minContextSlot)>preMarket.admissionDeadlineSlot) throw new Error('Admission expired');
  const addresses=[marketKey,positionKey,buyerToken,vault];
  let referralBump:number|undefined;let referralRent:Address|undefined;
  let oldAccrual:ReturnType<ReturnType<typeof getReferralAccrualDecoder>['decode']>|null=null;
  if(args.referrer.__option==='Some') {
    if(args.referrer.value===buyer) throw new Error('Self referral');
    const [referralKey,bump]=await findReferralAccrualPda({market:marketKey,referrer:args.referrer.value},{programAddress:input.programAddress});
    if(keys[8]!==referralKey) throw new Error('Referral identity mismatch');
    addresses.push(referralKey);referralBump=bump;
    if(preState.referralAccrual) {
      owned(preState.referralAccrual,referralKey,input.programAddress); oldAccrual=getReferralAccrualDecoder().decode(preState.referralAccrual.data);
      if(oldAccrual.version!==1 || oldAccrual.bump!==bump || oldAccrual.market!==marketKey || oldAccrual.referrer!==args.referrer.value || oldAccrual.swept) throw new Error('Referral identity mismatch');
    } else {
      const opens=setup.filter(instruction=>instruction.programAddress===input.programAddress && instruction.data && equalBytes(instruction.data,OPEN_REFERRAL_ACCRUAL_DISCRIMINATOR));
      const accounts=opens[0]?.accounts;
      if(opens.length!==1 || !accounts || accounts.length!==5 || accounts[1]?.address!==marketKey || accounts[2]?.address!==args.referrer.value || accounts[3]?.address!==referralKey || accounts[4]?.address!=='11111111111111111111111111111111') throw new Error('Missing or invalid referral setup');
      referralRent=accounts[0]!.address;
    }
  } else if(keys[8]!==input.programAddress || preState.referralAccrual) throw new Error('Unexpected referral');
  requireUnchangedAdmission(context, transport, admission);
  const result=await transport({method:'simulateTransaction',params:[build.wireBase64,{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:admission?.commitment??'finalized',replaceRecentBlockhash:false,minContextSlot:context.minContextSlot,accounts:{encoding:'base64',addresses}}]});
  requireUnchangedAdmission(context, transport, admission);
  if(result.value.err!==null || !Number.isSafeInteger(result.context.slot) || result.context.slot<context.minContextSlot || !result.value.innerInstructions || result.value.innerInstructions.length>64 || result.value.accounts?.length!==addresses.length) throw new Error('Failed or incomplete simulation');
  const events:BoughtEvent[]=[];
  for(const group of result.value.innerInstructions) {
    if(!Number.isSafeInteger(group.index) || group.index<0 || group.index>build.buyIndex || !Array.isArray(group.instructions) || group.instructions.length>128) throw new Error('Invalid metadata group');
    for(const inner of group.instructions) {
      if(!inner || inner.stackHeight!==2) throw new Error('Invalid metadata depth');
      const indexed=Object.hasOwn(inner,'programIdIndex');const addressed=Object.hasOwn(inner,'programId');
      if(indexed===addressed) throw new Error('Ambiguous metadata identity');
      let program:string;let accounts:string[]=[];
      if(indexed) {
        if(!Number.isSafeInteger(inner.programIdIndex) || inner.programIdIndex!<0 || inner.programIdIndex!>=build.accountKeys.length || !Array.isArray(inner.accounts) || inner.accounts.length>128 || inner.accounts.some(i=>!Number.isSafeInteger(i)||typeof i!=='number'||i<0||i>=build.accountKeys.length) || inner.parsed!==undefined || inner.program!==undefined) throw new Error('Invalid compiled metadata');
        program=build.accountKeys[inner.programIdIndex!]!;accounts=(inner.accounts as number[]).map(i=>build.accountKeys[i]!);
      } else {
        if(typeof inner.programId!=='string') throw new Error('Invalid metadata identity');
        program=inner.programId;
        if(inner.parsed!==undefined) {
          const system=program==='11111111111111111111111111111111';const token=program===TOKEN_PROGRAM_ADDRESS;
          if((!system&&!token) || inner.program!==(system?'system':'spl-token') || inner.data!==undefined || inner.accounts!==undefined || !inner.parsed || typeof inner.parsed.type!=='string' || !inner.parsed.type || typeof inner.parsed.info!=='object' || inner.parsed.info===null || Array.isArray(inner.parsed.info)) throw new Error('Invalid parsed metadata');
          continue;
        }
        if(inner.program!==undefined || !Array.isArray(inner.accounts) || inner.accounts.length>128 || inner.accounts.some(a=>typeof a!=='string'||!build.accountKeys.includes(a as Address))) throw new Error('Invalid addressed metadata');
        accounts=inner.accounts as string[];
      }
      if(program!==input.programAddress && program!==TOKEN_PROGRAM_ADDRESS && program!=='11111111111111111111111111111111') throw new Error('Unknown metadata program');
      if(typeof inner.data!=='string' || inner.data.length>2048) throw new Error('Unbounded metadata');
      const bytes=getBase58Encoder().encode(inner.data);
      if(bytes.length<8 || !equalBytes(bytes.slice(0,8),BOUGHT_EVENT_DISCRIMINATOR)) continue;
      if(group.index!==build.buyIndex || program!==input.programAddress || accounts.length!==1 || accounts[0]!==authority) throw new Error('Foreign Bought CPI');
      events.push(parseBoughtEvent(bytes));
    }
  }
  if(events.length!==1) throw new Error('Missing or duplicate Bought event');
  const event=events[0]!;
  if(preMarket.admissionDeadlineSlot!==0n && event.envelope.slot>preMarket.admissionDeadlineSlot) throw new Error('Admission expired');
  if(event.envelope.slot<BigInt(context.minContextSlot) || (args.referrer.__option==='None' && (event.cashback!==0n || event.referralAmount!==0n))) throw new Error('Invalid event context');
  if(event.envelope.schemaVersion!==1 || event.envelope.market!==marketKey || event.authority!==buyer || event.gross!==args.gross || event.outcome!==args.outcome || event.epoch!==args.expectedEpoch || !equalBytes(event.clientIntentId,args.clientIntentId) || !sameOption(event.referrer,args.referrer) || event.shares<=0n || event.shares<args.minShares || event.net+event.fee!==event.gross || event.cashback!==event.referralAmount || event.envelope.slot>BigInt(result.context.slot)) throw new Error('Bought input mismatch');
  const accounts=result.value.accounts!.map((value,i)=>rpcAccount(addresses[i]!,value));
  const postMarket=marketAccount(accounts[0]!,marketKey,input.programAddress);
  const postPosition=positionAccount(accounts[1]!,positionKey,input.programAddress,marketKey,buyer);
  const postBuyer=tokenAccount(accounts[2]!,buyerToken,mint,buyer), postVault=tokenAccount(accounts[3]!,vault,mint,marketKey);
  let expectedMarketReserved:ReadonlyUint8Array=preMarket.reserved,expectedPositionReserved:ReadonlyUint8Array=prePosition?.reserved??new Uint8Array(64);
  if(preRule.rule===RULE_LATE_BONUS) {
    const record={outcome:args.outcome,since:openSecsAt(preRule.openSecs,preRule.lastResumeTs,event.envelope.unixTs),shares:event.shares,gross:args.gross};
    expectedMarketReserved=encodeMarketBonus({...preRule,buyChain:await bonusChainStep(preRule.buyChain,record)});
    expectedPositionReserved=encodePositionChain(await bonusChainStep(prePositionChain,record));
  }
  const expectedPostMarket={...preMarket,reserved:expectedMarketReserved,reserveR:preMarket.reserveR+event.net,feeLocked:preMarket.feeLocked+event.fee,totalGross:preMarket.totalGross+event.gross,buyCount:preMarket.buyCount+1n,eventSeq:preMarket.eventSeq+1n,cashbackAccrued:preMarket.cashbackAccrued+event.cashback,referralAccrued:preMarket.referralAccrued+event.referralAmount,outcomes:preMarket.outcomes.map((o,i)=>i===args.outcome?{r:o.r+event.net,s:o.s+event.shares,p:event.postP}:o)};
  if(stable(postMarket)!==stable(expectedPostMarket) || event.postR!==postMarket.reserveR || event.postS!==postMarket.outcomes[args.outcome]!.s || event.postP!==postMarket.outcomes[args.outcome]!.p || event.envelope.eventSeq!==postMarket.eventSeq || stable(postBuyer)!==stable({...preBuyer,amount:preBuyer.amount-event.gross}) || stable(postVault)!==stable({...preVault,amount:preVault.amount+event.gross})) throw new Error('Post-state mismatch');
  const oldShares=prePosition?.shares??Array<bigint>(8).fill(0n);
  const expectedPositionState={...(prePosition??postPosition),reserved:expectedPositionReserved,shares:oldShares.map((value,i)=>value+(i===args.outcome?event.shares:0n)),grossPaid:(prePosition?.grossPaid??0n)+event.gross,cashbackAccrued:(prePosition?.cashbackAccrued??0n)+event.cashback,buyCount:(prePosition?.buyCount??0)+1};
  if(stable(postPosition)!==stable(expectedPositionState) || (!prePosition && (postPosition.bump!==positionBump || postPosition.rentRefundTo!==buyer))) throw new Error('Position post-state mismatch');
  if(args.referrer.__option==='Some') {
    const account=accounts[4]!; owned(account,addresses[4]!,input.programAddress); const accrual=getReferralAccrualDecoder().decode(account.data);
    if(accrual.version!==1 || accrual.bump!==referralBump || (!oldAccrual && (accrual.rentRefundTo!==referralRent || accrual.reserved.some(value=>value!==0))) || accrual.market!==marketKey || accrual.referrer!==args.referrer.value || accrual.swept || accrual.amount!==(oldAccrual?.amount??0n)+event.referralAmount || (oldAccrual && stable(accrual)!==stable({...oldAccrual,amount:oldAccrual.amount+event.referralAmount}))) throw new Error('Referral post-state mismatch');
  }
  const bps=tolerance(context.toleranceBps); const minShares=minimumShares(event.shares,bps);
  const reviewFingerprint=await fingerprint(new TextEncoder().encode(stable({genesis:context.genesis,snapshot:context.snapshotFingerprint,preState,inputMessage:Array.from(build.messageBytes),bps,minShares,minContextSlot:context.minContextSlot,economics:economicEvent(event),epoch:event.epoch,...(admission?.mode==='local-rehearsal'?{quoteCommitment:'confirmed',localQuoteProfile:admission.profile.canonicalIdentity,localQuoteAccounts:admission.proof.accountFingerprint}:admission?.commitment==='confirmed'?{quoteCommitment:'confirmed',devnetQuoteProfile:admission.profile.canonicalIdentity,devnetQuoteAccounts:admission.proof.accountFingerprint}:admission?{devnetProfile:admission.profile.canonicalIdentity,devnetAccounts:admission.proof.accountFingerprint}:{})})));
  requireUnchangedAdmission(context, transport, admission);
  return Object.freeze({shares:event.shares,minShares,fee:event.fee,net:event.net,cashback:event.cashback,referralAmount:event.referralAmount,toleranceBps:bps,reviewFingerprint,context:{genesis:context.genesis,snapshotFingerprint:context.snapshotFingerprint,slot:result.context.slot,epoch:event.epoch},event});
}
type BuyQuote=Awaited<ReturnType<typeof simulateBuyQuote>>;
const reviewedOutput=(quote:BuyQuote)=>stable({shares:quote.shares,minShares:quote.minShares,fee:quote.fee,net:quote.net,cashback:quote.cashback,referralAmount:quote.referralAmount,toleranceBps:quote.toleranceBps,genesis:quote.context.genesis,snapshotFingerprint:quote.context.snapshotFingerprint,epoch:quote.context.epoch,event:economicEvent(quote.event)});
/** Rebuild with displayed minimum and require a second successful authenticated simulation. */
export async function simulateFinalBuy(context:QuoteContext,quote:Awaited<ReturnType<typeof simulateBuyQuote>>,transport:SimulationTransport) {
  const before=await simulateBuyQuote(context,transport);
  if(before.reviewFingerprint!==quote.reviewFingerprint || reviewedOutput(before)!==reviewedOutput(quote)) throw new Error('Review invalidated');
  const final=buildUnsignedBuy({...context.build.input,buy:{...context.build.input.buy,minShares:before.minShares}});
  const verified=await simulateBuyQuote({...context,build:final},transport);
  if(reviewedOutput(before)!==reviewedOutput(verified)) throw new Error('Review invalidated');
  return {build:final,quote:verified};
}
