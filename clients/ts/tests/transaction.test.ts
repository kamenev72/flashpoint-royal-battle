import assert from 'node:assert/strict';
import {test} from 'node:test';
import {address,blockhash,compressTransactionMessageUsingAddressLookupTables,getCompiledTransactionMessageDecoder,getCompiledTransactionMessageEncoder,getTransactionDecoder,createTransactionMessage,setTransactionMessageFeePayer,setTransactionMessageLifetimeUsingBlockhash,appendTransactionMessageInstruction,compileTransaction,generateKeyPair,getAddressFromPublicKey,getBase58Decoder,getTransactionEncoder,getAddressComparator,getAddressEncoder,getU32Decoder,getU64Decoder,signBytes,type Transaction,type SignatureBytes} from '@solana/kit';
import {encodeBase64,hashBytes,prepareOperation,verifySignedOperation,verifyPersistedPacket,type SignedPacket} from '../src/transaction.js';
import {signReviewedOperation,type SignOnlyWallet} from '../src/wallet.js';
import {admitDevnetProfile,DEVNET_RPC_URL,type DevnetProfile} from '../src/config.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from '../src/generated/programs/flashpointMarket.js';
import {readFileSync} from 'node:fs';
import {admitLocalRehearsalProfile,type LifecycleProfile} from '../src/config.js';
import * as sender from '../src/sender.js';
import * as transactions from '../src/transaction.js';
import {createDemoApi,snapshotDemoLifecycleBinding,snapshotDemoLifecyclePreparation,demoLifecycleRequiredWallets,type DemoSession} from '../src/demo-api.js';
import {findConfigPda} from '../src/generated/pdas/index.js';
import {reserveJournal,commitJournalSigned,transitionJournal,type JournalRecord,type JournalPort} from '../src/journal.js';
const key=(n:number)=>address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
test('typed_lifecycle_builder_requires_the_private_checked_preparation_handle',async()=>{
 const build=(transactions as any).prepareDemoLifecycleOperation;
 assert.equal(typeof build,'function','typed lifecycle builder is missing');
 for(const preparation of [{},JSON.parse('{}')])await assert.rejects(()=>build({preparation,currentReview:()=>null}));
});
async function fixture(version:'legacy'|0='legacy',co=false,profile?:DevnetProfile) {
 const pair=await generateKeyPair(),other=await generateKeyPair();const payer=await getAddressFromPublicKey(pair.publicKey),second=await getAddressFromPublicKey(other.publicKey);
 const program=profile?address(profile.programAddress):key(9);
 const message=appendTransactionMessageInstruction({programAddress:program,accounts:co?[{address:second,role:2}]:[],data:new Uint8Array([1,2])},setTransactionMessageLifetimeUsingBlockhash({blockhash:blockhash(key(7)),lastValidBlockHeight:200n},setTransactionMessageFeePayer(payer,createTransactionMessage({version}))));
 const tx=compileTransaction(message);const current={payer,genesisHash:key(8),reviewFingerprint:'a'.repeat(64),...(profile?{devnetProfile:profile}:{})};
 const input={...current,transaction:tx,reviewedMessageBytes:tx.messageBytes,requiredSigners:Object.keys(tx.signatures),programAddress:program,blockhash:key(7),lastValidBlockHeight:200n};
 const prepared=await prepareOperation(input);
 async function signed(transaction:Transaction=tx) {const signatures:Record<string,SignatureBytes|null>={...transaction.signatures};signatures[payer]=await signBytes(pair.privateKey,transaction.messageBytes);if(co) signatures[second]=await signBytes(other.privateKey,transaction.messageBytes);return new Uint8Array(getTransactionEncoder().encode({...transaction,signatures}));}
 return {pair,other,payer,second,tx,current,input,prepared,signed};
}
test('wallet_mutation_or_wrong_signer_rejected',async()=>{
 const f=await fixture();const bytes=await f.signed();bytes[bytes.length-1]=bytes[bytes.length-1]!^1;
 await assert.rejects(()=>verifySignedOperation(f.prepared,bytes,f.current));
});

