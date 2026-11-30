import {address, blockhash as parseBlockhash, getBase58Decoder, getCompiledTransactionMessageDecoder, getCompiledTransactionMessageEncoder, getPublicKeyFromAddress, getTransactionDecoder, getTransactionEncoder, signature, signatureBytes, verifySignature, createTransactionMessage, setTransactionMessageFeePayer, setTransactionMessageLifetimeUsingBlockhash, setTransactionMessageComputeUnitLimit, setTransactionMessageComputeUnitPrice, appendTransactionMessageInstructions, compileTransaction, createNoopSigner, getProgramDerivedAddress, getAddressEncoder, getU8Encoder, getU16Encoder, getU64Encoder, type Instruction, type ReadonlyUint8Array, type Transaction} from '@solana/kit';
import {admitDevnetProfile,admitLocalRehearsalProfile,requireDevnetProfile,requireLifecycleProfile,type DevnetProfile,type DevnetProfileInput,type LocalRehearsalProfileInput,type LifecycleProfile} from './config.js';
import {DemoLifecycleIntentSchema,type DemoLifecycleIntent} from './generated/api/index.js';
import {verifyNativeTerms} from './read-api.js';
import {validateDemoLifecycleAction,demoLifecycleRequiredWallets,snapshotDemoLifecycleBinding,snapshotDemoLifecyclePreparation,type DemoLifecyclePreparationHandle} from './demo-api.js';
import {findConfigPda,findVaultPda} from './generated/pdas/index.js';
import {getCreateMarketInstruction,getPauseInstruction,getResumeInstruction,getExtendAdmissionInstruction,getResolveInstruction,getVoidInstruction} from './generated/instructions/index.js';
type Immutable<T> = T extends readonly (infer V)[] ? readonly Immutable<V>[] : T extends object ? {readonly [K in keyof T]:Immutable<T[K]>} : T;
/** Durable server preparation pins. This DTO grants no chain/source admission. */
export type LifecyclePacketBinding = Readonly<{
 schemaVersion:1; mode:'local-rehearsal'|'devnet'; endpoint:string;
 configuredProfile:LocalRehearsalProfileInput|DevnetProfileInput; profileDigest:string; sourceDigest:string; expectedCursor:string;
 runId:string; intentId:string; preparationId:string; originalIntent:Immutable<DemoLifecycleIntent>;
 admittedContextSlot:string; configSeq:string; blockhash:string; blockhashContextSlot:string; lastValidBlockHeight:string;
 computeUnitPriceMicroLamports:string; expectedMessageSha256:string;
}>;
export interface OperationIdentity { readonly payer:string; readonly genesisHash:string; readonly reviewFingerprint:string; readonly devnetProfile?:DevnetProfile; readonly lifecycleProfile?:LifecycleProfile; readonly lifecycleBinding?:LifecyclePacketBinding }
/** The browser's existing auth/review owner supplies these public, in-memory pins. */
export type DemoLifecycleReviewIdentity = Pick<OperationIdentity,'payer'|'genesisHash'|'reviewFingerprint'> & Readonly<{
 lifecycleProfile:LifecycleProfile; authGeneration:bigint; sessionBinding:string;
}>;
export interface PrepareDemoLifecycleOperationInput {
 readonly preparation:DemoLifecyclePreparationHandle;
 readonly currentReview:()=>DemoLifecycleReviewIdentity|null;
}
export interface PreparedOperation extends Pick<OperationIdentity,'payer'|'genesisHash'|'reviewFingerprint'> {
 readonly wireBase64:string; readonly messageBase64:string; readonly wireSha256:string; readonly messageSha256:string;
 readonly requiredSigners:readonly string[]; readonly programAddress:string; readonly blockhash:string; readonly lastValidBlockHeight:string;
 readonly packetVersion?:2|3; readonly configuredProfile?:DevnetProfileInput; readonly lifecycleBinding?:LifecyclePacketBinding;
}
export interface SignedPacket extends PreparedOperation { readonly signature:string }
export interface PrepareOperationInput extends OperationIdentity {
 readonly transaction:Transaction; readonly reviewedMessageBytes:ReadonlyUint8Array; readonly requiredSigners:readonly string[];
 readonly programAddress:string; readonly blockhash:string; readonly lastValidBlockHeight:bigint|string;
}
const fields=['payer','genesisHash','reviewFingerprint','wireBase64','messageBase64','wireSha256','messageSha256','requiredSigners','programAddress','blockhash','lastValidBlockHeight'];
const lifecycleFields=['schemaVersion','mode','endpoint','configuredProfile','profileDigest','sourceDigest','expectedCursor','runId','intentId','preparationId','originalIntent','admittedContextSlot','configSeq','blockhash','blockhashContextSlot','lastValidBlockHeight','computeUnitPriceMicroLamports','expectedMessageSha256'] as const;
function fail(reason:string):never {throw new Error('Operation rejected: '+reason);}
function dataProperty(value:object,key:string):unknown {
 const descriptor=Object.getOwnPropertyDescriptor(value,key);
 if(!descriptor||!('value' in descriptor)||!descriptor.enumerable)fail('profile data property');return descriptor.value;
}
function dataObject(value:unknown,keys:readonly string[]):Record<string,unknown> {
 if(!value||typeof value!=='object'||Array.isArray(value)||![Object.prototype,null].includes(Object.getPrototypeOf(value)))fail('closed data object');
 const descriptors=Object.getOwnPropertyDescriptors(value);
 if(Reflect.ownKeys(descriptors).length!==keys.length||keys.some(k=>!Object.hasOwn(descriptors,k)))fail('closed data object');
 return Object.fromEntries(keys.map(k=>[k,dataProperty(value,k)]));
}
/** Refuse accessors before the generated closed DTO schema reads any nested field. */
function literalSnapshot(value:unknown,depth=0):unknown {
 if(depth>8)fail('lifecycle DTO depth');
 if(value===null||['string','number','boolean'].includes(typeof value))return value;
 if(Array.isArray(value)){
  if(value.length>100)fail('lifecycle DTO array');
  const descriptors=Object.getOwnPropertyDescriptors(value);
  if(Reflect.ownKeys(descriptors).length!==value.length+1)fail('lifecycle DTO array');
  return Array.from({length:value.length},(_,i)=>literalSnapshot(dataProperty(value,String(i)),depth+1));
 }
 if(!value||typeof value!=='object'||![Object.prototype,null].includes(Object.getPrototypeOf(value)))fail('lifecycle DTO object');
 const keys=Reflect.ownKeys(value);if(keys.length>32||keys.some(k=>typeof k!=='string'))fail('lifecycle DTO object');
 return Object.fromEntries((keys as string[]).map(k=>[k,literalSnapshot(dataProperty(value,k),depth+1)]));
}
function freezeLiteral<T>(value:T):T {
 if(value!==null&&typeof value==='object'){Object.values(value).forEach(freezeLiteral);Object.freeze(value);}return value;
}
function lifecycleProfile(mode:unknown,pins:unknown):LifecycleProfile {
 if(mode==='devnet')return admitDevnetProfile(pins);
 if(mode==='local-rehearsal')return admitLocalRehearsalProfile(pins);
 return fail('lifecycle transport mode');
}
function lifecyclePins(p:LifecycleProfile):LocalRehearsalProfileInput|DevnetProfileInput {
 const profile=requireLifecycleProfile(p);
 return Object.freeze({schemaVersion:profile.schemaVersion,rpcUrl:profile.rpcUrl,expectedGenesisHash:profile.expectedGenesisHash,programAddress:profile.programAddress,configAddress:profile.configAddress,mintAddress:profile.mintAddress,elfSha256:profile.elfSha256,elfByteLength:profile.elfByteLength,abiSha256:profile.abiSha256,roles:profile.roles,treasuryDestination:profile.treasuryDestination,referralVault:profile.referralVault,upgradeAuthority:profile.upgradeAuthority});
}
/** Restore the full transport/profile through config's sole validators, without RPC. */
export function snapshotLifecycleBinding(input:unknown):LifecyclePacketBinding {
 const v=dataObject(input,lifecycleFields),profile=lifecycleProfile(v.mode,v.configuredProfile);
 if(v.schemaVersion!==1||v.endpoint!==profile.rpcUrl)fail('lifecycle profile endpoint');
 for(const name of ['profileDigest','sourceDigest','intentId','preparationId','expectedMessageSha256'])if(typeof v[name]!=='string'||!/^[a-f0-9]{64}$/.test(v[name])||v[name]==='0'.repeat(64))fail('lifecycle digest');
 for(const name of ['runId','expectedCursor','admittedContextSlot','blockhashContextSlot','configSeq','lastValidBlockHeight','computeUnitPriceMicroLamports'])lifetime(v[name] as string);
 if(v.runId==='0'||v.configSeq==='0')fail('lifecycle identity');
 if(BigInt(v.blockhashContextSlot as string)<BigInt(v.admittedContextSlot as string))fail('lifecycle blockhash observation slot');
 parseBlockhash(v.blockhash as string);
 const originalIntent=DemoLifecycleIntentSchema.parse(literalSnapshot(v.originalIntent));
 const basis=originalIntent.basis;
 if(originalIntent.intent_id!==v.intentId||basis.genesis!==profile.expectedGenesisHash||basis.program!==profile.programAddress||basis.source_id!==originalIntent.original_terms.source_id||basis.fixture_id!==originalIntent.original_terms.fixture_id||basis.seq==='0'||BigInt(basis.seq)<BigInt(originalIntent.original_terms.opening_seq)||BigInt(v.expectedCursor as string)<BigInt(basis.seq)||BigInt(basis.context_slot)>BigInt(v.admittedContextSlot as string)||basis.projection_digest==='0'.repeat(64)||BigInt(originalIntent.admission_config_seq)>BigInt(v.configSeq as string))fail('lifecycle original intent');
 address(basis.genesis);address(basis.program);
 const required=demoLifecycleRequiredWallets(originalIntent,profile.roles.admin,profile.roles);
 if(originalIntent.required_wallets.length!==required.length||originalIntent.required_wallets.some((wallet,i)=>address(wallet)!==required[i]))fail('lifecycle required role wallets');
 validateDemoLifecycleAction(originalIntent);
 return freezeLiteral({schemaVersion:1 as const,mode:profile.mode,endpoint:profile.rpcUrl,configuredProfile:lifecyclePins(profile),profileDigest:v.profileDigest as string,sourceDigest:v.sourceDigest as string,expectedCursor:v.expectedCursor as string,runId:v.runId as string,intentId:v.intentId as string,preparationId:v.preparationId as string,originalIntent,admittedContextSlot:v.admittedContextSlot as string,configSeq:v.configSeq as string,blockhash:v.blockhash as string,blockhashContextSlot:v.blockhashContextSlot as string,lastValidBlockHeight:v.lastValidBlockHeight as string,computeUnitPriceMicroLamports:v.computeUnitPriceMicroLamports as string,expectedMessageSha256:v.expectedMessageSha256 as string});
}
/** Byte-free, complete identity comparison used across the wallet's async boundary. */
export function lifecycleIdentityMatches(a:OperationIdentity,b:OperationIdentity):boolean {
 return a.lifecycleProfile?.canonicalIdentity===b.lifecycleProfile?.canonicalIdentity&&JSON.stringify(a.lifecycleBinding)===JSON.stringify(b.lifecycleBinding);
}
/** Restore only configured pins through the sole profile validator; this is no chain proof. */
export function snapshotConfiguredProfile(input:unknown):DevnetProfileInput {
 const p=admitDevnetProfile(input);
 return Object.freeze({schemaVersion:p.schemaVersion,rpcUrl:p.rpcUrl,expectedGenesisHash:p.expectedGenesisHash,programAddress:p.programAddress,configAddress:p.configAddress,mintAddress:p.mintAddress,elfSha256:p.elfSha256,elfByteLength:p.elfByteLength,abiSha256:p.abiSha256,roles:p.roles,treasuryDestination:p.treasuryDestination,referralVault:p.referralVault,upgradeAuthority:p.upgradeAuthority});
}
/** Capture the exact admitted profile before any asynchronous wallet or port call. */
export function captureOperationIdentity(input:OperationIdentity):OperationIdentity {
 const hasLifecycle=Object.hasOwn(input,'lifecycleProfile')||Object.hasOwn(input,'lifecycleBinding');
 const selected=hasLifecycle?requireLifecycleProfile(dataProperty(input,'lifecycleProfile')):undefined;
 const binding=hasLifecycle?snapshotLifecycleBinding(dataProperty(input,'lifecycleBinding')):undefined;
 if(selected&&binding&&(Object.hasOwn(input,'devnetProfile')||selected.canonicalIdentity!==lifecycleProfile(binding.mode,binding.configuredProfile).canonicalIdentity))fail('lifecycle selected profile');
 const profile=Object.hasOwn(input,'devnetProfile')?requireDevnetProfile(dataProperty(input,'devnetProfile')):undefined;
 return Object.freeze({payer:input.payer,genesisHash:input.genesisHash,reviewFingerprint:input.reviewFingerprint,...(profile?{devnetProfile:profile}:{}),...(selected?{lifecycleProfile:selected,lifecycleBinding:binding}:{})});
}
function profilePins(profile:DevnetProfile):DevnetProfileInput {
 const p=requireDevnetProfile(profile);
 return snapshotConfiguredProfile({schemaVersion:p.schemaVersion,rpcUrl:p.rpcUrl,expectedGenesisHash:p.expectedGenesisHash,programAddress:p.programAddress,configAddress:p.configAddress,mintAddress:p.mintAddress,elfSha256:p.elfSha256,elfByteLength:p.elfByteLength,abiSha256:p.abiSha256,roles:p.roles,treasuryDestination:p.treasuryDestination,referralVault:p.referralVault,upgradeAuthority:p.upgradeAuthority});
}
function profileBinding(p:Pick<PreparedOperation,'genesisHash'|'programAddress'|'configuredProfile'|'lifecycleBinding'>,current?:OperationIdentity):void {
 if(p.lifecycleBinding){
  const binding=snapshotLifecycleBinding(p.lifecycleBinding),profile=lifecycleProfile(binding.mode,binding.configuredProfile);
  if(p.configuredProfile||p.genesisHash!==profile.expectedGenesisHash||p.programAddress!==profile.programAddress)fail('lifecycle chain binding');
  if(current&&(!current.lifecycleProfile||!current.lifecycleBinding||current.devnetProfile||requireLifecycleProfile(current.lifecycleProfile).canonicalIdentity!==profile.canonicalIdentity||JSON.stringify(current.lifecycleBinding)!==JSON.stringify(binding)))fail('lifecycle profile or review changed');
  return;
 }
 const pins=p.configuredProfile;
 const actual=pins?admitDevnetProfile(pins):undefined;
 if(actual&&(p.genesisHash!==actual.expectedGenesisHash||p.programAddress!==actual.programAddress))fail('configured profile chain binding');
 if(current) {
  const selected=current.devnetProfile;
  if(current.lifecycleProfile||current.lifecycleBinding||Boolean(actual)!==Boolean(selected)||(actual&&selected&&actual.canonicalIdentity!==requireDevnetProfile(selected).canonicalIdentity))fail('configured profile or review changed');
 }
}
function equal(a:ReadonlyUint8Array,b:ReadonlyUint8Array):boolean {return a.length===b.length&&a.every((v,i)=>v===b[i]);}
export function encodeBase64(bytes:ReadonlyUint8Array):string {return btoa(Array.from(bytes,b=>String.fromCharCode(b)).join(''));}
export function decodeBase64(value:string):Uint8Array {
 if(typeof value!=='string'||value.length>1644||!value.length||! /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value)) fail('base64');
 const bytes=Uint8Array.from(atob(value),c=>c.charCodeAt(0));if(bytes.length>1232||encodeBase64(bytes)!==value) fail('base64 size or canonical form');return bytes;
}
export async function hashBytes(bytes:ReadonlyUint8Array):Promise<string> {
 const digest=await crypto.subtle.digest('SHA-256',new Uint8Array(bytes));return Array.from(new Uint8Array(digest),b=>b.toString(16).padStart(2,'0')).join('');
}
function lifetime(value:bigint|string):string {
 if(typeof value!=='bigint'&&typeof value!=='string') fail('lifetime grammar');const s=String(value);
 if(!/^(0|[1-9][0-9]{0,19})$/.test(s)||BigInt(s)>18446744073709551615n) fail('lifetime grammar');return s;
}
function identity(p:OperationIdentity,current?:OperationIdentity):void {
 address(p.payer);address(p.genesisHash);if(typeof p.reviewFingerprint!=='string'||! /^[a-f0-9]{64}$/.test(p.reviewFingerprint)) fail('review fingerprint');
 if(current&&(p.payer!==current.payer||p.genesisHash!==current.genesisHash||p.reviewFingerprint!==current.reviewFingerprint)) fail('current identity or review changed');
}
/** Kit partitions privileges correctly, but native legacy messages sort raw keys
 * within each partition. Keep the payer fixed and remap every compiled index.
 * This private path accepts only the instructions assembled by the typed builder.
 */
