/** The sole native money protocol/SDK adapter. No Node, App, React, or curve runtime. */
import {address,blockhash,createNoopSigner,getProgramDerivedAddress,getTransactionDecoder,getTransactionEncoder,getBase58Encoder,getBase58Decoder,appendTransactionMessageInstructions,compileTransaction,createTransactionMessage,setTransactionMessageFeePayer,setTransactionMessageLifetimeUsingBlockhash,type Address,type Blockhash} from '@solana/kit';
import * as sdk from '@flashpoint/client';
import type {LoopbackRpc,NativeDebitRequest,NativeDebitProof} from '../../../../clients/ts/examples/direct.ts';
import type {ClaimDraft,NativeClaimSnapshot} from '../../src/claims/claim-runtime';
import {marketEconomics} from '../../src/markets/market-economics';
import type {ChainAdmission} from '../../src/markets/market-model';
import type {PurchaseDraft} from '../../src/purchases/trade-types';

export const MONEY_SCHEMA='flashpoint.fp003.money/v1';
const FIXTURE_TOLERANCE_BPS=200;
const U64=(1n<<64n)-1n;
export const accountRoles=['market','position','buyerToken','vault','config','mint','referralAccrual','referrerLedger','referralVault','payer','referralRecipient','activeSlot'] as const;
export type Role=typeof accountRoles[number];
export type NativeAccount=Readonly<{wire:sdk.WireAccount;lamports:bigint;rentEpoch:bigint;contextSlot:bigint}>;
export type AccountSet=Readonly<Record<Role,NativeAccount|null>>;
export type OperationKind='buy'|'settle_position'|'claim_referral';
export type Pins=Readonly<{rpc:string;genesis:Address;program:Address;elf:string;binary:string;compiler:string}>;
export type Scenario=Readonly<{id:string;market:Address;vault:Address;activeSlot:Address;k:number;outcomes:readonly number[];winner:number|null;terms:sdk.NativeTermsInput}>;
export type MoneySnapshot=Readonly<{scenarioId:string;walletId:string;operation:OperationKind;phase:bigint;pins:Pins;mint:Address;config:Address;market:Address;vault:Address;position:Address;buyer:Address;buyerToken:Address;feePayer:Address;rentPayer:Address;referrer:Address|null;referralAccrual:Address|null;ledger:Address;referralVault:Address;recipient:Address;referralAmount:bigint;k:number;outcome:number;gross:bigint;epoch:number;lifecycleSeq:bigint;eventSeq:bigint;status:number;intent:Uint8Array;blockhash:Blockhash;lastValidBlockHeight:bigint;contextSlot:bigint;accounts:AccountSet;terms:sdk.NativeTermsInput;expiresAt:number}>;
export type Init=Readonly<{pins:Pins;mint:Address;config:Address;ledger:Address;referralVault:Address;recipient:Address;wallets:readonly Readonly<{id:string;address:Address;token:Address}>[];scenarios:readonly Scenario[]}>;
type Request=Record<string,string>;
export type NativeRequest=(request:Request)=>Promise<string>;
export type LoopbackDependencies=Readonly<{parse:(text:string)=>unknown;rpc:(endpoint:string)=>LoopbackRpc;debits:(rpc:LoopbackRpc,input:NativeDebitRequest)=>Promise<NativeDebitProof>}>;
const keys:Record<string,readonly string[]>={
 ready:['rpc','genesis','program','context_slot','admin','mint','wallets','programAccount','programData','adminAccount','census','validator_argv','pins'],
 initialized:['rpc','genesis','program','mint','config','referralVault','referrerLedger','referralRecipient','wallets','scenarios','pins'],
 snapshot:['scenario_id','wallet_id','operationKinds','operation_kind','phase','rpc','genesis','program','mint','config','market','vault','position','buyer','buyerToken','feePayer','rentPayer','referrer','referralAccrual','referrerLedger','referralVault','referralRecipient','referralAmount','k','outcome','gross','expectedEpoch','lifecycleSeq','eventSeq','status','clientIntentId','blockhash','lastValidBlockHeight','minContextSlot','preState','nativeTerms','pins'],
 readback:['scenario_id','wallet_id','context_slot','accounts','signature_observations'],
 signed:['wireBase64','signature','message_sha256','signature_sha256','signature_length','cached'],
 admin:['action','scenario_id','status','lifecycleSeq','eventSeq'],
 negative:['name','scenario_id','wallet_id','evidence_class','classification','instruction_index','error_code','before_context_slot','after_context_slot','before_digest','after_digest','message_sha256','signature_sha256','executed_failure'],
 counters:['ram_signs','fault_signs','admin_submissions','signature_lookups','actual_buys','actual_positions','actual_settlements','actual_referral_claims','fault_ids'],
 closed:['cleanup'],refused:['reason']
};
function refuse(reason:string):never{throw Error('Native consumer rejected: '+reason);}
function fields(value:unknown,names:readonly string[]):asserts value is Record<string,unknown>{
 if(value===null||typeof value!=='object'||Array.isArray(value)||Object.getPrototypeOf(value)!==Object.prototype)refuse('plain closed object');
 const own=Reflect.ownKeys(value);if(own.length!==names.length||own.some(key=>typeof key!=='string'||!names.includes(key))||names.some(key=>!Object.hasOwn(value,key))||Object.values(Object.getOwnPropertyDescriptors(value)).some(d=>!d.enumerable||!('value' in d)))refuse('closed fields');
}
const string=(value:unknown)=>{if(typeof value!=='string'||value.length>16384)refuse('string');return value;};
const addr=(value:unknown)=>address(string(value));
export function decimal(value:unknown):bigint{const s=string(value);if(!/^(0|[1-9][0-9]{0,19})$/.test(s)||BigInt(s)>U64)refuse('canonical u64');return BigInt(s);}
export function safeNumber(value:unknown,max=Number.MAX_SAFE_INTEGER):number{if(typeof value!=='bigint'&&typeof value!=='number'||typeof value==='number'&&!Number.isSafeInteger(value)||value<0||BigInt(value)>BigInt(max))refuse('unsafe Number boundary');return Number(value);}
const small=(value:unknown,max:number)=>{if(typeof value!=='number')refuse('native enum Number');return safeNumber(value,max);};
const hash=(value:unknown)=>{const s=string(value);if(!/^[a-f0-9]{64}$/.test(s))refuse('digest');return s;};
const flag=(value:unknown)=>{if(typeof value!=='boolean')refuse('boolean');return value;};
function bytes(value:unknown,max=16384):Uint8Array{if(typeof value!=='string'||value.length>max||!/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value))refuse('base64');const out=Uint8Array.from(atob(value),c=>c.charCodeAt(0));if(sdk.encodeBase64(out)!==value)refuse('canonical base64');return out;}
function account(value:unknown,maxData=16384):NativeAccount|null{
 if(value===null)return null;fields(value,['address','owner','data','executable','lamports','rentEpoch','context_slot']);
 return Object.freeze({wire:Object.freeze({address:addr(value.address),owner:addr(value.owner),data:bytes(value.data,maxData),executable:flag(value.executable)}),lamports:decimal(value.lamports),rentEpoch:decimal(value.rentEpoch),contextSlot:decimal(value.context_slot)});
}
function accounts(value:unknown,minimum:bigint):AccountSet{fields(value,accountRoles);const entries=accountRoles.map(role=>{const a=account(value[role]);if(a&&a.contextSlot<minimum)refuse('account context regression');return [role,a] as const;});return Object.freeze(Object.fromEntries(entries)) as AccountSet;}
function pins(value:unknown):Pins{
 fields(value,['kind','schema','rpc','genesis','elf_sha256','program','sbf_compiler','fixture_sha256']);
 // This is the existing quote fixture's nested pin object, not the money envelope.
 if(value.kind!=='ready'||value.schema!=='flashpoint.fp003.fixture/v1')refuse('native provenance schema');
 const rpc=string(value.rpc);if(!/^http:\/\/127\.0\.0\.1:[1-9][0-9]{0,4}\/?$/.test(rpc)||Number(new URL(rpc).port)>65535)refuse('literal loopback RPC');
 return Object.freeze({rpc,genesis:addr(value.genesis),program:addr(value.program),elf:hash(value.elf_sha256),binary:hash(value.fixture_sha256),compiler:string(value.sbf_compiler)});
}
function samePins(a:Pins,b:Pins){if(JSON.stringify(a)!==JSON.stringify(b))refuse('pin drift');}
function wallets(value:unknown){if(!Array.isArray(value)||value.length!==3)refuse('three wallets');const out=value.map((row,i)=>{fields(row,['wallet_id','address','token']);if(row.wallet_id!==String(i))refuse('wallet selection');return Object.freeze({id:String(i),address:addr(row.address),token:addr(row.token)});});if(new Set(out.flatMap(w=>[w.address,w.token])).size!==6)refuse('wallet identity collision');return Object.freeze(out);}
function nativeTerms(value:unknown):sdk.NativeTermsInput{
 const schema=sdk.MarketProjectionSchema.pick({market_id:true,question_key:true,terms_hash:true,original_terms:true});
 return Object.freeze(schema.parse(value));
}
function envelope(parse:LoopbackDependencies['parse'],text:string,kind?:string){const row=parse(text);if(!row||typeof row!=='object'||Array.isArray(row))refuse('protocol envelope');const k=(row as Record<string,unknown>).kind;if(typeof k!=='string'||!keys[k])refuse('response kind');fields(row,['schema','kind',...keys[k]!]);if(row.schema!==MONEY_SCHEMA||kind!==undefined&&k!==kind)refuse(k==='refused'?'fixture refused '+string(row.reason):'protocol schema/kind');return row;}
const wire=(set:AccountSet,role:Role):sdk.WireAccount=>{const a=set[role];if(!a||a.wire.executable)refuse('missing/non-executable '+role);return {...a.wire,data:new Uint8Array(a.wire.data)};};
export function economicAccounts(set:AccountSet){return Object.fromEntries(accountRoles.map(role=>{const a=set[role];return [role,a?{address:a.wire.address,owner:a.wire.owner,data:sdk.encodeBase64(a.wire.data),executable:a.wire.executable,lamports:a.lamports.toString(),rentEpoch:a.rentEpoch.toString()}:null];}));}
export async function accountDigest(set:AccountSet){return sdk.hashBytes(new TextEncoder().encode(JSON.stringify(economicAccounts(set))));}