function configuredProfile(elfSha256='a'.repeat(64)):DevnetProfile {
 return admitDevnetProfile({schemaVersion:1,rpcUrl:DEVNET_RPC_URL,expectedGenesisHash:key(8),programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,configAddress:key(1),mintAddress:key(2),elfSha256,elfByteLength:100,abiSha256:'b'.repeat(64),roles:{admin:key(3),creatorAuthority:key(4),resolverAuthority:key(5),pauserAuthority:key(6)},treasuryDestination:key(10),referralVault:key(11),upgradeAuthority:key(12)});
}
test('devnet_preparation_requires_admitted_profile_and_persists_all_configured_pins',async()=>{
 const profile=configuredProfile(),f=await fixture('legacy',false,profile);
 const prepared=f.prepared as any;
 assert.equal(prepared.packetVersion,2);assert.equal(prepared.configuredProfile.elfSha256,profile.elfSha256);
 assert.equal(prepared.configuredProfile.rpcUrl,DEVNET_RPC_URL);assert.equal(prepared.configuredProfile.roles.admin,profile.roles.admin);
 assert.ok(Object.isFrozen(prepared.configuredProfile));assert.ok(Object.isFrozen(prepared.configuredProfile.roles));
 const source:any={...f.input,devnetProfile:profile},pending=prepareOperation(source);source.devnetProfile=configuredProfile('c'.repeat(64));
 assert.equal((await pending).configuredProfile?.elfSha256,profile.elfSha256);
 for(const devnetProfile of [{...profile},structuredClone(profile),new Proxy(profile,{})])await assert.rejects(()=>prepareOperation({...f.input,devnetProfile} as any));
 let getterCalls=0;const accessor={...f.input};Object.defineProperty(accessor,'devnetProfile',{enumerable:true,get(){getterCalls++;return profile;}});
 await assert.rejects(()=>prepareOperation(accessor));assert.equal(getterCalls,0);
 for(const delta of [{genesisHash:key(13)},{programAddress:key(9)}])await assert.rejects(()=>prepareOperation({...f.input,...delta}));
 const packet=await verifySignedOperation(f.prepared,await f.signed(),f.current);
 assert.deepEqual(await verifyPersistedPacket(JSON.parse(JSON.stringify(packet))),packet);
});
test('configured_profile_changes_invalidate_review_before_and_during_wallet_prompt',async()=>{
 const profile=configuredProfile(),f=await fixture('legacy',false,profile);let calls=0;
 const wallet:SignOnlyWallet={address:f.payer,signTransaction:async()=>{calls++;return f.signed();}};
 await assert.rejects(()=>signReviewedOperation(wallet,f.prepared,{...f.current,devnetProfile:configuredProfile('c'.repeat(64))} as any));assert.equal(calls,0);
 const localIdentity={payer:f.payer,genesisHash:f.current.genesisHash,reviewFingerprint:f.current.reviewFingerprint};
 await assert.rejects(()=>signReviewedOperation(wallet,f.prepared,localIdentity));
 const current={...f.current};
 await assert.rejects(()=>signReviewedOperation({address:f.payer,signTransaction:async()=>{current.devnetProfile=configuredProfile('c'.repeat(64));return f.signed();}},f.prepared,current));
 const equivalent={...f.current,devnetProfile:configuredProfile()};
 assert.ok((await signReviewedOperation(wallet,f.prepared,equivalent)).signature);
});
test('profile_change_while_wallet_preverification_awaits_never_prompts',async()=>{
 const f=await fixture('legacy',false,configuredProfile()),current={...f.current};let calls=0;
 const pending=signReviewedOperation({address:f.payer,signTransaction:async()=>{calls++;return f.signed();}},f.prepared,current);
 current.devnetProfile=configuredProfile('c'.repeat(64));await assert.rejects(()=>pending);assert.equal(calls,0);
});
test('persisted_profile_version_and_exact_schema_cannot_be_downgraded_or_extended',async()=>{
 const f=await fixture('legacy',false,configuredProfile()),packet=await verifySignedOperation(f.prepared,await f.signed(),f.current);
 const p=packet as any;
 for(const delta of [{packetVersion:1},{packetVersion:3},{configuredProfile:{...p.configuredProfile,proof:'complete'}},{configuredProfile:{...p.configuredProfile,rpcUrl:'https://api.mainnet-beta.solana.com'}},{configuredProfile:{...p.configuredProfile,roles:{...p.configuredProfile.roles,unknown:key(1)}}}])await assert.rejects(()=>verifyPersistedPacket({...packet,...delta} as any));
 const local=await fixture(),localPacket=await verifySignedOperation(local.prepared,await local.signed(),local.current);
 await assert.rejects(()=>verifyPersistedPacket({...localPacket,configuredProfile:p.configuredProfile} as any));
});
test('signed_bytes_immutable_before_send',async()=>{
 const f=await fixture();const bytes=await f.signed();const packet=await verifySignedOperation(f.prepared,bytes,f.current);const original=packet.wireBase64;bytes.fill(0);
 assert.ok(original.length>0);assert.equal(packet.wireBase64,original);assert.ok(Object.isFrozen(packet));assert.ok(Object.isFrozen(packet.requiredSigners));
});
test('original_legacy_v0_and_cosigned_packets_verify',async()=>{
 for(const version of ['legacy',0] as const) for(const co of [false,true]) {
  const f=await fixture(version,co);const packet=await verifySignedOperation(f.prepared,await f.signed(),f.current);
  assert.deepEqual(await verifyPersistedPacket(JSON.parse(JSON.stringify(packet))),packet);
  const wallet:SignOnlyWallet={address:f.payer,signTransaction:async wire=>{assert.deepEqual(wire,new Uint8Array(getTransactionEncoder().encode(f.tx)));return f.signed();}};
  assert.equal((await signReviewedOperation(wallet,f.prepared,f.current)).signature,packet.signature);
 }
});
test('wrong_signer_corruption_missing_and_trailing_wire_rejected',async()=>{
 const f=await fixture();const wrong=await signBytes(f.other.privateKey,f.tx.messageBytes);
 const bad=new Uint8Array(getTransactionEncoder().encode({...f.tx,signatures:{[f.payer]:wrong}}));
 await assert.rejects(()=>verifySignedOperation(f.prepared,bad,f.current));
 const bytes=await f.signed();bytes[1]=bytes[1]!^1;await assert.rejects(()=>verifySignedOperation(f.prepared,bytes,f.current));
 await assert.rejects(()=>verifySignedOperation(f.prepared,getTransactionEncoder().encode(f.tx),f.current));
 const valid=await f.signed();await assert.rejects(()=>verifySignedOperation(f.prepared,new Uint8Array([...valid,0]),f.current));
 const over=new Uint8Array(1233);await assert.rejects(()=>verifySignedOperation(f.prepared,over,f.current));
});
test('review_payer_signer_blockhash_and_lifetime_admission',async()=>{
 const f=await fixture();
 for(const delta of [{payer:key(5)},{requiredSigners:[]},{requiredSigners:[f.payer,key(5)]},{blockhash:key(6)},{lastValidBlockHeight:'0200'},{lastValidBlockHeight:201n},{programAddress:key(5)},{reviewFingerprint:'x'},{genesisHash:'x'}]) await assert.rejects(()=>prepareOperation({...f.input,...delta}));
 const changed=new Uint8Array(f.tx.messageBytes);changed[changed.length-1]=9;
 await assert.rejects(()=>prepareOperation({...f.input,reviewedMessageBytes:changed}));
 const bytes=await f.signed();for(const delta of [{payer:key(5)},{genesisHash:key(5)},{reviewFingerprint:'b'.repeat(64)}]) await assert.rejects(()=>verifySignedOperation(f.prepared,bytes,{...f.current,...delta}));
 const extra={...f.tx,signatures:{...f.tx.signatures,[key(5)]:null}};await assert.rejects(()=>prepareOperation({...f.input,transaction:extra}));
});
test('persisted_fields_and_unsigned_hashes_cannot_be_extended_or_changed',async()=>{
 const f=await fixture();const packet=await verifySignedOperation(f.prepared,await f.signed(),f.current);
 for(const delta of [{signature:key(5)},{wireSha256:'0'.repeat(64)},{messageSha256:'0'.repeat(64)},{blockhash:key(5)},{requiredSigners:[key(5)]},{lastValidBlockHeight:'-1'},{session:'forbidden'}]) await assert.rejects(()=>verifyPersistedPacket({...packet,...delta} as SignedPacket));
 let calls=0;const wallet:SignOnlyWallet={address:f.payer,signTransaction:async()=>{calls++;return f.signed();}};
 await assert.rejects(()=>signReviewedOperation(wallet,{...f.prepared,messageSha256:'0'.repeat(64)},f.current));assert.equal(calls,0);
 await assert.rejects(()=>signReviewedOperation({address:f.payer,signAndSendTransaction:async()=>{calls++;}} as unknown as SignOnlyWallet,f.prepared,f.current));assert.equal(calls,0);
});
test('caller_and_wallet_aliases_cannot_change_reviewed_snapshot',async()=>{
 const f=await fixture();const source={...f.input,transaction:{...f.tx,messageBytes:new Uint8Array(f.tx.messageBytes) as unknown as Transaction['messageBytes']}};
 const pending=prepareOperation(source);(source.transaction.messageBytes as unknown as Uint8Array).fill(0);source.requiredSigners.length=0;
 const prepared=await pending;assert.equal(prepared.messageBase64,f.prepared.messageBase64);
 const bytes=await f.signed();const packet=await signReviewedOperation({address:f.payer,signTransaction:async wire=>{wire.fill(0);return bytes;}},prepared,f.current);bytes.fill(0);
 await verifyPersistedPacket(packet);
});
test('explicit_nonpayer_signer_preserves_payer_cosignature',async()=>{
 const f=await fixture(0,true);const payerSig=await signBytes(f.pair.privateKey,f.tx.messageBytes);
 const partial={...f.tx,signatures:{...f.tx.signatures,[f.payer]:payerSig}};
 const prepared=await prepareOperation({...f.input,transaction:partial});
 const packet=await signReviewedOperation({address:f.second,signTransaction:async()=>f.signed()},prepared,f.current);await verifyPersistedPacket(packet);
 await assert.rejects(()=>signReviewedOperation({address:key(5),signTransaction:async()=>f.signed()},prepared,f.current));
 const missing=new Uint8Array(getTransactionEncoder().encode(partial));await assert.rejects(()=>verifySignedOperation(prepared,missing,f.current));
 const broken=new Uint8Array(await f.signed());broken[1]=broken[1]!^1;await assert.rejects(()=>verifySignedOperation(prepared,broken,f.current));
});