function nativeLifecycleTransaction(tx:Transaction):Transaction {
 const compiled=getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
 if(compiled.version!=='legacy')fail('lifecycle legacy message');
 const keys=compiled.staticAccounts,header=compiled.header,n=header.numSignerAccounts;
 const raw=getAddressEncoder(),compare=(a:typeof keys[number],b:typeof keys[number]):number=>{
  const left=raw.encode(a),right=raw.encode(b);for(let i=0;i<32;i++)if(left[i]!==right[i])return left[i]!-right[i]!;return 0;
 };
 const writableSigners=n-header.numReadonlySignerAccounts,writableEnd=keys.length-header.numReadonlyNonSignerAccounts;
 const ordered=[keys[0]!,...keys.slice(1,writableSigners).sort(compare),...keys.slice(writableSigners,n).sort(compare),...keys.slice(n,writableEnd).sort(compare),...keys.slice(writableEnd).sort(compare)];
 const remap=new Map(ordered.map((key,index)=>[key,index]));
 const index=(old:number):number=>{const next=remap.get(keys[old]!);if(next===undefined)fail('lifecycle compiled account index');return next;};
 const messageBytes=getCompiledTransactionMessageEncoder().encode({...compiled,staticAccounts:ordered,instructions:compiled.instructions.map(instruction=>({...instruction,programAddressIndex:index(instruction.programAddressIndex),accountIndices:instruction.accountIndices?.map(index)}))}) as Transaction['messageBytes'];
 return Object.freeze({...tx,messageBytes,signatures:Object.freeze(Object.fromEntries(ordered.slice(0,n).map(key=>[key,null])))});
}
/** Pure native-compatible build; signing, current admission and delivery have
 * their existing owners. A checked handle is the only source of native pins.
 */