/** Construct with existing direct.ts ports in each realm; there is no second HTTP owner. */
export function createNativeMoneyChain(request:NativeRequest,deps:LoopbackDependencies){
 let initialized:Init|null=null,rpc:LoopbackRpc|null=null;
 const call=async(op:string,input:Request={},kind=op)=>envelope(deps.parse,await request({schema:MONEY_SCHEMA,op,...input}),kind);
 const live=()=>{if(!initialized||!rpc)refuse('money_init required');return {init:initialized,rpc};};
 const simulation:sdk.SimulationTransport=async input=>{
  const {rpc}=live();
  const result=await rpc.simulateTransaction(input.params[0] as Parameters<typeof rpc.simulateTransaction>[0],{...input.params[1],minContextSlot:BigInt(input.params[1].minContextSlot)}).send();
  const inner=result.value.innerInstructions?.map(group=>({index:safeNumber(group.index,255),instructions:group.instructions.map(instruction=>{
   if('programIdIndex' in instruction)return {...instruction,programIdIndex:safeNumber(instruction.programIdIndex,255),accounts:instruction.accounts.map(index=>safeNumber(index,255)),stackHeight:instruction.stackHeight===null?null:safeNumber(instruction.stackHeight,64)};
   if('parsed' in instruction)return {...instruction,stackHeight:instruction.stackHeight===null?null:safeNumber(instruction.stackHeight,64)};
   return {...instruction,accounts:instruction.accounts.map(key=>String(key)),stackHeight:instruction.stackHeight===null?null:safeNumber(instruction.stackHeight,64)};
  })}));
  return {context:{slot:safeNumber(result.context.slot)},value:{err:result.value.err,innerInstructions:inner,accounts:result.value.accounts?.map(a=>a?{owner:a.owner,data:[a.data[0],a.data[1]],executable:a.executable}:null)}};
 };
 const operationRpc:sdk.OperationRpcPort={
  getGenesisHash:async()=>live().rpc.getGenesisHash().send(),
  sendTransaction:async raw=>{const {rpc}=live();return rpc.sendTransaction(sdk.encodeBase64(new Uint8Array(raw)) as Parameters<typeof rpc.sendTransaction>[0],{encoding:'base64',skipPreflight:false,preflightCommitment:'finalized',maxRetries:0n}).send();},
  getSignatureStatus:async value=>{const {rpc}=live();const result=await rpc.getSignatureStatuses([value as Parameters<typeof rpc.getSignatureStatuses>[0][number]],{searchTransactionHistory:true}).send();const status=result.value[0];if(!status||!status.confirmationStatus)return null;return {commitment:status.confirmationStatus,slot:status.slot.toString(),error:status.err===null?null:'native execution failure'};},
  getTransaction:async value=>{const {rpc}=live();return rpc.getTransaction(value as Parameters<typeof rpc.getTransaction>[0],{commitment:'finalized',encoding:'base64',maxSupportedTransactionVersion:0}).send();}
 };
 async function readAccounts(snapshot:Pick<MoneySnapshot,'scenarioId'|'walletId'|'contextSlot'>,minimum=snapshot.contextSlot){
  const row=await call('money_readback',{scenario_id:snapshot.scenarioId,wallet_id:snapshot.walletId,min_context_slot:minimum.toString()},'readback');
  if(row.scenario_id!==snapshot.scenarioId||row.wallet_id!==snapshot.walletId)refuse('readback identity');const slot=decimal(row.context_slot);if(slot<minimum)refuse('readback context');const set=accounts(row.accounts,slot);
  const {rpc,init}=live(),scenario=init.scenarios.find(s=>s.id===snapshot.scenarioId),wallet=init.wallets.find(w=>w.id===snapshot.walletId);if(!scenario||!wallet)refuse('readback selected source');
  const [position,accrual]=await Promise.all([sdk.findPositionPda({market:scenario.market,buyer:wallet.address},{programAddress:init.pins.program}),sdk.findReferralAccrualPda({market:scenario.market,referrer:init.wallets[2]!.address},{programAddress:init.pins.program})]);
  const addresses:Record<Role,Address>={market:scenario.market,position:position[0],buyerToken:wallet.token,vault:scenario.vault,config:init.config,mint:init.mint,referralAccrual:accrual[0],referrerLedger:init.ledger,referralVault:init.referralVault,payer:wallet.address,referralRecipient:init.recipient,activeSlot:scenario.activeSlot};
  const actual=await rpc.getMultipleAccounts(accountRoles.map(role=>addresses[role]),{encoding:'base64',commitment:'finalized',minContextSlot:slot}).send();
  if(actual.context.slot<slot||actual.value.length!==accountRoles.length)refuse('independent finalized context');
  for(let i=0;i<accountRoles.length;i++){const role=accountRoles[i]!,expected=set[role],a=actual.value[i];if(expected===null){if(a!==null)refuse('independent native null differs');continue;}
   const owner=['buyerToken','vault','mint','referralVault','referralRecipient'].includes(role)?sdk.TOKEN_PROGRAM_ADDRESS:role==='payer'?address('11111111111111111111111111111111'):init.pins.program;
   if(!a||expected.wire.address!==addresses[role]||a.owner!==owner||a.owner!==expected.wire.owner||a.executable!==false||expected.wire.executable!==false||a.lamports!==expected.lamports||a.rentEpoch!==expected.rentEpoch||sdk.encodeBase64(expected.wire.data)!==a.data[0]||a.data[1]!=='base64')refuse('independent native bytes/role differ');
  }
  if(!Array.isArray(row.signature_observations))refuse('signature observations');const signatures=row.signature_observations.map(item=>{fields(item,['signature_sha256','context_slot','status']);const digest=hash(item.signature_sha256),context=decimal(item.context_slot);if(item.status===null)return {digest,context,slot:null,finalized:false,error:null};fields(item.status,['slot','finalized','error']);if(item.status.error!==null)refuse('readback execution error');return {digest,context,slot:decimal(item.status.slot),finalized:flag(item.status.finalized),error:null};});
  return {accounts:set,contextSlot:actual.context.slot,signatures};
 }
 async function snapshot(scenarioId:string,walletId:string):Promise<MoneySnapshot>{
  const {init}=live(),scenario=init.scenarios.find(s=>s.id===scenarioId),wallet=init.wallets.find(w=>w.id===walletId);if(!scenario||!wallet)refuse('scenario/wallet selection');
  const row=await call('money_snapshot',{scenario_id:scenarioId,wallet_id:walletId},'snapshot'),p=pins(row.pins);samePins(p,init.pins);
  const operation=string(row.operation_kind);if(operation!=='buy'&&operation!=='settle_position'&&operation!=='claim_referral'||!Array.isArray(row.operationKinds)||row.operationKinds.length!==1||row.operationKinds[0]!==operation)refuse('one operation kind');
  if(row.scenario_id!==scenarioId||row.wallet_id!==walletId||addr(row.buyer)!==wallet.address||addr(row.buyerToken)!==wallet.token||addr(row.feePayer)!==wallet.address||addr(row.rentPayer)!==wallet.address||addr(row.market)!==scenario.market||addr(row.vault)!==scenario.vault||addr(row.mint)!==init.mint||addr(row.config)!==init.config||addr(row.referrerLedger)!==init.ledger||addr(row.referralVault)!==init.referralVault||addr(row.referralRecipient)!==init.recipient||row.rpc!==p.rpc||row.genesis!==p.genesis||row.program!==p.program)refuse('snapshot identity pins');
  const intent=string(row.clientIntentId);if(!/^[0-9a-f]{32}$/.test(intent))refuse('16-byte intent');const contextSlot=decimal(row.minContextSlot);if(contextSlot===0n)refuse('positive finalized context');const set=accounts(row.preState,contextSlot),terms=nativeTerms(row.nativeTerms);if(JSON.stringify(terms)!==JSON.stringify(scenario.terms))refuse('native terms drift');
  const out:MoneySnapshot={scenarioId,walletId,operation,phase:decimal(row.phase),pins:p,mint:init.mint,config:init.config,market:scenario.market,vault:scenario.vault,position:addr(row.position),buyer:wallet.address,buyerToken:wallet.token,feePayer:wallet.address,rentPayer:wallet.address,referrer:row.referrer===null?null:addr(row.referrer),referralAccrual:row.referralAccrual===null?null:addr(row.referralAccrual),ledger:init.ledger,referralVault:init.referralVault,recipient:init.recipient,referralAmount:decimal(row.referralAmount),k:small(row.k,8),outcome:small(row.outcome,7),gross:decimal(row.gross),epoch:safeNumber(decimal(row.expectedEpoch),4294967295),lifecycleSeq:decimal(row.lifecycleSeq),eventSeq:decimal(row.eventSeq),status:small(row.status,3),intent:Uint8Array.from(intent.match(/../g)!,pair=>parseInt(pair,16)),blockhash:blockhash(string(row.blockhash)),lastValidBlockHeight:decimal(row.lastValidBlockHeight),contextSlot,accounts:set,terms,expiresAt:Date.now()+30_000};
  if(out.k!==scenario.k||out.outcome!==scenario.outcomes[Number(walletId)]||out.gross!==100_000_000n||out.referralAmount!==10_000_000n||out.referrer!==(walletId==='2'?null:init.wallets[2]!.address))refuse('frozen corpus economics');return Object.freeze(out);
 }
 async function getChain(s:MoneySnapshot,terms:sdk.ImmutableTerms):Promise<ChainAdmission>{
  const state=await readAccounts(s),m=await sdk.verifyChainTerms(wire(state.accounts,'market'),s.pins.program,terms),height=await live().rpc.getBlockHeight({commitment:'finalized',minContextSlot:state.contextSlot}).send();if(height>s.lastValidBlockHeight)refuse('blockhash expired');
  return Object.freeze({economics:marketEconomics(m),terms,status:m.status,epoch:m.epoch,genesis:s.pins.genesis,contextSlot:state.contextSlot,sourceHealthy:true,expiresAt:Math.min(s.expiresAt,Date.now()+30_000)});
 }
 async function buyContext(s:MoneySnapshot,draft:PurchaseDraft){
  if(s.operation!=='buy'||draft.gross!==s.gross||draft.outcome!==s.outcome||draft.referrer!==s.referrer||draft.toleranceBps!==FIXTURE_TOLERANCE_BPS)refuse('fixed Buy draft');
  const signer=createNoopSigner(s.buyer),program=s.pins.program,authority=(await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]}))[0],setup=[];
  if(!s.accounts.position)setup.push(sdk.getOpenPositionInstruction({payer:signer,market:s.market,authority:s.buyer,position:s.position},{programAddress:program}));
  if(s.referrer&&s.referralAccrual&&!s.accounts.referralAccrual)setup.push(sdk.getOpenReferralAccrualInstruction({payer:signer,market:s.market,referrer:s.referrer,referralAccrual:s.referralAccrual},{programAddress:program}));
  const build=sdk.buildUnsignedBuy({buy:{config:s.config,market:s.market,position:s.position,buyer:signer,buyerToken:s.buyerToken,vault:s.vault,usdcMint:s.mint,eventAuthority:authority,program,outcome:s.outcome,gross:s.gross,minShares:0n,expectedEpoch:s.epoch,clientIntentId:new Uint8Array(s.intent),referrer:s.referrer,referralAccrual:s.referralAccrual??undefined},programAddress:program,setupInstructions:setup,version:s.phase===0n?'legacy':0,blockhash:s.blockhash,lastValidBlockHeight:s.lastValidBlockHeight,feePayer:s.buyer});
  const preState:sdk.BuyPreState={market:wire(s.accounts,'market'),position:s.accounts.position?wire(s.accounts,'position'):null,buyerToken:wire(s.accounts,'buyerToken'),vault:wire(s.accounts,'vault'),config:wire(s.accounts,'config'),mint:wire(s.accounts,'mint'),referralAccrual:s.referrer&&s.accounts.referralAccrual?wire(s.accounts,'referralAccrual'):null};
  return {context:{build,preState,minContextSlot:safeNumber(s.contextSlot),genesis:s.pins.genesis,snapshotFingerprint:await accountDigest(s.accounts),toleranceBps:FIXTURE_TOLERANCE_BPS},transport:simulation,mint:s.mint};
 }
 async function nativeClaim(s:MoneySnapshot,draft:ClaimDraft,selectedWallet:Address):Promise<NativeClaimSnapshot>{
  if(selectedWallet!==s.buyer||draft.kind!==s.operation||draft.kind==='settle_position'&&draft.market!==s.market||draft.kind==='claim_referral'&&(draft.recipient!==s.recipient||draft.amount!==s.referralAmount))refuse('fixed claim selection');
  const state=await readAccounts(s),height=await live().rpc.getBlockHeight({commitment:'finalized',minContextSlot:state.contextSlot}).send();if(height>s.lastValidBlockHeight||Date.now()>=s.expiresAt)refuse('claim lifetime');
  const common={genesis:s.pins.genesis,program:s.pins.program,mint:s.mint,contextSlot:state.contextSlot,blockhash:s.blockhash,lastValidBlockHeight:s.lastValidBlockHeight,blockHeight:height,expiresAt:Math.min(s.expiresAt,Date.now()+30_000),config:wire(state.accounts,'config'),mintAccount:wire(state.accounts,'mint')};
  return draft.kind==='settle_position'?Object.freeze({...common,marketAccount:wire(state.accounts,'market'),position:wire(state.accounts,'position'),destination:wire(state.accounts,'buyerToken'),vault:wire(state.accounts,'vault')}):Object.freeze({...common,ledger:wire(state.accounts,'referrerLedger'),recipient:wire(state.accounts,'referralRecipient'),referralVault:wire(state.accounts,'referralVault')});
 }
 function signer(s:MoneySnapshot):sdk.SignOnlyWallet{return Object.freeze({address:s.buyer,async signTransaction(raw:Uint8Array){const copy=new Uint8Array(raw),tx=getTransactionDecoder().decode(copy),digest=await sdk.hashBytes(tx.messageBytes);const result=await call('sign_only',{scenario_id:s.scenarioId,wallet_id:s.walletId,operation_kind:s.operation,wireBase64:sdk.encodeBase64(copy),message_sha256:digest},'signed');if(result.message_sha256!==digest||decimal(result.signature_length)!==64n)refuse('native signature binding');const signed=sdk.decodeBase64(string(result.wireBase64)),decoded=getTransactionDecoder().decode(signed),sig=decoded.signatures[s.buyer];if(!sig||sig.length!==64||getBase58Decoder().decode(sig)!==result.signature||await sdk.hashBytes(sig)!==hash(result.signature_sha256)||sdk.encodeBase64(decoded.messageBytes)!==sdk.encodeBase64(tx.messageBytes))refuse('returned signature/message');flag(result.cached);return new Uint8Array(signed);}});}
 return Object.freeze({
  simulation,operationRpc,readAccounts,snapshot,buyContext,getChain,nativeClaim,signer,
  debits:(input:NativeDebitRequest)=>deps.debits(live().rpc,input),
  parse:(text:string,kind?:string)=>envelope(deps.parse,text,kind),
  async init(ready:string,initializedText?:string):Promise<Init>{
   const r=envelope(deps.parse,ready,'ready'),p=pins(r.pins);if(r.rpc!==p.rpc||r.genesis!==p.genesis||r.program!==p.program||decimal(r.context_slot)===0n)refuse('ready identity');wallets(r.wallets);account(r.programAccount);account(r.programData,2*1024*1024);account(r.adminAccount);fields(r.census,['context_slot','accounts']);if(!Array.isArray(r.census.accounts)||r.census.accounts.length!==0||decimal(r.census.context_slot)===0n||!string(r.validator_argv).includes('127.0.0.1'))refuse('native startup observations');
   const row=initializedText===undefined?await call('money_init',{},'initialized'):envelope(deps.parse,initializedText,'initialized'),ip=pins(row.pins);samePins(p,ip);if(row.rpc!==p.rpc||row.genesis!==p.genesis||row.program!==p.program)refuse('init pins');const ws=wallets(row.wallets);
   if(!Array.isArray(row.scenarios)||row.scenarios.length!==6)refuse('six scenarios');
   const scenarios=await Promise.all(row.scenarios.map(async value=>{fields(value,['scenario_id','market','vault','activeSlot','k','outcomes','terminal','nativeTerms']);const k=small(value.k,8),id=string(value.scenario_id);if(!Array.isArray(value.outcomes)||value.outcomes.length!==3)refuse('three outcomes');let winner:number|null;if(value.terminal&&typeof value.terminal==='object'&&(value.terminal as Record<string,unknown>).kind==='resolved'){fields(value.terminal,['kind','outcome']);winner=small(value.terminal.outcome,k-1);}else{fields(value.terminal,['kind','reason']);if(value.terminal.kind!=='void'||value.terminal.reason!==2)refuse('VOID reason');winner=null;}const t=nativeTerms(value.nativeTerms);await sdk.verifyNativeTerms(t,{mode:'direct'});return Object.freeze({id,market:addr(value.market),vault:addr(value.vault),activeSlot:addr(value.activeSlot),k,outcomes:Object.freeze(value.outcomes.map(v=>small(v,k-1))),winner,terms:t});}));
   if(new Set(scenarios.map(s=>s.market)).size!==6||new Set(scenarios.map(s=>s.id)).size!==6)refuse('unique markets');
   initialized=Object.freeze({pins:p,mint:addr(row.mint),config:addr(row.config),ledger:addr(row.referrerLedger),referralVault:addr(row.referralVault),recipient:addr(row.referralRecipient),wallets:ws,scenarios:Object.freeze(scenarios)});rpc=deps.rpc(p.rpc);if(await rpc.getGenesisHash().send()!==p.genesis)refuse('actual RPC genesis');return initialized;
  },
  async admin(scenarioId:string,action:'pause'|'resolve'|'void'|'sweep_referral'){const r=await call('admin',{scenario_id:scenarioId,action},'admin');if(r.scenario_id!==scenarioId||r.action!==action)refuse('admin identity');small(r.status,3);decimal(r.lifecycleSeq);decimal(r.eventSeq);},
  async negative(scenarioId:string,walletId:string,name:string,code:bigint){const r=await call('negative',{scenario_id:scenarioId,wallet_id:walletId,name},'negative');if(r.name!==name||r.scenario_id!==scenarioId||r.wallet_id!==walletId||r.evidence_class!=='simulated'||r.classification!=='signed-SBF-simulation-refusal + finalized-account-readback-no-effect'||decimal(r.instruction_index)!==2n||decimal(r.error_code)!==code||decimal(r.after_context_slot)<decimal(r.before_context_slot)||hash(r.before_digest)!==hash(r.after_digest)||r.executed_failure!==false)refuse('actual signed SBF refusal evidence');return Object.freeze({name,code:code.toString(),classification:string(r.classification),messageDigest:hash(r.message_sha256),signatureDigest:hash(r.signature_sha256),accountDigest:hash(r.after_digest)});},
  async counters(){const r=await call('money_counters',{},'counters');if(!Array.isArray(r.fault_ids)||r.fault_ids.some(x=>typeof x!=='string')||new Set(r.fault_ids).size!==r.fault_ids.length)refuse('unique faults');return Object.freeze({...Object.fromEntries(keys.counters!.filter(k=>k!=='fault_ids').map(k=>[k,decimal(r[k]).toString()])),fault_ids:[...r.fault_ids]});}
 });
}
export type NativeMoneyChain=ReturnType<typeof createNativeMoneyChain>;