test('wallet_prompt_identity_change_and_noncanonical_wire_are_rejected',async()=>{
 const f=await fixture();const current={...f.current};
 await assert.rejects(()=>signReviewedOperation({address:f.payer,signTransaction:async()=>{current.reviewFingerprint='b'.repeat(64);return f.signed();}},f.prepared,current));
 const valid=await f.signed();const noncanonical=new Uint8Array([0x81,0,...valid.slice(1)]);await assert.rejects(()=>verifySignedOperation(f.prepared,noncanonical,f.current));
 const v0=await fixture(0);const v0wire=await v0.signed();await assert.rejects(()=>verifySignedOperation(f.prepared,v0wire,f.current));
});

test('unsupported_lookup_tables_rejected_before_wallet_and_on_persisted_validation',async()=>{
 const f=await fixture(0);
 const message=appendTransactionMessageInstruction({programAddress:key(9),accounts:[{address:key(4),role:0}],data:new Uint8Array([1,2])},setTransactionMessageLifetimeUsingBlockhash({blockhash:blockhash(key(7)),lastValidBlockHeight:200n},setTransactionMessageFeePayer(f.payer,createTransactionMessage({version:0}))));
 const tx=compileTransaction(compressTransactionMessageUsingAddressLookupTables(message,{[key(3)]:[key(4)]}));
 const compiled=getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
 assert.equal(compiled.version,0);
 assert.equal(compiled.version===0?compiled.addressTableLookups?.length:0,1);
 assert.ok(!compiled.staticAccounts.includes(key(4)));
 const wire=await f.signed(tx);
 const forged={...f.prepared,messageBase64:encodeBase64(tx.messageBytes),messageSha256:await hashBytes(tx.messageBytes),wireBase64:encodeBase64(getTransactionEncoder().encode(tx)),wireSha256:await hashBytes(getTransactionEncoder().encode(tx))};
 let calls=0;
 const wallet:SignOnlyWallet={address:f.payer,signTransaction:async()=>{calls++;return wire;}};
 await assert.rejects(()=>prepareOperation({...f.input,transaction:tx,reviewedMessageBytes:tx.messageBytes}),/unsupported address lookup tables/);
 await assert.rejects(()=>signReviewedOperation(wallet,forged,f.current),/unsupported address lookup tables/);
 assert.equal(calls,0);
 const signed={...forged,wireBase64:encodeBase64(wire),wireSha256:await hashBytes(wire),signature:getBase58Decoder().decode(getTransactionDecoder().decode(wire).signatures[f.payer]!)};
 await assert.rejects(()=>verifyPersistedPacket(signed),/unsupported address lookup tables/);
});