export async function prepareDemoLifecycleOperation(input:PrepareDemoLifecycleOperationInput):Promise<PreparedOperation> {
 const selected=dataObject(input,['preparation','currentReview']),handle=selected.preparation as DemoLifecyclePreparationHandle;
 const currentReview=selected.currentReview;
 if(typeof currentReview!=='function')fail('current lifecycle review callback');
 const binding=snapshotDemoLifecycleBinding(handle),preparation=snapshotDemoLifecyclePreparation(handle);
 const readReview=():DemoLifecycleReviewIdentity=>{
  if(dataProperty(input,'currentReview')!==currentReview||dataProperty(input,'preparation')!==handle)fail('lifecycle review callback changed');
  const value=dataObject(currentReview(),['payer','genesisHash','reviewFingerprint','lifecycleProfile','authGeneration','sessionBinding']);
  const profile=requireLifecycleProfile(value.lifecycleProfile);
  const result={payer:value.payer as string,genesisHash:value.genesisHash as string,reviewFingerprint:value.reviewFingerprint as string,lifecycleProfile:profile,authGeneration:value.authGeneration as bigint,sessionBinding:value.sessionBinding as string};
  identity(result);
  if(typeof result.authGeneration!=='bigint'||result.authGeneration<0n||result.authGeneration>18446744073709551615n||typeof result.sessionBinding!=='string'||!/^[a-f0-9]{64}$/.test(result.sessionBinding)||result.sessionBinding==='0'.repeat(64))fail('lifecycle auth generation or session binding');
  if(dataProperty(input,'currentReview')!==currentReview||dataProperty(input,'preparation')!==handle)fail('lifecycle review callback changed');
  return Object.freeze(result);
 };
 // Capture both the function reference and the complete live identity before awaits.
 const review=readReview(),profile=review.lifecycleProfile;
 const captured=captureOperationIdentity({...review,lifecycleBinding:binding});
 if(review.payer!==profile.roles.admin||review.genesisHash!==profile.expectedGenesisHash||preparation.operator_wallet!==review.payer||preparation.genesis!==review.genesisHash||preparation.program!==profile.programAddress)fail('lifecycle operator or genesis');
 const original=binding.originalIntent,action=original.action,terms=original.original_terms;
 if(original.required_wallets.length!==1||original.required_wallets[0]!==review.payer)fail('single wallet lifecycle roles');
 const requireLive=():void=>{
  const live=readReview();
  if(live.payer!==review.payer||live.genesisHash!==review.genesisHash||live.reviewFingerprint!==review.reviewFingerprint||live.lifecycleProfile.canonicalIdentity!==profile.canonicalIdentity||live.authGeneration!==review.authGeneration||live.sessionBinding!==review.sessionBinding)fail('current lifecycle identity or review changed');
 };
 await verifyNativeTerms({market_id:original.market_id,question_key:original.question_key,terms_hash:original.terms_hash,original_terms:terms as DemoLifecycleIntent['original_terms']},{mode:'direct'});requireLive();
 const programAddress=address(profile.programAddress),unhex=(value:string):Uint8Array=>Uint8Array.from(value.match(/../g)!,byte=>parseInt(byte,16)),text=new TextEncoder();
 const [config]=await findConfigPda({programAddress});requireLive();
 if(config!==profile.configAddress)fail('lifecycle config PDA');
 const [market]=await getProgramDerivedAddress({programAddress,seeds:[text.encode('market'),unhex(original.market_id)]});requireLive();
 const [eventAuthority]=await getProgramDerivedAddress({programAddress,seeds:[text.encode('__event_authority')]});requireLive();
 const common={config,market,eventAuthority,program:programAddress},options={programAddress},pauser=createNoopSigner(address(profile.roles.pauserAuthority));
 const pause=()=>getPauseInstruction({...common,pauser},options),resume=()=>getResumeInstruction({...common,pauser,expectedLifecycleSeq:BigInt(original.expected!.lifecycle_seq)},options);
 let instructions:readonly Instruction[];
 if(action.kind==='create_then_pause'||action.kind==='resolve'||action.kind==='void'){
  const [activeSlot]=await getProgramDerivedAddress({programAddress,seeds:[text.encode('slot'),getU8Encoder().encode(terms.source_id),getU64Encoder().encode(BigInt(terms.fixture_id)),getU16Encoder().encode(terms.template_id),unhex(original.question_key)]});requireLive();
  if(action.kind==='create_then_pause'){
   const [vault]=await findVaultPda({market},{programAddress});requireLive();
   instructions=[getCreateMarketInstruction({...common,creator:createNoopSigner(address(profile.roles.creatorAuthority)),payer:createNoopSigner(address(review.payer)),usdcMint:address(profile.mintAddress),activeSlot,vault,sourceId:terms.source_id,fixtureId:BigInt(terms.fixture_id),templateId:terms.template_id,templateVersion:terms.template_version,questionKey:unhex(original.question_key),birthRef:unhex(terms.birth_ref),termsHash:unhex(original.terms_hash),k:terms.k,admissionDeadlineSlot:BigInt(action.admission_deadline_slot)},options),pause()];
  }else{
   const terminal={...common,activeSlot,rentRefundTo:address(review.payer),resolver:createNoopSigner(address(profile.roles.resolverAuthority)),expectedLifecycleSeq:BigInt(original.expected!.lifecycle_seq),resolutionRef:unhex(action.resolution_ref)};
   instructions=[action.kind==='resolve'?getResolveInstruction({...terminal,outcome:action.index},options):getVoidInstruction({...terminal,reason:2},options)];
  }
 }else switch(action.kind){
  case 'pause':instructions=[pause()];break;
  case 'fence':instructions=[resume(),pause()];break;
  case 'extend_then_resume':instructions=[getExtendAdmissionInstruction({...common,pauser,newDeadlineSlot:BigInt(action.admission_deadline_slot)},options),resume()];break;
  case 'resume':instructions=[resume()];break;
 }
 const feePayer=address(review.payer);
 const message=setTransactionMessageLifetimeUsingBlockhash({blockhash:parseBlockhash(binding.blockhash),lastValidBlockHeight:BigInt(binding.lastValidBlockHeight)},setTransactionMessageFeePayer(feePayer,createTransactionMessage({version:'legacy'})));
 const budget=setTransactionMessageComputeUnitPrice(BigInt(binding.computeUnitPriceMicroLamports),setTransactionMessageComputeUnitLimit(preparation.compute_unit_limit,message));
 const transaction=nativeLifecycleTransaction(compileTransaction(appendTransactionMessageInstructions(instructions,budget)));
 const requiredSigners=Object.keys(transaction.signatures);
 if(requiredSigners.length!==1||requiredSigners[0]!==review.payer)fail('single wallet compiled lifecycle signers');
 if(await hashBytes(transaction.messageBytes)!==binding.expectedMessageSha256)fail('native lifecycle message mismatch');requireLive();
 const prepared=await prepareOperation({...captured,transaction,reviewedMessageBytes:transaction.messageBytes,requiredSigners,programAddress,blockhash:binding.blockhash,lastValidBlockHeight:binding.lastValidBlockHeight});requireLive();
 return prepared;
}
function messageInfo(bytes:ReadonlyUint8Array,p:Pick<PreparedOperation,'payer'|'requiredSigners'|'blockhash'|'programAddress'>) {
 const m=getCompiledTransactionMessageDecoder().decode(bytes);
 if(m.version!=='legacy'&&m.version!==0) fail('unsupported version');
 // Reconciliation has no admitted lookup-table resolver; only static accounts are supported.
 if(m.version===0&&m.addressTableLookups?.length) fail('unsupported address lookup tables');
 if(!equal(bytes,getCompiledTransactionMessageEncoder().encode(m))) fail('noncanonical message');
 const signers=m.staticAccounts.slice(0,m.header.numSignerAccounts);
 if(!signers.length||new Set(m.staticAccounts).size!==m.staticAccounts.length||m.staticAccounts[0]!==p.payer) fail('payer/accounts');
 if(!Array.isArray(p.requiredSigners)||signers.length!==p.requiredSigners.length||signers.some((s,i)=>s!==p.requiredSigners[i])) fail('required signers');
 p.requiredSigners.forEach(s=>address(s));parseBlockhash(p.blockhash);address(p.programAddress);
 if(m.lifetimeToken!==p.blockhash) fail('blockhash');
 if(!m.instructions.some(i=>m.staticAccounts[i.programAddressIndex]===p.programAddress)) fail('program absent from reviewed instructions');
 return signers;
}
function decodeWire(wire:ReadonlyUint8Array):Transaction {
 if(!wire.length||wire.length>1232) fail('wire size');
 const tx=getTransactionDecoder().decode(wire);if(!equal(wire,getTransactionEncoder().encode(tx))) fail('noncanonical wire');return tx;
}
function exactSchema(p:PreparedOperation,signed:boolean):void {
 const lifecycle=Object.hasOwn(p,'lifecycleBinding');
 const configured=p&&typeof p==='object'&&(Object.hasOwn(p,'packetVersion')||Object.hasOwn(p,'configuredProfile'));
 if(!p||typeof p!=='object'||Object.keys(p).sort().join('|')!==[...fields,...(signed?['signature']:[]),...(lifecycle?['packetVersion','lifecycleBinding']:configured?['packetVersion','configuredProfile']:[])].sort().join('|')) fail('packet schema');
 if(lifecycle?p.packetVersion!==3:configured&&p.packetVersion!==2)fail('packet version');
 for(const f of fields.filter(f=>f!=='requiredSigners')) if(typeof (p as unknown as Record<string,unknown>)[f]!=='string') fail('packet field');
 identity(p);profileBinding(p);lifetime(p.lastValidBlockHeight);
 for(const h of [p.wireSha256,p.messageSha256]) if(!/^[a-f0-9]{64}$/.test(h)) fail('hash grammar');
}
async function validatePacket(p:PreparedOperation,signed:boolean,current?:OperationIdentity) {
 exactSchema(p,signed);identity(p,current);profileBinding(p,current);
 const wire=decodeBase64(p.wireBase64),message=decodeBase64(p.messageBase64);
 if(await hashBytes(wire)!==p.wireSha256||await hashBytes(message)!==p.messageSha256) fail('hash mismatch');
 nativePreparationBinding(p);
 if(p.lifecycleBinding){
  const original=p.lifecycleBinding.originalIntent;
  await verifyNativeTerms({market_id:original.market_id,question_key:original.question_key,terms_hash:original.terms_hash,original_terms:original.original_terms as DemoLifecycleIntent['original_terms']},{mode:'direct'});
 }
 const tx=decodeWire(wire);if(!equal(tx.messageBytes,message)) fail('message mismatch');
 const signers=messageInfo(message,p);
 if(Object.keys(tx.signatures).join('|')!==signers.join('|')) fail('signature set');
 for(const s of signers) {const sig=tx.signatures[address(s)];if(sig) {if(!await verifySignature(await getPublicKeyFromAddress(address(s)),signatureBytes(sig),message)) fail('invalid signature');} else if(signed) fail('missing signature');}
 return {tx,wire,message,signers};
}
function freezePacket<T extends PreparedOperation>(p:T):T {
 if(Object.hasOwn(p,'lifecycleBinding')){
  const captured=dataObject(p,[...fields,'packetVersion','lifecycleBinding',...(Object.hasOwn(p,'signature')?['signature']:[])]);
  const binding=snapshotLifecycleBinding(captured.lifecycleBinding),signers=literalSnapshot(captured.requiredSigners);
  if(!Array.isArray(signers)||signers.some(s=>typeof s!=='string'))fail('required signer data');
  return Object.freeze({...captured,requiredSigners:Object.freeze(signers),lifecycleBinding:binding}) as unknown as T;
 }
 const configured=Object.hasOwn(p,'configuredProfile');
 const pins=configured?snapshotConfiguredProfile(dataProperty(p,'configuredProfile')):undefined;
 return Object.freeze({...p,requiredSigners:Object.freeze([...p.requiredSigners]),...(configured?{configuredProfile:pins}:{})});
}
function nativePreparationBinding(p:PreparedOperation):void {
 if(!p.lifecycleBinding)return;
 const binding=p.lifecycleBinding;
 if(binding.expectedMessageSha256!==p.messageSha256||binding.blockhash!==p.blockhash||binding.lastValidBlockHeight!==p.lastValidBlockHeight)fail('native preparation message or lifetime');
 const signers=[...binding.originalIntent.required_wallets].sort();
 if(p.requiredSigners.length!==signers.length||[...p.requiredSigners].sort().some((s,i)=>s!==signers[i]))fail('native preparation role signers');
}
/** Synchronous journal structure check; async verification owns hashes/signatures/terms. */
export function validateSignedPacketStructure(input:unknown):SignedPacket {
 const packet=freezePacket(input as SignedPacket);exactSchema(packet,true);nativePreparationBinding(packet);
 const wire=decodeBase64(packet.wireBase64),message=decodeBase64(packet.messageBase64),tx=decodeWire(wire);
 if(!equal(tx.messageBytes,message))fail('message mismatch');
 const signers=messageInfo(message,packet);
 if(Object.keys(tx.signatures).join('|')!==signers.join('|')||signers.some(s=>tx.signatures[address(s)]===null))fail('signature set');
 signature(packet.signature);
 if(getBase58Decoder().decode(tx.signatures[address(packet.payer)]!)!==packet.signature)fail('signature binding');
 return packet;
}
export async function prepareOperation(input:PrepareOperationInput):Promise<PreparedOperation> {
 // Snapshot all caller-owned buffers/metadata before the first async boundary.
 const current=captureOperationIdentity(input),pins=current.devnetProfile?profilePins(current.devnetProfile):undefined;
 const tx:Transaction={messageBytes:new Uint8Array(input.transaction.messageBytes) as unknown as Transaction['messageBytes'],signatures:Object.fromEntries(Object.entries(input.transaction.signatures).map(([k,v])=>[k,v?new Uint8Array(v) as typeof v:null]))};
 const reviewed=new Uint8Array(input.reviewedMessageBytes);
 const metadata={payer:current.payer,genesisHash:current.genesisHash,reviewFingerprint:current.reviewFingerprint,requiredSigners:[...input.requiredSigners],programAddress:input.programAddress,blockhash:input.blockhash,lastValidBlockHeight:lifetime(input.lastValidBlockHeight),...(current.lifecycleBinding?{packetVersion:3 as const,lifecycleBinding:current.lifecycleBinding}:pins?{packetVersion:2 as const,configuredProfile:pins}:{})};
 profileBinding(metadata,current);
 identity(metadata);if(!equal(tx.messageBytes,reviewed)) fail('not the reviewed message');messageInfo(reviewed,metadata);
 if(Object.keys(tx.signatures).join('|')!==metadata.requiredSigners.join('|')) fail('signature set');
 const constraint=(input.transaction as Transaction & {lifetimeConstraint?:{blockhash?:string;lastValidBlockHeight?:bigint}}).lifetimeConstraint;
 if(constraint&&(constraint.blockhash!==metadata.blockhash||String(constraint.lastValidBlockHeight)!==metadata.lastValidBlockHeight)) fail('transaction lifetime');
 const wire=new Uint8Array(getTransactionEncoder().encode(tx));decodeWire(wire);
 const packet=freezePacket({...metadata,wireBase64:encodeBase64(wire),messageBase64:encodeBase64(reviewed),wireSha256:await hashBytes(wire),messageSha256:await hashBytes(reviewed)});
 await validatePacket(packet,false);return packet;
}
/** Revalidate preparation immediately before handing a fresh wire copy to a wallet. */
export async function verifyPreparedOperation(p:PreparedOperation,current:OperationIdentity):Promise<PreparedOperation> {
 const now=captureOperationIdentity(current),snapshot=freezePacket(p);await validatePacket(snapshot,false,now);return snapshot;
}
export async function verifySignedOperation(p:PreparedOperation,returnedWire:ReadonlyUint8Array,current:OperationIdentity):Promise<SignedPacket> {
 const snapshot=freezePacket(p),wire=new Uint8Array(returnedWire),now=captureOperationIdentity(current);
 const before=await validatePacket(snapshot,false,now);const tx=decodeWire(wire);
 if(!equal(tx.messageBytes,before.message)) fail('wallet changed message');
 if(Object.keys(tx.signatures).join('|')!==before.signers.join('|')) fail('wallet changed signer set');
 for(const s of before.signers) {const old=before.tx.signatures[address(s)];if(old&&!equal(old,tx.signatures[address(s)]??new Uint8Array())) fail('wallet changed co-signature');}
 const payerSignature=tx.signatures[address(snapshot.payer)];if(!payerSignature) fail('payer signature missing');
 const packet=freezePacket({...snapshot,wireBase64:encodeBase64(wire),wireSha256:await hashBytes(wire),signature:getBase58Decoder().decode(payerSignature)});
 await validatePacket(packet,true,now);signature(packet.signature);return packet;
}
export async function verifyPersistedPacket(p:SignedPacket,current?:OperationIdentity):Promise<SignedPacket> {
 const snapshot=freezePacket(p),now=current?captureOperationIdentity(current):undefined;const {tx}=await validatePacket(snapshot,true,now);
 if(getBase58Decoder().decode(tx.signatures[address(snapshot.payer)]!)!==snapshot.signature) fail('signature binding');signature(snapshot.signature);return snapshot;
}
