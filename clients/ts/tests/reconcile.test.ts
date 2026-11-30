import assert from 'node:assert/strict';
import {test} from 'node:test';
import {address,blockhash,generateKeyPairSigner,createTransactionMessage,setTransactionMessageFeePayerSigner,setTransactionMessageLifetimeUsingBlockhash,appendTransactionMessageInstruction,compileTransaction,signTransaction,getTransactionEncoder,getBase58Decoder} from '@solana/kit';
import {prepareOperation,verifySignedOperation,decodeBase64,encodeBase64,hashBytes,type SignedPacket} from '../src/transaction.js';
import {reserveJournal,commitJournalSigned,transitionJournal,type JournalRecord,type JournalPort,type JournalStatus} from '../src/journal.js';
import {broadcastOperation,persistSignedOperation,type OperationRpcPort} from '../src/sender.js';
import {reconcileOperation} from '../src/reconcile.js';
import {admitDevnetProfile,DEVNET_RPC_URL,type DevnetProfile} from '../src/config.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from '../src/generated/programs/flashpointMarket.js';
const key=(n:number)=>address(getBase58Decoder().decode(new Uint8Array(32).fill(n)));
async function fixture(profile?:DevnetProfile) {
 const signer=await generateKeyPairSigner();const program=profile?address(profile.programAddress):key(3),genesis=key(4),bh=blockhash(key(5));
 let message=createTransactionMessage({version:'legacy'});
 const m=appendTransactionMessageInstruction({programAddress:program,accounts:[],data:new Uint8Array([1])},setTransactionMessageLifetimeUsingBlockhash({blockhash:bh,lastValidBlockHeight:200n},setTransactionMessageFeePayerSigner(signer,message)));
 const tx=compileTransaction(m);const current={payer:signer.address,genesisHash:genesis,reviewFingerprint:'a'.repeat(64),...(profile?{devnetProfile:profile}:{})};
 const prepared=await prepareOperation({...current,transaction:tx,reviewedMessageBytes:tx.messageBytes,requiredSigners:[signer.address],programAddress:program,blockhash:bh,lastValidBlockHeight:200n});
 const signed=await signTransaction([signer.keyPair],tx);const packet=await verifySignedOperation(prepared,getTransactionEncoder().encode(signed),current);
 let record=reserveJournal({id:'operation',scope:'buy',payer:packet.payer,genesisHash:packet.genesisHash,reviewFingerprint:packet.reviewFingerprint,messageSha256:packet.messageSha256,...(profile?{configuredProfile:(packet as any).configuredProfile}:{})} as any,[]);
 let sends:Uint8Array[]=[];let status:JournalStatus|null=null;
 const journal:JournalPort={reserve:async()=>({record,created:false}),get:async()=>structuredClone(record),list:async()=>[record],commitSigned:async(id,rev,p,d)=>record=commitJournalSigned(record,rev,p,d),transition:async(id,rev,state,s)=>record=transitionJournal(record,rev,state,s)};
 const rpc:OperationRpcPort={...(profile?{configuredProfile:profile}:{}),getGenesisHash:async()=>genesis,sendTransaction:async wire=>{sends.push(wire);return packet.signature;},getSignatureStatus:async(sig,options)=>{assert.equal(sig,packet.signature);assert.deepEqual(options,{searchTransactionHistory:true});return status;}};
 return {packet,journal,rpc,sends,get:()=>record,set:(r:JournalRecord)=>record=r,status:(s:JournalStatus|null)=>status=s};
}
test('persistence_failure_prevents_send',async()=>{
 const f=await fixture();f.journal.commitSigned=async()=>{throw Error('disk failure');};
 await assert.rejects(()=>persistSignedOperation(f.journal,'operation',0,f.packet));
 await assert.rejects(()=>broadcastOperation(f.journal,f.rpc,'operation'));assert.equal(f.sends.length,0);
});
function configuredProfile(elfSha256='a'.repeat(64)):DevnetProfile {
 return admitDevnetProfile({schemaVersion:1,rpcUrl:DEVNET_RPC_URL,expectedGenesisHash:key(4),programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,configAddress:key(1),mintAddress:key(2),elfSha256,elfByteLength:100,abiSha256:'b'.repeat(64),roles:{admin:key(3),creatorAuthority:key(4),resolverAuthority:key(5),pauserAuthority:key(6)},treasuryDestination:key(10),referralVault:key(11),upgradeAuthority:key(12)});
}
test('devnet_restore_send_and_track_use_original_profile_and_refuse_other_ports_before_network',async()=>{
 const profile=configuredProfile(),f=await fixture(profile);await persistSignedOperation(f.journal,'operation',0,f.packet);
 const saved=f.get().packet;let calls=0;
 const foreign={...f.rpc,configuredProfile:configuredProfile('c'.repeat(64)),getGenesisHash:async()=>{calls++;return f.packet.genesisHash;},sendTransaction:async()=>{calls++;return f.packet.signature;},getSignatureStatus:async()=>{calls++;return null;},getTransaction:async()=>{calls++;return null;}};
 for(const configuredProfile of [undefined,foreign.configuredProfile,{...profile},new Proxy(profile,{})]) {
  const port={...foreign,configuredProfile} as any;
  await assert.rejects(()=>broadcastOperation(f.journal,port,'operation'));await assert.rejects(()=>reconcileOperation(f.journal,port,'operation'));
 }
 assert.equal(calls,0);assert.equal(f.get().packet,saved);
 await broadcastOperation(f.journal,{...f.rpc,configuredProfile:configuredProfile()} as any,'operation');
 await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN');assert.equal(f.get().packet,saved);assert.equal(f.sends.length,1);
 const original=f.get(),changed={...original,configuredProfile:{...(original as any).configuredProfile,elfSha256:'c'.repeat(64)}} as any;
 f.set(changed);await assert.rejects(()=>broadcastOperation(f.journal,f.rpc,'operation'));assert.equal(f.sends.length,1);
});
test('local_packet_cannot_implicitly_select_a_configured_devnet_port',async()=>{
 const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);let calls=0;
 const port={...f.rpc,configuredProfile:configuredProfile(),getGenesisHash:async()=>{calls++;return f.packet.genesisHash;}};
 await assert.rejects(()=>broadcastOperation(f.journal,port,'operation'));await assert.rejects(()=>reconcileOperation(f.journal,port,'operation'));
 assert.equal(calls,0);assert.equal(f.sends.length,0);
});
test('profile_swap_during_genesis_check_cannot_reach_send_or_status',async()=>{
 const f=await fixture(configuredProfile());await persistSignedOperation(f.journal,'operation',0,f.packet);let statusCalls=0;
 const port:any={...f.rpc,getGenesisHash:async()=>{port.configuredProfile=configuredProfile('c'.repeat(64));return f.packet.genesisHash;},getSignatureStatus:async()=>{statusCalls++;return null;}};
 await assert.rejects(()=>broadcastOperation(f.journal,port,'operation'));
 port.configuredProfile=configuredProfile();await assert.rejects(()=>reconcileOperation(f.journal,port,'operation'));
 assert.equal(f.sends.length,0);assert.equal(statusCalls,0);
});
test('signed_bytes_immutable_before_send',async()=>{
 const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);
 await broadcastOperation(f.journal,f.rpc,'operation');await broadcastOperation(f.journal,f.rpc,'operation');
 assert.equal(f.get().state,'RPCaccepted');assert.equal(f.sends.length,2);assert.deepEqual(f.sends[0],decodeBase64(f.packet.wireBase64));assert.deepEqual(f.sends[1],f.sends[0]);
 for(const field of ['packetSha256','payer','packet'] as const){const saved=f.get();f.set({...saved,[field]:field==='packet'?'{}':field==='payer'?key(8):'0'.repeat(64)});await assert.rejects(()=>broadcastOperation(f.journal,f.rpc,'operation'));f.set(saved);}assert.equal(f.sends.length,2);
 const saved=f.get(),wire=decodeBase64(f.packet.wireBase64);wire[10]=wire[10]!^1;
 const tampered=JSON.stringify({...f.packet,wireBase64:encodeBase64(wire),wireSha256:await hashBytes(wire)});
 f.set({...saved,packet:tampered,packetSha256:await hashBytes(new TextEncoder().encode(tampered))});await assert.rejects(()=>broadcastOperation(f.journal,f.rpc,'operation'));assert.equal(f.sends.length,2);f.set(saved);
});
test('reload_timeout_expiry_do_not_resign',async()=>{
 const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);
 f.rpc.sendTransaction=async()=>{throw Error('lost response');};await broadcastOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN');
 await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN');assert.equal(f.get().packet,JSON.stringify(f.packet));
 f.rpc.getGenesisHash=async()=>key(8);await assert.rejects(()=>broadcastOperation(f.journal,f.rpc,'operation'));await assert.rejects(()=>reconcileOperation(f.journal,f.rpc,'operation'));
});
test('failed_foreign_event_does_not_reconcile_success',async()=>{
 const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);
 f.status({commitment:'finalized',slot:'10',error:null});await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN');
 f.status({commitment:'finalized',slot:'10',error:'InstructionError'});await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'failed');
});
test('finalized_same_wire_receipt_is_execution_not_economic_proof',async()=>{
 const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN');f.status({commitment:'finalized',slot:'10',error:null});
 (f.rpc as OperationRpcPort & {getTransaction:Function}).getTransaction=async(sig:string,options:unknown)=>{assert.equal(sig,f.packet.signature);assert.deepEqual(options,{commitment:'finalized',encoding:'base64',maxSupportedTransactionVersion:0});return {slot:10n,blockTime:null,version:'legacy',transaction:[f.packet.wireBase64,'base64'],meta:{err:null,fee:1n,preBalances:[10n,0n],postBalances:[9n,0n],logMessages:null,rewards:null,innerInstructions:[]}};};
 await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'finalized');
});
test('durable_complete_and_readback_precede_any_send',async()=>{
 const f=await fixture();const commit=f.journal.commitSigned;let release!:()=>void,entered!:()=>void;
 const started=new Promise<void>(r=>entered=r),complete=new Promise<void>(r=>release=r);
 f.journal.commitSigned=async(...args)=>{entered();await complete;return commit(...args);};
 const pending=persistSignedOperation(f.journal,'operation',0,f.packet);await started;
 await assert.rejects(()=>broadcastOperation(f.journal,f.rpc,'operation'));assert.equal(f.sends.length,0);release();await pending;await broadcastOperation(f.journal,f.rpc,'operation');assert.equal(f.sends.length,1);
 const g=await fixture();g.journal.commitSigned=async(...args)=>{const result=await commitJournalSigned(g.get(),args[1],args[2],args[3]);return result;};
 await assert.rejects(()=>persistSignedOperation(g.journal,'operation',0,g.packet));assert.equal(g.sends.length,0);
});
test('wrong_signature_response_and_cas_race_retain_original_packet',async()=>{
 const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);const old=f.get().packet;
 f.rpc.sendTransaction=async()=>key(9);await broadcastOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN');assert.equal(f.get().packet,old);
 const transition=f.journal.transition;f.journal.transition=async(id,rev,state,status)=>{
  f.set(transitionJournal(f.get(),rev,'confirmed',{commitment:'confirmed',slot:'20',error:null}));return transition(id,rev,state,status);
 };
 f.rpc.sendTransaction=async()=>f.packet.signature;await broadcastOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'confirmed');assert.equal(f.get().packet,old);
});
test('failed_foreign_or_incomplete_execution_receipt_stays_unknown',async()=>{
 for(const kind of ['failed','foreign_wire','foreign_program','malformed_inner','incomplete','bad_slot','lookup']) {
  const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);f.status({commitment:'finalized',slot:'10',error:null});
  const receipt:any={slot:10n,blockTime:null,version:'legacy',transaction:[f.packet.wireBase64,'base64'],meta:{err:null,fee:1n,preBalances:[10n,0n],postBalances:[9n,0n],logMessages:null,rewards:null,innerInstructions:[]}};
  if(kind==='failed')receipt.meta.err={InstructionError:[0,'error']};
  if(kind==='foreign_wire')receipt.transaction[0]='AAAA';
  if(kind==='foreign_program')receipt.meta.innerInstructions=[{index:0,instructions:[{programIdIndex:0,accounts:[],data:'',stackHeight:2}]}];
  if(kind==='malformed_inner')receipt.meta.innerInstructions=[{index:99,instructions:[]}];
  if(kind==='incomplete')delete receipt.meta.fee;
  if(kind==='bad_slot')receipt.slot=Number.MAX_SAFE_INTEGER+1;
  if(kind==='lookup')receipt.meta.loadedAddresses={writable:[key(9)],readonly:[]};
  f.rpc.getTransaction=async()=>receipt;
  await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN',kind);
 }
});
test('processed_confirmed_unknown_then_finalized_error_are_distinct',async()=>{
 const f=await fixture();await persistSignedOperation(f.journal,'operation',0,f.packet);
 for(const commitment of ['processed','confirmed'] as const){f.status({commitment,slot:'20',error:null});await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,commitment);}
 f.status(null);await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'UNKNOWN');assert.equal(f.get().progress,'confirmed');
 f.status({commitment:'finalized',slot:'10',error:'InstructionError'});await reconcileOperation(f.journal,f.rpc,'operation');assert.equal(f.get().state,'failed');assert.equal(f.get().progress,'finalized');
});