async function lifecycleFixture(mode:'local-rehearsal'|'devnet'='local-rehearsal') {
 const f=await fixture('legacy',false,configuredProfile());
 const configured=(f.prepared as any).configuredProfile;
 const pins={...configured,roles:{admin:f.payer,creatorAuthority:f.payer,resolverAuthority:f.payer,pauserAuthority:f.payer},...(mode==='local-rehearsal'?{rpcUrl:'http://127.0.0.1:8899/',upgradeAuthority:null}:{})};
 const profile:LifecycleProfile=mode==='local-rehearsal'?admitLocalRehearsalProfile(pins):admitDevnetProfile(pins);
 const market=JSON.parse(readFileSync(new URL('../../tests/fixtures/market-projection.json',import.meta.url),'utf8')).markets[1];
 const originalIntent={schema_version:1,intent_id:'e'.repeat(64),market_id:market.market_id,question_key:market.question_key,terms_hash:market.terms_hash,original_terms:structuredClone(market.original_terms),expected:null,basis:{genesis:f.current.genesisHash,program:profile.programAddress,source_id:7,fixture_id:market.original_terms.fixture_id,seq:'4',projection_digest:'d'.repeat(64),context_slot:'42'},action:{kind:'create_then_pause',admission_deadline_slot:'43'},required_wallets:[f.payer],admission_config_seq:'1'};
 const binding={schemaVersion:1,mode,endpoint:profile.rpcUrl,configuredProfile:pins,profileDigest:'c'.repeat(64),sourceDigest:'b'.repeat(64),expectedCursor:'4',runId:'1',intentId:originalIntent.intent_id,preparationId:'f'.repeat(64),originalIntent,admittedContextSlot:'42',configSeq:'1',blockhash:f.input.blockhash,blockhashContextSlot:'42',lastValidBlockHeight:'200',computeUnitPriceMicroLamports:'0',expectedMessageSha256:await hashBytes(f.tx.messageBytes)};
 const current:any={payer:f.payer,genesisHash:f.current.genesisHash,reviewFingerprint:f.current.reviewFingerprint,lifecycleProfile:profile,lifecycleBinding:binding};
 const {devnetProfile:_,...input}=f.input;
 const prepared=await prepareOperation({...input,...current});
 const packet=await verifySignedOperation(prepared,await f.signed(),current);
 return {...f,binding,profile,current,prepared,packet,input};
}
test('lifecycle_v3_local_and_devnet_capture_original_native_preparation_and_restore_same_bytes',async()=>{
 for(const mode of ['local-rehearsal','devnet'] as const){
  const f=await lifecycleFixture(mode),prepared=f.prepared as any;
  assert.equal(prepared.packetVersion,3);assert.equal(Object.hasOwn(prepared,'configuredProfile'),false);
  assert.equal(prepared.lifecycleBinding.mode,mode);assert.equal(prepared.lifecycleBinding.endpoint,f.profile.rpcUrl);
  assert.equal(prepared.lifecycleBinding.expectedMessageSha256,prepared.messageSha256);
  assert.ok(Object.isFrozen(prepared.lifecycleBinding.originalIntent.basis));
  assert.deepEqual(await verifyPersistedPacket(JSON.parse(JSON.stringify(f.packet))),f.packet);
 }
});
test('lifecycle_v3_reload_preserves_source_and_cursor_and_refuses_changed_identity',async()=>{
 const f=await lifecycleFixture(),restored=await verifyPersistedPacket(JSON.parse(JSON.stringify(f.packet))) as any;
 assert.equal(restored.lifecycleBinding.sourceDigest,'b'.repeat(64));assert.equal(restored.lifecycleBinding.expectedCursor,'4');
 for(const delta of [{sourceDigest:'c'.repeat(64)},{expectedCursor:'5'}]){
  const changed:any={...f.packet,lifecycleBinding:{...restored.lifecycleBinding,...delta}};
  await assert.rejects(()=>verifyPersistedPacket(changed,f.current));
 }
});
test('lifecycle_v3_source_and_cursor_refuse_zero_noncanonical_or_before_original_basis',async()=>{
 const f=await lifecycleFixture();
 for(const delta of [{sourceDigest:'0'.repeat(64)},{sourceDigest:'B'.repeat(64)},{expectedCursor:'04'},{expectedCursor:'3'},{expectedCursor:'18446744073709551616'}])await assert.rejects(()=>prepareOperation({...f.input,...f.current,lifecycleBinding:{...f.binding,...delta}} as any));
});
test('lifecycle_v3_without_source_or_cursor_cannot_restore_for_physical_submit',async()=>{
 const f=await lifecycleFixture();
 for(const field of ['sourceDigest','expectedCursor']){
  const old:any=JSON.parse(JSON.stringify(f.packet));delete old.lifecycleBinding[field];
  await assert.rejects(()=>verifyPersistedPacket(old));
 }
});
test('lifecycle_v3_native_message_lifetime_mode_profile_and_closed_identity_are_required',async()=>{
 const f=await lifecycleFixture();
 for(const delta of [{expectedMessageSha256:'b'.repeat(64)},{blockhash:key(13)},{lastValidBlockHeight:'201'},{mode:'devnet'},{endpoint:DEVNET_RPC_URL},{intentId:'b'.repeat(64)},{runId:'01'},{preparationId:'0'.repeat(64)},{extra:true},{configuredProfile:{...f.binding.configuredProfile,expectedGenesisHash:key(13)}},{originalIntent:{...f.binding.originalIntent,extra:true}}])await assert.rejects(()=>prepareOperation({...f.input,...f.current,lifecycleBinding:{...f.binding,...delta}} as any));
 for(const lifecycleProfile of [{...f.profile},structuredClone(f.profile),new Proxy(f.profile,{})])await assert.rejects(()=>prepareOperation({...f.input,...f.current,lifecycleProfile} as any));
 let reads=0;const fake={};Object.defineProperty(fake,'mode',{get(){reads++;return 'local-rehearsal';}});
 await assert.rejects(()=>prepareOperation({...f.input,...f.current,lifecycleProfile:fake} as any));assert.equal(reads,0);
 const raw:any={...f.input,...f.current};Object.defineProperty(raw,'lifecycleProfile',{enumerable:true,get(){reads++;return f.profile;}});
 await assert.rejects(()=>prepareOperation(raw));assert.equal(reads,0);
 for(const delta of [{packetVersion:2},{lifecycleBinding:{...f.binding,mode:'devnet'}},{lifecycleBinding:{...f.binding,expectedMessageSha256:'b'.repeat(64)}},{lifecycleBinding:{...f.binding,preparationId:'b'.repeat(64)}}])await assert.rejects(()=>verifyPersistedPacket({...f.packet,...delta} as any,f.current));
});
test('lifecycle_v3_snapshot_precedes_await_and_wallet_identity_changes_refuse',async()=>{
 const f=await lifecycleFixture(),raw:any={...f.current,lifecycleBinding:structuredClone(f.binding)};
 const pending=prepareOperation({...f.input,...raw});raw.lifecycleBinding.originalIntent.basis.seq='9';raw.lifecycleBinding.preparationId='b'.repeat(64);
 assert.deepEqual((await pending as any).lifecycleBinding,f.binding);
 for(const mutation of [(c:any)=>c.lifecycleBinding={...f.binding,preparationId:'b'.repeat(64)},(c:any)=>c.lifecycleProfile=configuredProfile(),(c:any)=>c.lifecycleBinding={...f.binding,originalIntent:{...f.binding.originalIntent,basis:{...f.binding.originalIntent.basis,seq:'5'}}}]){
  const current:any={...f.current};let prompts=0;
  await assert.rejects(()=>signReviewedOperation({address:f.payer,signTransaction:async()=>{prompts++;mutation(current);return f.signed();}},f.prepared,current));assert.equal(prompts,1);
 }
});
test('lifecycle_v3_journal_unknown_reload_requires_original_private_relay_identity',async()=>{
 for(const mode of ['local-rehearsal','devnet'] as const){
  const f=await lifecycleFixture(mode),identity:any={id:'lifecycle',scope:'run-1',payer:f.packet.payer,genesisHash:f.packet.genesisHash,reviewFingerprint:f.packet.reviewFingerprint,messageSha256:f.packet.messageSha256,lifecycleBinding:f.binding};
  let record:JournalRecord=reserveJournal(identity,[]),sends=0,reads=0;
  const journal:JournalPort={reserve:async()=>({record,created:false}),get:async()=>structuredClone(record),list:async()=>[record],commitSigned:async(_,rev,p,d)=>record=commitJournalSigned(record,rev,p,d),transition:async(_,rev,state,status)=>record=transitionJournal(record,rev,state,status)};
  await sender.persistSignedOperation(journal,'lifecycle',0,f.packet);assert.equal(record.version,3);record=transitionJournal(record,record.revision,'UNKNOWN');
  const bytes=record.packet;
  const adapter={getGenesisHash:async()=>{reads++;return f.packet.genesisHash;},sendTransaction:async(wire:Uint8Array)=>{sends++;assert.deepEqual(wire,Uint8Array.from(atob(f.packet.wireBase64),c=>c.charCodeAt(0)));throw Error('response lost');},getSignatureStatus:async()=>null};
  for(const port of [adapter,{...adapter,configuredProfile:configuredProfile()}])await assert.rejects(()=>sender.broadcastOperation(journal,port,'lifecycle'));
  assert.equal(reads,0);assert.equal(sends,0);
  const relay=(sender as any).createLifecycleRelayPort(f.profile,f.binding,adapter);
  for(const port of [{...relay},(sender as any).createLifecycleRelayPort(f.profile,{...f.binding,preparationId:'b'.repeat(64)},adapter)])await assert.rejects(()=>sender.broadcastOperation(journal,port,'lifecycle'));
  await sender.broadcastOperation(journal,relay,'lifecycle');await sender.broadcastOperation(journal,relay,'lifecycle');
  assert.equal(sends,2);assert.equal(record.state,'UNKNOWN');assert.equal(record.packet,bytes);
  assert.throws(()=>reserveJournal({...identity,lifecycleBinding:{...f.binding,preparationId:'b'.repeat(64)}},[record]));
 }
});
test('lifecycle_v3_preserves_distinct_blockhash_observation_slot_and_refuses_earlier_bank',async()=>{
 const f=await lifecycleFixture(),binding={...f.binding,blockhashContextSlot:'43'};
 const prepared:any=await prepareOperation({...f.input,...f.current,lifecycleBinding:binding} as any);
 assert.equal(prepared.lifecycleBinding.admittedContextSlot,'42');assert.equal(prepared.lifecycleBinding.blockhashContextSlot,'43');
 for(const blockhashContextSlot of ['41','043','18446744073709551616'])await assert.rejects(()=>prepareOperation({...f.input,...f.current,lifecycleBinding:{...binding,blockhashContextSlot}} as any));
});
test('lifecycle_v3_journal_closed_packet_rejects_extra_fields_before_durable_commit',async()=>{
 const f=await lifecycleFixture(),identity:any={id:'lifecycle',scope:'run-1',payer:f.packet.payer,genesisHash:f.packet.genesisHash,reviewFingerprint:f.packet.reviewFingerprint,messageSha256:f.packet.messageSha256,lifecycleBinding:f.binding};
 const record=reserveJournal(identity,[]);
 assert.throws(()=>commitJournalSigned(record,0,JSON.stringify({...f.packet,session:'unrelated'}),'a'.repeat(64)));
});

