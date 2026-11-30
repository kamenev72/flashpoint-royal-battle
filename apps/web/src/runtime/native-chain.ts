/** Production lifecycle money ports. Native bytes and existing SDK owners decide admission. */
import {address,blockhash,createNoopSigner,getAddressEncoder,getProgramDerivedAddress,getCompiledTransactionMessageDecoder,getCompiledTransactionMessageEncoder,getU32Decoder,getU64Decoder,type Address,type Instruction} from '@solana/kit';
import {
 admitLocalRehearsalAccounts,requireLocalRehearsalAccounts,admitLocalRehearsalQuoteAccounts,requireLocalRehearsalQuoteAccounts,requireLifecycleProfile,admitDevnetAccounts,requireDevnetAccounts,admitDevnetQuoteAccounts,requireDevnetQuoteAccounts,requireDevnetProfile,
 createLoopbackRpc,createDevnetRpc,getMandatoryDebits as nativeDebits,decodeAccountBase64,decodeBase64,encodeBase64,hashBytes,admitDevnetProfile,snapshotDemoLifecycleBinding,snapshotDemoLifecyclePreparation,
 findAssociatedTokenPda,findPositionPda,findVaultPda,findReferralAccrualPda,findReferrerLedgerPda,findClaimCursorPda,
 getConfigDecoder,getMarketDecoder,getOpenPositionInstruction,getOpenReferralAccrualInstruction,
 buildUnsignedBuy,tokenAccount,TOKEN_PROGRAM_ADDRESS,verifyChainTerms,tolerance,
 type AdmittedLocalRehearsalAccounts,type AdmittedDevnetAccounts,type AdmittedDevnetQuoteAccounts,type DevnetProfile,type LifecycleProfile,type LoopbackRpcOptions,
 type DevnetAccount,type ImmutableTerms,type DemoSourceObservation,type ReadonlyDeep,type PublicUserPreparation,
 type OperationRpcPort,type SignOnlyWallet,type SimulationTransport,type SimulationInnerInstruction,
} from '@flashpoint/client';
import {admitChainMarket,admissionReason,type ChainAdmission} from '../markets/market-model';
import {captureDraft} from '../claims/claim-admission';
import type {ClaimPorts,NativeClaimSnapshot} from '../claims/claim-runtime';
import type {PurchasePorts} from '../purchases/purchase-runtime';
import {stable,u64} from '../purchases/purchase-admission';
import {demoLifecycleRentFootprint,type DemoLifecycleDebitPort,type DemoLifecycleReadinessPort} from '../demo/lifecycle-controller';

// The configured DemoApi reader captures this basis from its SAME admitted run.
// This internal read result is provenance DATA, never a caller-issued native capability.
type UserPreparationRead=Readonly<{preparation:ReadonlyDeep<PublicUserPreparation>;runContextSlot:bigint}>;
type BuyQuoteBundleRead=UserPreparationRead&Readonly<{source:ReadonlyDeep<DemoSourceObservation>}>;
export type NativeChainInput=Readonly<{
 profile:LifecycleProfile;
 rpcOptions?:LoopbackRpcOptions;
 getWallet:()=>SignOnlyWallet|null;
 getVersion:()=> 'legacy'|0|null;
 readFreshSource:(terms:ImmutableTerms)=>Promise<ReadonlyDeep<DemoSourceObservation>>;
 readUserPreparation?:(selection:Readonly<{kind:'buy';wallet:Address;terms:ImmutableTerms;draft:{gross:bigint;outcome:number;toleranceBps:number;referrer:Address|null}}|{kind:'claim';wallet:Address;market:Address}>)=>Promise<UserPreparationRead>;
 readBuyQuoteBundle?:(selection:Readonly<{wallet:Address;terms:ImmutableTerms;draft:{gross:bigint;outcome:number;toleranceBps:number;referrer:Address|null}}>)=>Promise<BuyQuoteBundleRead>;
 tokenAccountHint?:Address;
 onProfileUnavailable?:()=>void;
}>;
export type NativeChain=Readonly<{
 operationRpc:OperationRpcPort;
 chainReads:Pick<OperationRpcPort,'getGenesisHash'|'getSignatureStatus'|'getTransaction'>&Readonly<{getLifecycleReadiness:DemoLifecycleReadinessPort}>;
 simulation:SimulationTransport;
 getChain:PurchasePorts['getChain'];
 quoteContext:PurchasePorts['quoteContext'];
 getNativeState:ClaimPorts['getNativeState'];
 getMandatoryDebits:PurchasePorts['getMandatoryDebits'];
 getLifecycleMandatoryDebits:DemoLifecycleDebitPort;
 admitProfile:(minimum?:bigint)=>Promise<AdmittedLocalRehearsalAccounts|AdmittedDevnetAccounts>;
}>;
const CLOCK=address('SysvarC1ock11111111111111111111111111111111');
const SYSVAR=address('Sysvar1111111111111111111111111111111111111');
const LOADER=address('BPFLoaderUpgradeab1e11111111111111111111111');
const STATUS=['OPEN','PAUSED','RESOLVED','VOID'] as const;
const reject=(reason:string):never=>{throw Error('Native chain unavailable: '+reason);};
function safeNumber(value:unknown,max=Number.MAX_SAFE_INTEGER):number{
 if(typeof value!=='bigint'&&typeof value!=='number'||typeof value==='number'&&!Number.isSafeInteger(value)||value<0||BigInt(value)>BigInt(max))return reject('unsafe native number boundary');
 return Number(value);
}
function decimal(value:unknown):bigint{
 if(typeof value!=='string'||!/^(0|[1-9][0-9]{0,19})$/.test(value))return reject('canonical native decimal');
 const result=BigInt(value);u64(result);return result;
}
function dataFields(value:unknown,required:readonly string[],optional:readonly string[]=[]):Record<string,unknown>{
 if(!value||typeof value!=='object'||Array.isArray(value)||Object.getPrototypeOf(value)!==Object.prototype)return reject('closed input');
 const entries=Object.getOwnPropertyDescriptors(value),keys=Reflect.ownKeys(value);
 if(keys.some(k=>typeof k!=='string'||![...required,...optional].includes(k))||required.some(k=>!Object.hasOwn(entries,k))||Object.values(entries).some(v=>!v.enumerable||!('value' in v)))return reject('closed input');
 return Object.fromEntries(Object.entries(entries).map(([k,v])=>[k,v.value]));
}
// This is transport decoding only. SDK private account admission owns program and money pins.
function account(key:Address,value:unknown):DevnetAccount{
 if(!value||typeof value!=='object')return reject('missing native account');
 const row=value as {owner?:unknown;executable?:unknown;lamports?:unknown;rentEpoch?:unknown;space?:unknown;data?:unknown};
 if(typeof row.owner!=='string'||typeof row.executable!=='boolean'||!Array.isArray(row.data)||row.data.length!==2||row.data[1]!=='base64'||typeof row.data[0]!=='string')return reject('native account wire');
 u64(row.lamports);u64(row.rentEpoch);
 const bytes=decodeAccountBase64(row.data[0]);if(bytes.length>1_048_576||encodeBase64(bytes)!==row.data[0])return reject('canonical bounded native bytes');
 if(row.space!==undefined&&(typeof row.space!=='bigint'||row.space!==BigInt(bytes.length)))return reject('native account length');
 return {address:key,owner:address(row.owner),data:new Uint8Array(bytes),executable:row.executable,lamports:row.lamports,space:bytes.length};
}
function captureTerms(terms:ImmutableTerms):ImmutableTerms{
 const captured=structuredClone(terms);
 if(!/^[a-f0-9]{64}$/.test(captured.marketId)||!/^[a-f0-9]{64}$/.test(captured.termsHash))return reject('selected terms identity');
 return Object.freeze({...captured,outcomes:Object.freeze(captured.outcomes.map(o=>Object.freeze({...o})))});
}
const hexBytes=(value:string)=>Uint8Array.from(value.match(/../g)!,v=>Number.parseInt(v,16));