/** Headless uses only canonical generated instructions, then actual unsigned SBF simulation. */
export async function prepareHeadlessClaim(chain:NativeMoneyChain,s:MoneySnapshot){
 const draft:ClaimDraft=s.operation==='settle_position'?{kind:'settle_position',market:s.market}:{kind:'claim_referral',recipient:s.recipient,amount:s.referralAmount};
 const native=await chain.nativeClaim(s,draft,s.buyer),signer=createNoopSigner(s.buyer),event=(await getProgramDerivedAddress({programAddress:s.pins.program,seeds:[new TextEncoder().encode('__event_authority')]}))[0],common={config:s.config,usdcMint:s.mint,tokenProgram:sdk.TOKEN_PROGRAM_ADDRESS,eventAuthority:event,program:s.pins.program};
 const instruction=draft.kind==='settle_position'?sdk.getSettlePositionInstruction({...common,market:s.market,position:s.position,authority:signer,vault:s.vault,destination:s.buyerToken},{programAddress:s.pins.program}):sdk.getClaimReferralInstruction({...common,referrerLedger:s.ledger,referrer:signer,referralVault:s.referralVault,recipient:draft.recipient,amount:draft.amount},{programAddress:s.pins.program});
 const transaction=compileTransaction(appendTransactionMessageInstructions([instruction],setTransactionMessageLifetimeUsingBlockhash({blockhash:s.blockhash,lastValidBlockHeight:s.lastValidBlockHeight},setTransactionMessageFeePayer(s.buyer,createTransactionMessage({version:0})))));
 const roles:Role[]=draft.kind==='settle_position'?['market','position','buyerToken','vault']:['referrerLedger','referralRecipient','referralVault'];
 const simulated=await chain.simulation({method:'simulateTransaction',params:[sdk.encodeBase64(getTransactionEncoder().encode(transaction)),{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:'finalized',replaceRecentBlockhash:false,minContextSlot:safeNumber(native.contextSlot),accounts:{encoding:'base64',addresses:roles.map(role=>wire(s.accounts,role).address)}}]});
 if(simulated.value.err!==null||simulated.context.slot<safeNumber(native.contextSlot)||simulated.value.accounts?.length!==roles.length)refuse('headless unsigned claim simulation');
 const fingerprint=await sdk.hashBytes(new TextEncoder().encode(JSON.stringify({message:sdk.encodeBase64(transaction.messageBytes),pre:economicAccounts(s.accounts),post:simulated.value.accounts,pins:s.pins})));
 const prepared=await sdk.prepareOperation({transaction,reviewedMessageBytes:transaction.messageBytes,payer:s.buyer,genesisHash:s.pins.genesis,reviewFingerprint:fingerprint,requiredSigners:[s.buyer],programAddress:s.pins.program,blockhash:s.blockhash,lastValidBlockHeight:s.lastValidBlockHeight});
 const debit=await chain.debits({messageBase64:prepared.messageBase64,messageSha256:prepared.messageSha256,payer:s.buyer,genesis:s.pins.genesis,minContextSlot:BigInt(simulated.context.slot),rentAccounts:[]});if(debit.fee.value===null||debit.accounts.payerLamports===null||debit.accounts.payerLamports<debit.fee.value)refuse('headless mandatory debit');
 return {prepared,simulation:simulated};
}

/** Test oracle only: independent finalized account checks never enter runtime quote/payout. */
export function decodeEconomic(set:AccountSet){
 const market=sdk.decodeCanonical(sdk.getMarketCodec(),wire(set,'market').data),position=set.position?sdk.decodeCanonical(sdk.getPositionCodec(),wire(set,'position').data):null;
 const token=(role:Role)=>sdk.decodeCanonical(sdk.getTokenCodec(),wire(set,role).data),ledger=sdk.decodeCanonical(sdk.getReferrerLedgerCodec(),wire(set,'referrerLedger').data);
 return {market,position,buyer:token('buyerToken'),vault:token('vault'),ledger,referralVault:token('referralVault'),recipient:token('referralRecipient'),accrual:set.referralAccrual?sdk.decodeCanonical(sdk.getReferralAccrualCodec(),wire(set,'referralAccrual').data):null};
}