// These public mock responses prove only checked API provenance and SDK refusal.
// The independent Rust corpus below owns positive full-message parity.
async function typedBuilderFixture(native?:any,mutate?:(preparation:any,pins:any)=>void) {
 const market=JSON.parse(readFileSync(new URL('../../tests/fixtures/market-projection.json',import.meta.url),'utf8')).markets[1];
 const payer=key(3),genesis=key(8),program=FLASHPOINT_MARKET_PROGRAM_ADDRESS;
 const [config]=await findConfigPda({programAddress:address(program)});
 const pins:any=structuredClone(native?.expectedLifecycleProfile??{schemaVersion:1,rpcUrl:'http://127.0.0.1:8899/',expectedGenesisHash:genesis,programAddress:program,configAddress:config,mintAddress:key(2),elfSha256:'a'.repeat(64),elfByteLength:100,abiSha256:'b'.repeat(64),roles:{admin:payer,creatorAuthority:payer,resolverAuthority:payer,pauserAuthority:payer},treasuryDestination:key(7),referralVault:key(11),upgradeAuthority:null});
 const original={schema_version:1,intent_id:'e'.repeat(64),market_id:market.market_id,question_key:market.question_key,terms_hash:market.terms_hash,original_terms:structuredClone(market.original_terms),expected:null,basis:{genesis,program,source_id:7,fixture_id:market.original_terms.fixture_id,seq:'4',projection_digest:'d'.repeat(64),context_slot:'42'},action:{kind:'create_then_pause',admission_deadline_slot:'43'},required_wallets:[payer],admission_config_seq:'1'};
 const preparation:any=structuredClone(native?.nativePreparation??{schema_version:1,packet_version:3,mode:'local-rehearsal',endpoint:pins.rpcUrl,run_id:'1',intent_id:original.intent_id,preparation_id:'f'.repeat(64),fixture_id:market.original_terms.fixture_id,source_digest:'b'.repeat(64),profile_digest:'c'.repeat(64),genesis,program,operator_wallet:payer,expected_cursor:'4',original_intent:original,admitted_context_slot:'42',blockhash_context_slot:'43',config_seq:'1',blockhash:key(7),last_valid_block_height:'200',compute_unit_price_micro_lamports:'0',compute_unit_limit:300000,expected_message_sha256:'a'.repeat(64),required_wallets:[payer]});
 mutate?.(preparation,pins);
 const profile=preparation.mode==='devnet'?admitDevnetProfile(pins):admitLocalRehearsalProfile(pins);
 const token='A'.repeat(43),now=()=>1_700_000_000_000;
 const session:DemoSession={schema_version:1,token,wallet:pins.roles.admin,session_binding:await hashBytes(new TextEncoder().encode(token)),session_version:'1',expires_at:'1700003600',resources:['profile','privacy','x'],genesis:pins.expectedGenesisHash,program:pins.programAddress};
 const intent=preparation.original_intent;
 const selection={run_id:preparation.run_id,match_id:'eng-arg-2026',source_digest:preparation.source_digest};
 const runState={schema_version:1,label:'reconstruction',...selection,fixture_id:preparation.fixture_id,profile_digest:preparation.profile_digest,genesis:preparation.genesis,program:preparation.program,operator_wallet:preparation.operator_wallet,consent_version:1,start_ms:'1700000000000',cursor:preparation.expected_cursor,context_slot:preparation.admitted_context_slot,config_seq:preparation.config_seq,projection_digest:intent.basis.seq===preparation.expected_cursor?intent.basis.projection_digest:'d'.repeat(64),intents:[intent]};
 const client=createDemoApi('http://127.0.0.1:9911',{genesis:preparation.genesis,program:preparation.program,profileDigest:preparation.profile_digest,operatorWallet:preparation.operator_wallet,roles:pins.roles},{now,currentSession:()=>session,fetch:async(url)=>Response.json(String(url).endsWith('/prepare')?preparation:runState)},profile);
 const run=await client.readRun(selection),handle=await client.prepareIntent(session,run,intent.intent_id,{consent_version:1,expected_cursor:preparation.expected_cursor,compute_unit_price_micro_lamports:preparation.compute_unit_price_micro_lamports});
 let review:any={payer:preparation.operator_wallet,genesisHash:preparation.genesis,reviewFingerprint:'a'.repeat(64),lifecycleProfile:profile,authGeneration:0n,sessionBinding:session.session_binding};
 const input={preparation:handle,currentReview:()=>review};
 return {handle,preparation,profile,pins,input,readReview:()=>review,setReview:(value:any)=>review=value};
}
test('typed_lifecycle_builder_copies_and_tracking_dtos_never_gain_handle_provenance',async()=>{
 const f=await typedBuilderFixture();let reads=0;
 for(const preparation of [f.preparation,{...f.handle},structuredClone(f.handle),snapshotDemoLifecyclePreparation(f.handle)])await assert.rejects(()=>transactions.prepareDemoLifecycleOperation({preparation:preparation as any,currentReview:()=>{reads++;return f.readReview();}}));
 assert.equal(reads,0);
 let getterCalls=0;const accessor:any={preparation:f.handle};Object.defineProperty(accessor,'currentReview',{enumerable:true,get(){getterCalls++;return f.input.currentReview;}});
 await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(accessor));assert.equal(getterCalls,0);
 await assert.rejects(()=>transactions.prepareDemoLifecycleOperation({...f.input,extra:true} as any));
});
test('typed_lifecycle_builder_rechecks_captured_callback_identity_generation_and_session_after_hash_await',async()=>{
 for(const mutate of [(f:any)=>f.setReview(null),(f:any)=>f.setReview({...f.readReview(),authGeneration:1n}),(f:any)=>f.setReview({...f.readReview(),sessionBinding:'b'.repeat(64)}),(f:any)=>f.setReview({...f.readReview(),payer:key(4)}),(f:any)=>f.setReview({...f.readReview(),genesisHash:key(4)}),(f:any)=>f.setReview({...f.readReview(),reviewFingerprint:'b'.repeat(64)}),(f:any)=>f.setReview({...f.readReview(),lifecycleProfile:admitLocalRehearsalProfile({...f.pins,elfSha256:'c'.repeat(64)})}),(f:any)=>{f.input.currentReview=()=>f.readReview();}]){
  const f=await typedBuilderFixture(),pending=transactions.prepareDemoLifecycleOperation(f.input);mutate(f);
  await assert.rejects(()=>pending,/closed data object|current lifecycle identity or review changed|lifecycle review callback changed/);
 }
});
test('typed_lifecycle_builder_auth_and_selected_profile_are_closed_public_current_state',async()=>{
 const f=await typedBuilderFixture(),valid=f.readReview();
 for(const delta of [{authGeneration:-1n},{authGeneration:18446744073709551616n},{authGeneration:1},{sessionBinding:'0'.repeat(64)},{sessionBinding:'A'.repeat(64)},{sessionBinding:'x'},{lifecycleProfile:{...f.profile}},{lifecycleProfile:structuredClone(f.profile)},{lifecycleProfile:new Proxy(f.profile,{})},{extra:true}]){
  f.setReview({...valid,...delta});await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(f.input));
 }
 f.setReview(valid);let reads=0;const getter:any={...valid};Object.defineProperty(getter,'authGeneration',{enumerable:true,get(){reads++;return 0n;}});f.setReview(getter);
 await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(f.input));assert.equal(reads,0);
});
test('typed_lifecycle_builder_refuses_distinct_role_signers',async()=>{
 for(const mutate of [(preparation:any,pins:any)=>{pins.roles.creatorAuthority=key(4);preparation.required_wallets=[pins.roles.admin,key(4)].sort();preparation.original_intent.required_wallets=preparation.required_wallets;},(preparation:any,pins:any)=>{pins.roles.pauserAuthority=key(4);preparation.required_wallets=[pins.roles.admin,key(4)].sort();preparation.original_intent.required_wallets=preparation.required_wallets;}]){
  const f=await typedBuilderFixture(undefined,mutate);await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(f.input),/single wallet lifecycle roles/);
 }
 const f=await typedBuilderFixture();await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(f.input),/native lifecycle message mismatch/);
});
test('typed_lifecycle_builder_rechecks_review_after_the_real_pda_digest_await',async()=>{
 const f=await typedBuilderFixture(),subtle=crypto.subtle,own=Object.getOwnPropertyDescriptor(subtle,'digest'),digest=subtle.digest.bind(subtle);
 let release:()=>void=()=>{},enter:()=>void=()=>{},held=false;
 const gate=new Promise<void>(resolve=>release=resolve),entered=new Promise<void>(resolve=>enter=resolve);
 Object.defineProperty(subtle,'digest',{configurable:true,writable:true,value:async(algorithm:AlgorithmIdentifier,data:BufferSource)=>{
  const bytes=ArrayBuffer.isView(data)?new Uint8Array(data.buffer,data.byteOffset,data.byteLength):new Uint8Array(data);
  if(!held&&new TextDecoder().decode(bytes.slice(-21))==='ProgramDerivedAddress'){held=true;enter();await gate;}
  return digest(algorithm,data);
 }});
 try{
  const pending=transactions.prepareDemoLifecycleOperation(f.input);
  await Promise.race([entered,pending.then(()=>assert.fail('PDA await was not reached'),()=>assert.fail('PDA await was not reached'))]);
  f.setReview({...f.readReview(),authGeneration:1n});release();
  await assert.rejects(()=>pending,/current lifecycle identity or review changed/);
 }finally{release();if(own)Object.defineProperty(subtle,'digest',own);else delete (subtle as any).digest;}
});