export function createNativeChain(input:NativeChainInput):NativeChain{
 const fields=dataFields(input,['profile','getWallet','getVersion','readFreshSource'],['rpcOptions','tokenAccountHint','onProfileUnavailable','readUserPreparation','readBuyQuoteBundle']);
 const profile=requireLifecycleProfile(fields.profile),getWallet=fields.getWallet as NativeChainInput['getWallet'],getVersion=fields.getVersion as NativeChainInput['getVersion'],readFreshSource=fields.readFreshSource as NativeChainInput['readFreshSource'];
 const preparationCallback=fields.readUserPreparation as NativeChainInput['readUserPreparation'];
 if(preparationCallback!==undefined&&typeof preparationCallback!=='function')return reject('public preparation callback');
 const bundleCallback=fields.readBuyQuoteBundle as NativeChainInput['readBuyQuoteBundle'];
 if(bundleCallback!==undefined&&typeof bundleCallback!=='function')return reject('public buy bundle callback');
 // Root-staged local preparations never route a devnet browser operation.
 const readUserPreparation=profile.mode==='local-rehearsal'?preparationCallback:undefined;
 const readBuyQuoteBundle=profile.mode==='local-rehearsal'?bundleCallback:undefined;
 if(typeof getWallet!=='function'||typeof getVersion!=='function'||typeof readFreshSource!=='function')return reject('native callbacks');
 const onProfileUnavailable=fields.onProfileUnavailable as NativeChainInput['onProfileUnavailable'];
 if(onProfileUnavailable!==undefined&&typeof onProfileUnavailable!=='function')return reject('native callbacks');
 // Revocation follows error origin: an unreceived reply rejects only this read; a received reply that fails admission revokes.
 async function profileRead<S,T>(send:()=>Promise<S>,admit:(observed:S)=>T|Promise<T>):Promise<T>{
  const observed=await send();
  try{return await admit(observed);}catch(error){try{onProfileUnavailable?.();}catch{/* Notification never replaces native refusal. */}throw error;}
 }
 const options=fields.rpcOptions===undefined?{}:dataFields(fields.rpcOptions,[],['fetch','timeoutMs']);
 const rpc=profile.mode==='devnet'?createDevnetRpc(profile,options as LoopbackRpcOptions):createLoopbackRpc(profile.rpcUrl,options as LoopbackRpcOptions),program=address(profile.programAddress),configKey=address(profile.configAddress),mintKey=address(profile.mintAddress),referralVaultKey=address(profile.referralVault);
 const tokenHint=fields.tokenAccountHint===undefined?null:address(fields.tokenAccountHint as string);
 const genesis=()=>profileRead(()=>rpc.getGenesisHash().send(),observed=>{if(observed!==profile.expectedGenesisHash)return reject('genesis drift');return observed;});
 const programData=getProgramDerivedAddress({programAddress:LOADER,seeds:[getAddressEncoder().encode(program)]}).then(([key])=>key);
 let contextFloor=0n,quoteContextFloor=0n;
 const usedBuyIntents=new Set<string>();
 function confirmedProof(proof:unknown,minimum:number,config?:DevnetAccount,mint?:DevnetAccount){
  return profile.mode==='devnet'?requireDevnetQuoteAccounts(proof,profile,minimum,config,mint):requireLocalRehearsalQuoteAccounts(proof,profile,minimum,config,mint);
 }
 function finalizedProof(proof:unknown,minimum:number,config?:DevnetAccount,mint?:DevnetAccount){
  return profile.mode==='devnet'?requireDevnetAccounts(proof,profile,minimum,config,mint):requireLocalRehearsalAccounts(proof,profile,minimum,config,mint);
 }

 async function joint(extras:readonly Address[]=[],minimum=0n,commitment:'confirmed'|'finalized'='finalized'){
  u64(minimum);const previousFloor=commitment==='confirmed'?quoteContextFloor:contextFloor,floor=minimum>previousFloor?minimum:previousFloor,before=await genesis(),pd=await programData;
  const baseKeys=[program,pd,configKey,mintKey,referralVaultKey,CLOCK],keys=[...baseKeys,...extras];
  if(new Set(keys).size!==keys.length)return reject('duplicate joint account roles');
  const base=await profileRead(()=>rpc.getMultipleAccounts(keys,{encoding:'base64',commitment,minContextSlot:floor}).send(),async result=>{
   u64(result.context.slot);if(result.context.slot===0n||result.context.slot<floor||result.value.length!==keys.length)return reject('joint bank context');
   const rows=new Map(baseKeys.map((key,index)=>[key,result.value[index]===null?null:account(key,result.value[index])]));
   const required=(key:Address)=>rows.get(key)??reject('missing joint account'),slot=safeNumber(result.context.slot);
   const pdRow=required(pd);if(pdRow.data.length<45)return reject('ProgramData bytes');
   const observation={contextSlot:slot,genesisHash:before,abiSha256:profile.abiSha256,deploymentSlot:new DataView(pdRow.data.buffer,pdRow.data.byteOffset,pdRow.data.byteLength).getBigUint64(4,true),program:required(program),programData:pdRow,config:required(configKey),mint:required(mintKey),referralVault:required(referralVaultKey)};
   const proof=profile.mode==='devnet'
    ?commitment==='confirmed'?await admitDevnetQuoteAccounts(profile,{...observation,commitment:'confirmed'}):await admitDevnetAccounts(profile,{...observation,commitment:'finalized'})
    :commitment==='confirmed'?await admitLocalRehearsalQuoteAccounts(profile,{...observation,commitment:'confirmed'}):await admitLocalRehearsalAccounts(profile,{...observation,commitment:'finalized'});
   if(commitment==='confirmed')confirmedProof(proof,safeNumber(floor),required(configKey),required(mintKey));else finalizedProof(proof,safeNumber(floor),required(configKey),required(mintKey));
   const clock=required(CLOCK);
   if(clock.owner!==SYSVAR||clock.executable||clock.lamports<=0n||clock.data.length!==40)return reject('native Clock account');
   const view=new DataView(clock.data.buffer,clock.data.byteOffset,clock.data.byteLength),clockSlot=view.getBigUint64(0,true),unix=view.getBigInt64(32,true);
   if(clockSlot!==result.context.slot||unix<0n)return reject('same-bank native Clock');
   return {result,rows,required,proof,clockUnixMs:unix*1000n,config:getConfigDecoder().decode(required(configKey).data)};
  });
  if(await genesis()!==before)return reject('joint genesis changed');
  // Feature accounts share the bank but cannot revoke a valid base profile.
  extras.forEach((key,index)=>{const value=base.result.value[baseKeys.length+index];base.rows.set(key,value===null?null:account(key,value));});
  if(commitment==='confirmed')quoteContextFloor=base.result.context.slot;else contextFloor=base.result.context.slot;
  return {...base,contextSlot:base.result.context.slot};
 }
 type Bank=Awaited<ReturnType<typeof joint>>;
 function admittedSource(terms:ImmutableTerms,input:ReadonlyDeep<DemoSourceObservation>){
  // The configured DemoApi callback owns closed wire/run/profile/source admission.
  const observed=structuredClone(input);
  if(observed.schema_version!==1||observed.mode!==profile.mode||observed.label!=='reconstruction'||observed.genesis!==profile.expectedGenesisHash||observed.program!==program||observed.rpc_endpoint!==profile.rpcUrl||observed.market_id!==terms.marketId||observed.terms_hash!==terms.termsHash||observed.source_id!=='7'||observed.quote_commitment!=='confirmed'||typeof observed.purchase_source_eligible!=='boolean'||typeof observed.source_healthy!=='boolean')return reject('selected native source pins');
  for(const digest of [observed.profile_digest,observed.source_digest,observed.projection_digest])if(!/^[a-f0-9]{64}$/.test(digest))return reject('source identity digest');
  const floor=decimal(observed.context_slot);if(floor===0n)return reject('positive source context');
  return {observed,floor};
 }
 async function source(terms:ImmutableTerms){return admittedSource(terms,await readFreshSource(terms));}
 async function marketKey(terms:ImmutableTerms){return (await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),hexBytes(terms.marketId)]}))[0];}
 async function bindMarket(bank:Bank,terms:ImmutableTerms,selected:Awaited<ReturnType<typeof source>>,key:Address){
  const market=await verifyChainTerms(bank.required(key),program,terms),row=selected.observed;
  if(market.sourceId!==7||market.fixtureId!==decimal(row.fixture_id)||market.epoch!==safeNumber(decimal(row.market_epoch),4294967295)||STATUS[market.status]!==row.market_status||market.admissionDeadlineSlot!==decimal(row.admission_deadline_slot)||bank.config.seq!==decimal(row.config_seq)||decimal(row.source_anchor_unix_ms)>bank.clockUnixMs||decimal(row.native_unix_ms)>bank.clockUnixMs)return reject('source and native bank changed');
  if(row.purchase_source_eligible&&(row.source_healthy!==true||row.planner_reason!=='ready'||market.status!==0))return reject('inconsistent source eligibility');
  return market;
 }
 const getChain:PurchasePorts['getChain']=async inputTerms=>{
  const terms=captureTerms(inputTerms),selected=await source(terms),key=await marketKey(terms),bank=await joint([key],selected.floor,'confirmed');
  await bindMarket(bank,terms,selected,key);
  return admitChainMarket({account:bank.required(key),program,terms,genesis:profile.expectedGenesisHash,contextSlot:bank.contextSlot,sourceHealthy:selected.observed.purchase_source_eligible,expiresAt:Date.now()+30_000});
 };
 async function selectedToken(wallet:Address){return tokenHint??(await findAssociatedTokenPda({mint:mintKey,owner:wallet,tokenProgram:TOKEN_PROGRAM_ADDRESS}))[0];}
 async function lifetime(minimum:bigint,commitment:'confirmed'|'finalized'='finalized',prepared?:ReadonlyDeep<PublicUserPreparation>){
  const before=await genesis();
  if(prepared){
   const height=await rpc.getBlockHeight({commitment,minContextSlot:minimum}).send(),valid=await rpc.isBlockhashValid(blockhash(prepared.blockhash),{commitment,minContextSlot:minimum}).send();
   u64(height);u64(valid.context.slot);const lastValidBlockHeight=decimal(prepared.last_valid_block_height);
   if(valid.context.slot<minimum||valid.value!==true||height>lastValidBlockHeight||await genesis()!==before)return reject('prepared transaction lifetime');
   return {blockhash:blockhash(prepared.blockhash),lastValidBlockHeight,blockHeight:height};
  }
  const [latest,height]=await Promise.all([rpc.getLatestBlockhash({commitment,minContextSlot:minimum}).send(),rpc.getBlockHeight({commitment,minContextSlot:minimum}).send()]);
  u64(latest.context.slot);u64(latest.value.lastValidBlockHeight);u64(height);
  if(latest.context.slot<minimum||height>latest.value.lastValidBlockHeight||await genesis()!==before)return reject('native transaction lifetime');
  return {blockhash:blockhash(latest.value.blockhash),lastValidBlockHeight:latest.value.lastValidBlockHeight,blockHeight:height};
 }
 function capturePreparation(raw:UserPreparationRead):UserPreparationRead{
  const read=dataFields(raw,['preparation','runContextSlot']),basis=read.runContextSlot;u64(basis);
  const value=dataFields(read.preparation,['schema','id','kind','run_id','market_id','market_pda','wallet','program','genesis','profile_digest','source_digest','terms_hash','market_epoch','config_seq','minimum_context_slot','blockhash','last_valid_block_height','intent_id','version','gross_micro','outcome','tolerance_bps','referrer']),minimum=decimal(value.minimum_context_slot);
  // Original and run are one provenance pair. A later quote bank is independently admitted.
  if(basis===0n||minimum===0n||minimum<basis)return reject('public preparation context');
  return Object.freeze({preparation:Object.freeze(value) as unknown as ReadonlyDeep<PublicUserPreparation>,runContextSlot:basis});
 }
 function preparation(read:UserPreparationRead,kind:'buy'|'claim',wallet:Address,market:Address,marketId:string,termsHash:string){
  const value=read.preparation;
  if(value.schema!=='fp005.public-user-preparation/v1'||value.kind!==kind||value.wallet!==wallet||value.market_pda!==market||value.market_id!==marketId||value.terms_hash!==termsHash||value.program!==program||value.genesis!==profile.expectedGenesisHash||value.version!=='legacy')return reject('public preparation identity');
  for(const digest of [value.id,value.market_id,value.terms_hash,value.profile_digest,value.source_digest])if(typeof digest!=='string'||!/^[0-9a-f]{64}$/.test(digest))return reject('public preparation digest');
  if(typeof value.intent_id!=='string'||!/^[0-9a-f]{32}$/.test(value.intent_id)||decimal(value.run_id)===0n)return reject('public preparation context');
  decimal(value.market_epoch);decimal(value.config_seq);decimal(value.last_valid_block_height);blockhash(value.blockhash);
  return value;
 }
 function preparationFresh(prepared:ReadonlyDeep<PublicUserPreparation>,slot:bigint){
  const original=decimal(prepared.minimum_context_slot);
  // API checks the SAME bound at GET; admission remains fresh at the later native bank too.
  if(slot<original||slot-original>20n)return reject('public preparation slot age');
 }
 const quoteContext:PurchasePorts['quoteContext']=async(inputDraft,inputChain)=>{
  const draft=dataFields(inputDraft,['outcome','gross','toleranceBps','referrer']),chain=structuredClone(inputChain),terms=captureTerms(chain.terms),wallet=getWallet(),version=getVersion();
  if(!wallet||typeof wallet.signTransaction!=='function'||version!==0&&version!=='legacy')return reject('sign-only wallet and message version');
  const payer=address(wallet.address),gross=draft.gross;u64(gross);
  if(gross===0n||typeof draft.outcome!=='number'||!Number.isInteger(draft.outcome)||!terms.outcomes.some(o=>o.index===draft.outcome)||typeof draft.toleranceBps!=='number')return reject('purchase draft');
  const bps=tolerance(draft.toleranceBps),referrer=draft.referrer===null?null:address(draft.referrer as string);
  if(referrer===payer||admissionReason(chain)!==null||chain.genesis!==profile.expectedGenesisHash)return reject('purchase admission');
  u64(chain.contextSlot);
  const buySelection={wallet:payer,terms,draft:{gross,outcome:draft.outcome,toleranceBps:bps,referrer}};
  const bundle=readBuyQuoteBundle?dataFields(await readBuyQuoteBundle(buySelection),['source','preparation','runContextSlot']):undefined;
  const selected=bundle?admittedSource(terms,bundle.source as ReadonlyDeep<DemoSourceObservation>):await source(terms),market=await marketKey(terms),[position,vault,token,referral,eventAuthority]=await Promise.all([findPositionPda({market,buyer:payer},{programAddress:program}),findVaultPda({market},{programAddress:program}),selectedToken(payer),referrer?findReferralAccrualPda({market,referrer},{programAddress:program}):Promise.resolve(null),getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('__event_authority')]})]);
  let minimum=selected.floor>chain.contextSlot?selected.floor:chain.contextSlot;
  const preparedRead=bundle?capturePreparation({preparation:bundle.preparation as ReadonlyDeep<PublicUserPreparation>,runContextSlot:bundle.runContextSlot as bigint}):readUserPreparation?capturePreparation(await readUserPreparation({kind:'buy',...buySelection})):undefined;
  const prepared=preparedRead?preparation(preparedRead,'buy',payer,market,terms.marketId,terms.termsHash):undefined;
  if(prepared){
   if(version!=='legacy'||prepared.run_id!==selected.observed.run_id||prepared.profile_digest!==selected.observed.profile_digest||prepared.source_digest!==selected.observed.source_digest||prepared.gross_micro!==gross.toString()||prepared.outcome!==draft.outcome.toString()||prepared.tolerance_bps!==bps.toString()||prepared.referrer!==referrer)return reject('public preparation purchase parameters');
   const originalMinimum=decimal(prepared.minimum_context_slot);
   if(originalMinimum>minimum)minimum=originalMinimum;
   if(usedBuyIntents.has(prepared.intent_id)||usedBuyIntents.size>=10000)return reject('replayed preparation intent');
   usedBuyIntents.add(prepared.intent_id);
  }
  const bank=await joint([market,position[0],vault[0],token,...(referral?[referral[0]]:[])],minimum,'confirmed');
  if(prepared)preparationFresh(prepared,bank.contextSlot);
  const native=await bindMarket(bank,terms,selected,market);
  if(prepared&&(decimal(prepared.market_epoch)!==BigInt(native.epoch)||decimal(prepared.config_seq)!==bank.config.seq))return reject('public preparation native epoch or config');
  const admitted=await admitChainMarket({account:bank.required(market),program,terms,genesis:profile.expectedGenesisHash,contextSlot:bank.contextSlot,sourceHealthy:selected.observed.purchase_source_eligible,expiresAt:Date.now()+30_000});
  if(admissionReason(admitted)!==null||native.epoch!==chain.epoch)return reject('purchase source or epoch changed');
  tokenAccount(bank.required(token),token,mintKey,payer);tokenAccount(bank.required(vault[0]),vault[0],mintKey,market);
  const preState={market:bank.required(market),position:bank.rows.get(position[0])??null,buyerToken:bank.required(token),vault:bank.required(vault[0]),config:bank.required(configKey),mint:bank.required(mintKey),referralAccrual:referral?bank.rows.get(referral[0])??null:null};
  const quoteProof=confirmedProof(bank.proof,safeNumber(minimum),preState.config,preState.mint);
  const setup:Instruction[]=[],signer=createNoopSigner(payer);
  if(preState.position===null)setup.push(getOpenPositionInstruction({payer:signer,market,authority:payer,position:position[0]},{programAddress:program}));
  if(referral&&!preState.referralAccrual)setup.push(getOpenReferralAccrualInstruction({payer:signer,market,referrer:referrer!,referralAccrual:referral[0]},{programAddress:program}));
  const live=await lifetime(bank.contextSlot,'confirmed',prepared),intent=prepared?hexBytes(prepared.intent_id):crypto.getRandomValues(new Uint8Array(16));
  if(getWallet()!==wallet||wallet.address!==payer||getVersion()!==version)return reject('wallet or version changed');
  const build=buildUnsignedBuy({buy:{config:configKey,market,position:position[0],buyer:signer,buyerToken:token,vault:vault[0],usdcMint:mintKey,eventAuthority:eventAuthority[0],program,outcome:draft.outcome,gross,minShares:0n,expectedEpoch:native.epoch,clientIntentId:intent,referrer,referralAccrual:referral?.[0]},programAddress:program,setupInstructions:setup,version,blockhash:live.blockhash,lastValidBlockHeight:live.lastValidBlockHeight,feePayer:payer});
  const snapshotFingerprint=await hashBytes(new TextEncoder().encode(stable({profile:profile.canonicalIdentity,proof:bank.proof.accountFingerprint,source:selected.observed,accounts:Object.values(preState).map(row=>row?{address:row.address,owner:row.owner,executable:row.executable,data:encodeBase64(new Uint8Array(row.data))}:null)})));
  if(getWallet()!==wallet||wallet.address!==payer||getVersion()!==version)return reject('wallet or version changed');
  return {context:{build,preState,minContextSlot:safeNumber(bank.contextSlot),genesis:profile.expectedGenesisHash,snapshotFingerprint,toleranceBps:bps,quoteCommitment:'confirmed',...(profile.mode==='devnet'?{devnetProfile:profile,devnetAdmission:requireDevnetQuoteAccounts(quoteProof,profile,safeNumber(bank.contextSlot),preState.config,preState.mint)}:{localRehearsalProfile:profile,localRehearsalQuoteAdmission:requireLocalRehearsalQuoteAccounts(quoteProof,profile,safeNumber(bank.contextSlot),preState.config,preState.mint)})},transport:simulation,mint:mintKey};
 };
 const getNativeState:ClaimPorts['getNativeState']=async(inputDraft,selectedWallet,purpose)=>{
  const draft=captureDraft(inputDraft),payer=address(selectedWallet),wallet=getWallet();
  if(!wallet||wallet.address!==payer||typeof wallet.signTransaction!=='function')return reject('selected claim wallet');
  let extras:Address[],keys:{kind:'settle_position';market:Address;position:Address;vault:Address;destination:Address;cursor:Address}|{kind:'claim_referral';ledger:Address;recipient:Address};
  if(draft.kind==='settle_position'){
   const [position,vault,destination]=await Promise.all([findPositionPda({market:draft.market,buyer:payer},{programAddress:program}),findVaultPda({market:draft.market},{programAddress:program}),selectedToken(payer)]);
   // FP-064: the position's claim cursor (absent unless a rule-1 claim is under way) is read in the same bank.
   const [cursor]=await findClaimCursorPda({position:position[0]},{programAddress:program});
   keys={kind:'settle_position',market:draft.market,position:position[0],vault:vault[0],destination,cursor};extras=[draft.market,position[0],vault[0],destination,cursor];
  }else{
   const [ledger]=await findReferrerLedgerPda({referrer:payer},{programAddress:program});keys={kind:'claim_referral',ledger,recipient:draft.recipient};extras=[ledger,draft.recipient];
  }
const commitment=purpose==='operation'?'confirmed':'finalized';
  let minimum=0n,prepared:ReadonlyDeep<PublicUserPreparation>|undefined,preparedRead:UserPreparationRead|undefined;
  if(purpose==='operation'&&keys.kind==='settle_position'&&readUserPreparation){
   preparedRead=capturePreparation(await readUserPreparation({kind:'claim',wallet:payer,market:keys.market}));
   prepared=preparedRead.preparation;minimum=decimal(prepared.minimum_context_slot);
  }
  const bank=await joint(extras,minimum,commitment);
  if(prepared&&keys.kind==='settle_position'){
   const native=getMarketDecoder().decode(bank.required(keys.market).data),marketId=Array.from(native.marketId,b=>b.toString(16).padStart(2,'0')).join(''),termsHash=Array.from(native.termsHash,b=>b.toString(16).padStart(2,'0')).join('');
   prepared=preparation(preparedRead!,'claim',payer,keys.market,marketId,termsHash);
   preparationFresh(prepared,bank.contextSlot);
   if(getVersion()!=='legacy'||prepared.gross_micro!==null||prepared.outcome!==null||prepared.tolerance_bps!==null||prepared.referrer!==null||decimal(prepared.market_epoch)!==BigInt(native.epoch)||decimal(prepared.config_seq)!==bank.config.seq)return reject('public preparation claim parameters');
  }
  const live=await lifetime(bank.contextSlot,commitment,prepared);
  if(getWallet()!==wallet||wallet.address!==payer)return reject('claim wallet changed');
  // ClaimRuntime captures a closed WireAccount shape; native transport metadata stays here.
  const wire=(key:Address)=>{const row=bank.required(key);return {address:row.address,owner:row.owner,data:new Uint8Array(row.data),executable:row.executable};};
  const common={genesis:profile.expectedGenesisHash,program,mint:mintKey,contextSlot:bank.contextSlot,...live,expiresAt:Date.now()+30_000,config:wire(configKey),mintAccount:wire(mintKey),...(purpose==='operation'?{quoteCommitment:'confirmed' as const,quoteProfile:profile,quoteAdmission:confirmedProof(bank.proof,safeNumber(bank.contextSlot),bank.required(configKey),bank.required(mintKey))}:{})};
  if(keys.kind==='settle_position'){
   tokenAccount(bank.required(keys.destination),keys.destination,mintKey,payer);
   const cursor=bank.rows.get(keys.cursor)??null;
   return {...common,marketAccount:wire(keys.market),position:wire(keys.position),destination:wire(keys.destination),vault:wire(keys.vault),claimCursor:cursor&&{address:cursor.address,owner:cursor.owner,data:new Uint8Array(cursor.data),executable:cursor.executable},clockUnix:bank.clockUnixMs/1000n} satisfies NativeClaimSnapshot;
  }
  return {...common,ledger:wire(keys.ledger),recipient:wire(keys.recipient),referralVault:wire(referralVaultKey)} satisfies NativeClaimSnapshot;
 };
 const simulation:SimulationTransport=async request=>{
  const before=await genesis(),result=await rpc.simulateTransaction(request.params[0] as Parameters<typeof rpc.simulateTransaction>[0],{...request.params[1],minContextSlot:BigInt(request.params[1].minContextSlot)}).send();
  if(await genesis()!==before)return reject('simulation genesis changed');
  const inner=result.value.innerInstructions?.map(group=>({index:safeNumber(group.index,255),instructions:group.instructions.map(instruction=>{
   const stackHeight=instruction.stackHeight===null?null:safeNumber(instruction.stackHeight,64);
   if('programIdIndex' in instruction)return {...instruction,programIdIndex:safeNumber(instruction.programIdIndex,255),accounts:instruction.accounts.map(index=>safeNumber(index,255)),stackHeight} as SimulationInnerInstruction;
   if('parsed' in instruction)return {...instruction,stackHeight} as SimulationInnerInstruction;
   return {...instruction,accounts:instruction.accounts.map(String),stackHeight} as SimulationInnerInstruction;
  })}));
  return {context:{slot:safeNumber(result.context.slot)},value:{err:result.value.err,innerInstructions:inner,accounts:result.value.accounts?.map(a=>a?{owner:a.owner,data:[a.data[0],a.data[1]],executable:a.executable}:null)}};
 };
 const operationRpc:OperationRpcPort=Object.freeze({
  ...(profile.mode==='devnet'?{configuredProfile:profile}:{}),
  getGenesisHash:genesis,
  sendTransaction:async(wire:Uint8Array)=>{const captured=new Uint8Array(wire);await genesis();return rpc.sendTransaction(encodeBase64(captured) as Parameters<typeof rpc.sendTransaction>[0],{encoding:'base64',skipPreflight:false,preflightCommitment:'confirmed',maxRetries:0n}).send();},
  getSignatureStatus:async(sig:string)=>{await genesis();const result=await rpc.getSignatureStatuses([sig as Parameters<typeof rpc.getSignatureStatuses>[0][number]],{searchTransactionHistory:true}).send(),status=result.value[0];if(await genesis()!==profile.expectedGenesisHash)return reject('status genesis changed');if(!status||status.confirmationStatus===null)return null;return {commitment:status.confirmationStatus,slot:status.slot.toString(),error:status.err===null?null:'native execution failure'};},
  getTransaction:async(sig:string)=>{await genesis();const result=await rpc.getTransaction(sig as Parameters<typeof rpc.getTransaction>[0],{commitment:'finalized',encoding:'base64',maxSupportedTransactionVersion:0}).send();await genesis();return result;},
 });
 const getLifecycleReadiness:DemoLifecycleReadinessPort=async minContextSlot=>{
  u64(minContextSlot);
  await genesis();
  const [confirmedHeight,finalizedSlot]=await Promise.all([
   rpc.getBlockHeight({commitment:'confirmed',minContextSlot}).send(),
   rpc.getSlot({commitment:'finalized'}).send(),
  ]);
  await genesis();
  u64(confirmedHeight);u64(finalizedSlot);
  return Object.freeze({confirmedHeight,finalizedSlot});
 };
 const chainReads=Object.freeze({getGenesisHash:operationRpc.getGenesisHash,getLifecycleReadiness,getSignatureStatus:operationRpc.getSignatureStatus,getTransaction:operationRpc.getTransaction});
 const getMandatoryDebits:PurchasePorts['getMandatoryDebits']=async(request,binding)=>{
  if(profile.mode==='devnet'){
   if(binding===undefined)return reject('devnet debit binding');
   const descriptors=Object.getOwnPropertyDescriptors(binding),selected=requireDevnetProfile(descriptors.profile?.value),original=requireDevnetQuoteAccounts(descriptors.quoteAccounts?.value,selected,0);
   dataFields(binding,['profile','quoteAccounts']);
   if(selected!==profile)return reject('devnet debit binding profile');
   requireDevnetQuoteAccounts(original,profile,original.contextSlot);
  }else if(binding!==undefined)return reject('devnet debit binding on local transport');
  if(request.genesis!==profile.expectedGenesisHash)return reject('debit request genesis');
  return binding?nativeDebits(rpc,request,{onGenesisUnavailable:onProfileUnavailable,quoteCommitment:'confirmed'},binding):nativeDebits(rpc,request,{onGenesisUnavailable:onProfileUnavailable,quoteCommitment:'confirmed'});
 };
 type LifecycleDebitRecord={pins:string;floor:bigint;binding:Promise<Readonly<{profile:DevnetProfile;quoteAccounts:AdmittedDevnetQuoteAccounts}>>};
 const lifecycleDebits=new WeakMap<object,LifecycleDebitRecord>();
 const getLifecycleMandatoryDebits:DemoLifecycleDebitPort=async(input,handle)=>{
  if(profile.mode==='local-rehearsal'){
   if(handle!==undefined)return reject('lifecycle handle on local transport');
   return getMandatoryDebits(input);
  }
  // These private WeakMap owners reject copies/proxies before caller request fields.
  const original=snapshotDemoLifecycleBinding(handle!),native=snapshotDemoLifecyclePreparation(handle!);
  const selected=admitDevnetProfile(original.configuredProfile);
  if(original.mode!=='devnet'||native.mode!=='devnet'||original.endpoint!==profile.rpcUrl||native.endpoint!==profile.rpcUrl||selected.canonicalIdentity!==profile.canonicalIdentity)return reject('lifecycle profile');
  if(native.genesis!==profile.expectedGenesisHash||native.program!==profile.programAddress||native.operator_wallet!==profile.roles.admin
   ||native.required_wallets.length!==1||native.required_wallets[0]!==profile.roles.admin||original.originalIntent.required_wallets.length!==1||original.originalIntent.required_wallets[0]!==profile.roles.admin
   ||native.profile_digest!==original.profileDigest||native.source_digest!==original.sourceDigest||native.config_seq!==original.configSeq
   ||native.compute_unit_price_micro_lamports!==original.computeUnitPriceMicroLamports||native.expected_message_sha256!==original.expectedMessageSha256)return reject('lifecycle original preparation');
  const fields=dataFields(input,['messageBase64','messageSha256','payer','genesis','minContextSlot','rentAccounts']);
  u64(fields.minContextSlot);
  if(fields.payer!==profile.roles.admin||fields.genesis!==profile.expectedGenesisHash||fields.messageSha256!==original.expectedMessageSha256
   ||typeof fields.messageBase64!=='string'||fields.minContextSlot<decimal(original.admittedContextSlot))return reject('lifecycle debit request pins');
  const rents=fields.rentAccounts;
  if(!Array.isArray(rents)||Object.getPrototypeOf(rents)!==Array.prototype)return reject('lifecycle rent array');
  const descriptors:Record<string,PropertyDescriptor>=Object.getOwnPropertyDescriptors(rents),length=descriptors.length?.value;
  if(typeof length!=='number'||!Number.isInteger(length)||length<0||length>3||Reflect.ownKeys(rents).length!==length+1)return reject('lifecycle rent array');
  const rentAccounts=Object.freeze(Array.from({length},(_,index)=>{
   const entry=descriptors[String(index)];if(!entry?.enumerable||!('value' in entry))return reject('lifecycle rent array');
   const row=dataFields(entry.value,['kind','address','payer','space']);
   if(!['market','activeSlot','marketVault'].includes(row.kind as string)||typeof row.address!=='string'||row.payer!==fields.payer||!Number.isSafeInteger(row.space)||Number(row.space)<0)return reject('lifecycle rent fields');
   address(row.address);return Object.freeze({kind:row.kind as 'market'|'activeSlot'|'marketVault',address:row.address,payer:fields.payer as string,space:row.space as number});
  }));
  const request=Object.freeze({messageBase64:fields.messageBase64,messageSha256:fields.messageSha256 as string,payer:fields.payer as string,genesis:fields.genesis as string,minContextSlot:fields.minContextSlot,rentAccounts});
  const message=decodeBase64(request.messageBase64),compiled=getCompiledTransactionMessageDecoder().decode(message),roundtrip=getCompiledTransactionMessageEncoder().encode(compiled);
  if(compiled.version!=='legacy')return reject('lifecycle canonical message');
  const [limit,price]=compiled.instructions,budget='ComputeBudget111111111111111111111111111111';
  if(compiled.header.numSignerAccounts!==1||compiled.staticAccounts[0]!==request.payer||compiled.lifetimeToken!==original.blockhash||!compiled.instructions.some(ix=>compiled.staticAccounts[ix.programAddressIndex]===profile.programAddress)
   ||roundtrip.length!==message.length||roundtrip.some((byte,index)=>byte!==message[index])
   ||!limit||!price||compiled.staticAccounts[limit.programAddressIndex]!==budget||compiled.staticAccounts[price.programAddressIndex]!==budget
   ||limit.accountIndices?.length||price.accountIndices?.length||limit.data?.length!==5||price.data?.length!==9||limit.data[0]!==2||price.data[0]!==3
   ||getU32Decoder().decode(limit.data.slice(1))!==native.compute_unit_limit||getU64Decoder().decode(price.data.slice(1))!==decimal(original.computeUnitPriceMicroLamports))return reject('lifecycle canonical message');
  const pins=stable({original,native,messageBase64:request.messageBase64,messageSha256:request.messageSha256,payer:request.payer,genesis:request.genesis,rentAccounts});
  const requireCurrent=()=>{
   requireDevnetProfile(profile);
   if(stable(snapshotDemoLifecycleBinding(handle!))!==stable(original)||stable(snapshotDemoLifecyclePreparation(handle!))!==stable(native))return reject('lifecycle original changed');
  };
  let retained=lifecycleDebits.get(handle!);
  if(retained){
   if(retained.pins!==pins||request.minContextSlot<retained.floor)return reject('lifecycle debit original changed');
   retained.floor=request.minContextSlot;
  }else{
   const binding=(async()=>{
    if(await hashBytes(message)!==original.expectedMessageSha256)return reject('lifecycle canonical message hash');requireCurrent();
    const expectedRents=await demoLifecycleRentFootprint(original,request.payer,profile,requireCurrent);requireCurrent();
    if(stable(expectedRents)!==stable(rentAccounts))return reject('lifecycle rent footprint');
    const minimum=[request.minContextSlot,decimal(original.admittedContextSlot),decimal(original.blockhashContextSlot)].reduce((a,b)=>a>b?a:b);
    const bank=await joint([],minimum,'confirmed');requireCurrent();
    // A stale lifecycle feature does not revoke valid base-profile admission.
    if(bank.config.seq!==decimal(original.configSeq))return reject('lifecycle Config sequence');
    const quoteAccounts=requireDevnetQuoteAccounts(bank.proof,profile,safeNumber(bank.contextSlot),bank.required(configKey),bank.required(mintKey));
    return Object.freeze({profile,quoteAccounts});
   })();
   retained={pins,floor:request.minContextSlot,binding};lifecycleDebits.set(handle!,retained);
  }
  // FIRST, including a rejected initial capture, remains retained for this exact handle.
  const binding=await retained.binding;requireCurrent();
  return getMandatoryDebits(request,binding);
 };
 return Object.freeze({operationRpc,chainReads,simulation,getChain,quoteContext,getNativeState,getMandatoryDebits,getLifecycleMandatoryDebits,admitProfile:async(minimum=0n)=>finalizedProof((await joint([],minimum,'finalized')).proof,safeNumber(minimum))});
}