const nativeLifecycleCorpus=JSON.parse(readFileSync(new URL('../../tests/fixtures/fp005-lifecycle-messages.json',import.meta.url),'utf8'));
const nativeVectors:any[]=nativeLifecycleCorpus.vectors;
test('typed_lifecycle_native_corpus_is_simulated_and_covers_all_seven_actions_at_zero_and_nonzero_price',()=>{
 assert.equal(nativeLifecycleCorpus.schema_version,1);assert.equal(nativeLifecycleCorpus.evidence_class,'simulated');assert.equal(nativeLifecycleCorpus.n,14);assert.equal(nativeVectors.length,14);
 assert.match(nativeLifecycleCorpus.provenance.message_codec,/solana-message 3\.1\.0 legacy/);
 const pairs=nativeVectors.map(v=>v.originalIntent.action.kind+':'+v.nativePreparation.compute_unit_price_micro_lamports).sort();
 assert.deepEqual(pairs,['create_then_pause','pause','fence','extend_then_resume','resume','resolve','void'].flatMap(kind=>[kind+':0',kind+':17']).sort());
});
for(const vector of nativeVectors)test('typed_lifecycle_native_full_message_'+vector.id,async()=>{
 const f=await typedBuilderFixture(vector),prepared=await transactions.prepareDemoLifecycleOperation(f.input);
 const bytes=transactions.decodeBase64(prepared.messageBase64),compiled=getCompiledTransactionMessageDecoder().decode(bytes);
 assert.equal(Buffer.from(bytes).toString('hex'),vector.message_hex);
 assert.equal(prepared.messageSha256,vector.message_sha256);assert.equal(await hashBytes(bytes),vector.message_sha256);
 assert.equal(prepared.packetVersion,3);assert.equal(compiled.version,'legacy');
 assert.deepEqual(compiled.header,{numSignerAccounts:vector.header.num_required_signatures,numReadonlySignerAccounts:vector.header.num_readonly_signed_accounts,numReadonlyNonSignerAccounts:vector.header.num_readonly_unsigned_accounts});
 assert.deepEqual(compiled.staticAccounts,vector.static_account_keys);assert.deepEqual(prepared.requiredSigners,vector.signer_prefix);
 assert.deepEqual(compiled.instructions.map(instruction=>({program_id_index:instruction.programAddressIndex,account_indices:instruction.accountIndices??[],data_hex:Buffer.from(instruction.data??[]).toString('hex')})),vector.compiled_instructions);
 assert.equal(compiled.staticAccounts[compiled.instructions[0]!.programAddressIndex],'ComputeBudget111111111111111111111111111111');
 assert.equal(compiled.staticAccounts[compiled.instructions[1]!.programAddressIndex],'ComputeBudget111111111111111111111111111111');
 const limit=compiled.instructions[0]!.data!,price=compiled.instructions[1]!.data!;
 assert.equal(limit[0],2);assert.equal(getU32Decoder().decode(limit,1),vector.compute_unit_limit);assert.equal(vector.compute_unit_limit,f.handle.compute_unit_limit);
 assert.equal(price[0],3);assert.equal(getU64Decoder().decode(price,1),BigInt(f.handle.compute_unit_price_micro_lamports));
 assert.equal(prepared.blockhash,f.handle.blockhash);assert.equal(prepared.lastValidBlockHeight,f.handle.last_valid_block_height);assert.equal(compiled.lifetimeToken,f.handle.blockhash);
 assert.deepEqual(prepared.lifecycleBinding,snapshotDemoLifecycleBinding(f.handle));
 const restored=await transactions.verifyPreparedOperation(JSON.parse(JSON.stringify(prepared)),{payer:prepared.payer,genesisHash:prepared.genesisHash,reviewFingerprint:prepared.reviewFingerprint,lifecycleProfile:f.profile,lifecycleBinding:snapshotDemoLifecycleBinding(f.handle)});
 assert.equal(restored.messageBase64,prepared.messageBase64);assert.equal(restored.wireBase64,prepared.wireBase64);
 const wire=getTransactionDecoder().decode(transactions.decodeBase64(prepared.wireBase64));assert.deepEqual(Object.keys(wire.signatures),vector.signer_prefix);assert.ok(Object.values(wire.signatures).every(value=>value===null));
 assert.equal(Object.hasOwn(prepared,'authGeneration'),false);assert.equal(Object.hasOwn(prepared,'sessionBinding'),false);
});
test('e9_separate_treasury_uses_reviewed_admin_and_preserves_all_native_message_bytes',async()=>{
 for(const vector of nativeVectors)for(const mode of ['local-rehearsal','devnet']){
  const f=await typedBuilderFixture(vector,(preparation,pins)=>{
   pins.treasuryDestination=key(7);
   if(mode==='devnet'){preparation.mode=mode;preparation.endpoint=DEVNET_RPC_URL;pins.rpcUrl=DEVNET_RPC_URL;pins.upgradeAuthority=key(12);}
  });
  assert.notEqual(f.profile.treasuryDestination,f.profile.roles.admin);
  const prepared=await transactions.prepareDemoLifecycleOperation(f.input);
  assert.equal(Buffer.from(transactions.decodeBase64(prepared.messageBase64)).toString('hex'),vector.message_hex);
  assert.equal(prepared.messageSha256,vector.message_sha256);
  assert.deepEqual(prepared.requiredSigners,[f.profile.roles.admin]);
 }
});
test('typed_lifecycle_native_account_corpus_exercises_kit_base58_order_divergence',()=>{
 const encode=getAddressEncoder(),raw=(a:string,b:string)=>Buffer.compare(Buffer.from(encode.encode(address(a))),Buffer.from(encode.encode(address(b))));let divergent=0;
 for(const vector of nativeVectors){
  const keys=vector.static_account_keys as string[],header=vector.header,n=header.num_required_signatures,writable=n-header.num_readonly_signed_accounts,end=keys.length-header.num_readonly_unsigned_accounts;
  for(const group of [keys.slice(1,writable),keys.slice(writable,n),keys.slice(n,end),keys.slice(end)]){
   assert.deepEqual([...group].sort(raw),group);
   if([...group].sort(getAddressComparator()).join(',')!==group.join(','))divergent++;
  }
 }
 assert.ok(divergent>0,'independent native corpus must expose the installed Kit account-order difference');
});
test('typed_lifecycle_native_sha_fences_cu_price_action_cas_deadline_reference_and_blockhash_replacement',async()=>{
 const byKind=(kind:string)=>nativeVectors.find(v=>v.originalIntent.action.kind===kind&&v.nativePreparation.compute_unit_price_micro_lamports==='0');
 const changes:[string,(p:any)=>void][]=[['create_then_pause',p=>p.expected_message_sha256='b'.repeat(64)],['create_then_pause',p=>p.compute_unit_limit++],['create_then_pause',p=>p.compute_unit_price_micro_lamports='18'],['create_then_pause',p=>p.original_intent.action.admission_deadline_slot='151'],['fence',p=>p.original_intent.action={kind:'extend_then_resume',admission_deadline_slot:'150'}],['resume',p=>p.original_intent.expected.lifecycle_seq='8'],['resolve',p=>p.original_intent.action.index=0],['resolve',p=>p.original_intent.action.resolution_ref='b'.repeat(64)],['void',p=>p.original_intent.action.resolution_ref='b'.repeat(64)],['pause',p=>p.blockhash=key(7)]];
 for(const [kind,mutate] of changes){const f=await typedBuilderFixture(byKind(kind),p=>mutate(p));await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(f.input),/native lifecycle message mismatch/);}
});
test('typed_lifecycle_native_private_binding_refuses_terms_profile_mode_genesis_and_distinct_resolver',async()=>{
 const vector=nativeVectors.find(v=>v.originalIntent.action.kind==='resolve');
 for(const mutate of [(p:any)=>p.original_intent.terms_hash='b'.repeat(64),(p:any)=>p.original_intent.original_terms.canonical_hex='0'.repeat(186),(p:any)=>p.original_intent.basis.genesis=key(7),(p:any)=>p.mode='devnet'])await assert.rejects(()=>typedBuilderFixture(vector,p=>mutate(p)));
 const wrongPda=await typedBuilderFixture(vector,(_,pins)=>pins.configAddress=key(7));await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(wrongPda.input),/lifecycle config PDA/);
 const f=await typedBuilderFixture(vector,(p,pins)=>{pins.roles.resolverAuthority=key(7);p.required_wallets=[pins.roles.admin,key(7)].sort();p.original_intent.required_wallets=p.required_wallets;});
 assert.deepEqual(f.handle.required_wallets,demoLifecycleRequiredWallets(f.handle.original_intent,f.profile.roles.admin,f.profile.roles));
 await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(f.input),/single wallet lifecycle roles/);
 const original=await typedBuilderFixture(vector),review=original.readReview();
 for(const lifecycleProfile of [admitLocalRehearsalProfile({...original.pins,elfSha256:'b'.repeat(64)}),admitDevnetProfile({...original.pins,rpcUrl:DEVNET_RPC_URL,upgradeAuthority:original.pins.roles.admin})]){original.setReview({...review,lifecycleProfile});await assert.rejects(()=>transactions.prepareDemoLifecycleOperation(original.input));}
});
test('typed_lifecycle_native_packet_refuses_changed_lifetime_and_rehashed_instruction_order',async()=>{
 const f=await typedBuilderFixture(nativeVectors[0]),prepared=await transactions.prepareDemoLifecycleOperation(f.input),current={payer:prepared.payer,genesisHash:prepared.genesisHash,reviewFingerprint:prepared.reviewFingerprint,lifecycleProfile:f.profile,lifecycleBinding:snapshotDemoLifecycleBinding(f.handle)};
 await assert.rejects(()=>transactions.verifyPreparedOperation({...prepared,lastValidBlockHeight:'201'},current));
 for(const value of [{...f.handle,last_valid_block_height:'201'},{...f.handle,blockhash_context_slot:'103'}])await assert.rejects(()=>transactions.prepareDemoLifecycleOperation({...f.input,preparation:value as any}));
 const tx=getTransactionDecoder().decode(transactions.decodeBase64(prepared.wireBase64)),compiled=getCompiledTransactionMessageDecoder().decode(tx.messageBytes);
 assert.equal(compiled.version,'legacy');const instructions=[...compiled.instructions];
 [instructions[2],instructions[3]]=[instructions[3]!,instructions[2]!];
 const message=getCompiledTransactionMessageEncoder().encode({...compiled,instructions}),wire=getTransactionEncoder().encode({...tx,messageBytes:message as Transaction['messageBytes']});
 const changed={...prepared,messageBase64:encodeBase64(message),messageSha256:await hashBytes(message),wireBase64:encodeBase64(wire),wireSha256:await hashBytes(wire)};
 await assert.rejects(()=>transactions.verifyPreparedOperation(changed,current));
 await assert.rejects(()=>transactions.prepareDemoLifecycleOperation({...f.input,transaction:{...tx,messageBytes:message}} as any),/closed data object/);
});
test('typed_lifecycle_native_review_rechecked_during_exact_message_hash_before_packet_creation',async()=>{
 const vector=nativeVectors[0],f=await typedBuilderFixture(vector),subtle=crypto.subtle,own=Object.getOwnPropertyDescriptor(subtle,'digest'),digest=subtle.digest.bind(subtle);
 let release:()=>void=()=>{},enter:()=>void=()=>{},held=false;
 const gate=new Promise<void>(resolve=>release=resolve),entered=new Promise<void>(resolve=>enter=resolve);
 Object.defineProperty(subtle,'digest',{configurable:true,writable:true,value:async(algorithm:AlgorithmIdentifier,data:BufferSource)=>{
  const bytes=ArrayBuffer.isView(data)?new Uint8Array(data.buffer,data.byteOffset,data.byteLength):new Uint8Array(data);
  if(!held&&Buffer.from(bytes).toString('hex')===vector.message_hex){held=true;enter();await gate;}
  return digest(algorithm,data);
 }});
 try{
  const pending=transactions.prepareDemoLifecycleOperation(f.input);
  await Promise.race([entered,pending.then(()=>assert.fail('Native message hash await was not reached'),()=>assert.fail('Native message hash await was not reached'))]);
  f.setReview({...f.readReview(),sessionBinding:'b'.repeat(64)});release();
  await assert.rejects(()=>pending,/current lifecycle identity or review changed/);
 }finally{release();if(own)Object.defineProperty(subtle,'digest',own);else delete (subtle as any).digest;}
});
