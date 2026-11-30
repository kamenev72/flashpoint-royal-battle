import {validateJournalRecord,type JournalPort,type JournalRecord,type JournalStatus,type JournalState} from './journal.js';
import {decodeBase64,hashBytes,verifyPersistedPacket,snapshotLifecycleBinding,type LifecyclePacketBinding,type PreparedOperation,type SignedPacket} from './transaction.js';
import {admitDevnetProfile,admitLocalRehearsalProfile,requireDevnetProfile,requireLifecycleProfile,type DevnetProfile,type LifecycleProfile} from './config.js';
export type LifecycleRelayIdentity=Readonly<{mode:'local-rehearsal'|'devnet';endpoint:string;genesisHash:string;profileIdentity:string;runId:string;intentId:string;preparationId:string}>;
/** Injected source adapter; it never signs, refreshes a lifetime or selects a cluster. */
export interface OperationRpcPort {
 readonly configuredProfile?:DevnetProfile;
 readonly lifecycleIdentity?:LifecycleRelayIdentity;
 getGenesisHash():Promise<string>;
 getTransaction?(signature:string,options:{commitment:'finalized';encoding:'base64';maxSupportedTransactionVersion:0}):Promise<unknown>;
 sendTransaction(wire:Uint8Array):Promise<string>;
 getSignatureStatus(signature:string,options:{searchTransactionHistory:true}):Promise<JournalStatus|null>;
}
type RelayMethods=Pick<OperationRpcPort,'getGenesisHash'|'getTransaction'|'sendTransaction'|'getSignatureStatus'>;
const lifecycleRelays=new WeakMap<OperationRpcPort,{readonly binding:string;readonly profileIdentity:string;readonly identity:LifecycleRelayIdentity}>();
/** Explicit relay adapter only. It captures existing methods; it builds no RPC or signer.
 * Native relay admission remains responsible for source/auth/role checks before send.
 */
export function createLifecycleRelayPort(profile:LifecycleProfile,input:LifecyclePacketBinding,adapter:RelayMethods):OperationRpcPort {
 const selected=requireLifecycleProfile(profile),binding=snapshotLifecycleBinding(input);
 const restored=binding.mode==='devnet'?admitDevnetProfile(binding.configuredProfile):admitLocalRehearsalProfile(binding.configuredProfile);
 if(selected.canonicalIdentity!==restored.canonicalIdentity)throw new Error('Lifecycle relay profile mismatch');
 if(!adapter||typeof adapter!=='object')throw new Error('Lifecycle relay methods required');
 const names=['getGenesisHash','sendTransaction','getSignatureStatus',...(Object.hasOwn(adapter,'getTransaction')?['getTransaction']:[])];
 const methods=Object.fromEntries(names.map(name=>{
  const descriptor=Object.getOwnPropertyDescriptor(adapter,name);
  if(!descriptor||!('value' in descriptor)||!descriptor.enumerable||typeof descriptor.value!=='function')throw new Error('Lifecycle relay method data required');
  return [name,descriptor.value];
 }));
 const identity=Object.freeze({mode:binding.mode,endpoint:binding.endpoint,genesisHash:selected.expectedGenesisHash,profileIdentity:selected.canonicalIdentity,runId:binding.runId,intentId:binding.intentId,preparationId:binding.preparationId});
 const port:OperationRpcPort=Object.freeze({
  lifecycleIdentity:identity,
  getGenesisHash:()=>methods.getGenesisHash!.call(adapter),
  sendTransaction:(wire:Uint8Array)=>methods.sendTransaction!.call(adapter,new Uint8Array(wire)),
  getSignatureStatus:(sig:string,options:{searchTransactionHistory:true})=>methods.getSignatureStatus!.call(adapter,sig,options),
  ...(methods.getTransaction?{getTransaction:(sig:string,options:{commitment:'finalized';encoding:'base64';maxSupportedTransactionVersion:0})=>methods.getTransaction!.call(adapter,sig,options)}:{}),
 });
 lifecycleRelays.set(port,Object.freeze({binding:JSON.stringify(binding),profileIdentity:selected.canonicalIdentity,identity}));
 return port;
}
function bound(record:JournalRecord,packet:SignedPacket):void {
 if(record.payer!==packet.payer||record.genesisHash!==packet.genesisHash||record.reviewFingerprint!==packet.reviewFingerprint||record.messageSha256!==packet.messageSha256)throw new Error('Journal packet identity mismatch');
 if(Boolean(record.configuredProfile)!==Boolean(packet.configuredProfile)||(record.configuredProfile&&packet.configuredProfile&&admitDevnetProfile(record.configuredProfile).canonicalIdentity!==admitDevnetProfile(packet.configuredProfile).canonicalIdentity))throw new Error('Journal configured profile mismatch');
 if(JSON.stringify(record.lifecycleBinding)!==JSON.stringify(packet.lifecycleBinding))throw new Error('Journal lifecycle preparation mismatch');
}
export async function readPersistedOperation(journal:JournalPort,id:string):Promise<{record:JournalRecord;packet:SignedPacket}> {
 const record=validateJournalRecord(await journal.get(id));
 if(record.id!==id||record.packet===null||record.packetSha256===null)throw new Error('No durable signed packet');
 if(await hashBytes(new TextEncoder().encode(record.packet))!==record.packetSha256)throw new Error('Journal packet digest mismatch');
 const packet=await verifyPersistedPacket(JSON.parse(record.packet) as SignedPacket);bound(record,packet);return {record,packet};
}
/** No caller-owned buffers survive verification; completion and readback precede send. */
export async function persistSignedOperation(journal:JournalPort,id:string,revision:number,input:SignedPacket):Promise<JournalRecord> {
 const packet=await verifyPersistedPacket(input);const serialized=JSON.stringify(packet),digest=await hashBytes(new TextEncoder().encode(serialized));
 const reserved=validateJournalRecord(await journal.get(id));
 if(reserved.id!==id||reserved.revision!==revision||reserved.state!=='reserved')throw new Error('Reservation changed');bound(reserved,packet);
 await journal.commitSigned(id,revision,serialized,digest);
 const persisted=await readPersistedOperation(journal,id);
 if(persisted.record.packet!==serialized||persisted.record.packetSha256!==digest)throw new Error('Durable commit mismatch');
 return persisted.record;
}
export function requireOperationRpcProfile(rpc:OperationRpcPort,packet:PreparedOperation):void {
 if(packet.packetVersion===3){
  const admitted=lifecycleRelays.get(rpc),binding=snapshotLifecycleBinding(packet.lifecycleBinding);
  if(!admitted||rpc.lifecycleIdentity!==admitted.identity||Object.hasOwn(rpc,'configuredProfile')||admitted.binding!==JSON.stringify(binding))throw new Error('Original checked lifecycle relay required');
  const restored=binding.mode==='devnet'?admitDevnetProfile(binding.configuredProfile):admitLocalRehearsalProfile(binding.configuredProfile);
  if(admitted.profileIdentity!==restored.canonicalIdentity)throw new Error('Lifecycle relay profile mismatch');
  return;
 }
 if(Object.hasOwn(rpc,'lifecycleIdentity')||lifecycleRelays.has(rpc)||packet.lifecycleBinding)throw new Error('Legacy packet cannot select lifecycle relay');
 if(packet.configuredProfile) {
  const descriptor=Object.getOwnPropertyDescriptor(rpc,'configuredProfile');
  if(!descriptor||!('value' in descriptor)||!descriptor.enumerable)throw new Error('RPC configured profile required');
  if(requireDevnetProfile(descriptor.value).canonicalIdentity!==admitDevnetProfile(packet.configuredProfile).canonicalIdentity)throw new Error('RPC configured profile mismatch');
 } else if(Object.hasOwn(rpc,'configuredProfile'))throw new Error('Local packet cannot select configured devnet RPC');
}
export async function requireOperationGenesis(rpc:OperationRpcPort,packet:SignedPacket):Promise<void> {
 requireOperationRpcProfile(rpc,packet);
 if(await rpc.getGenesisHash()!==packet.genesisHash)throw new Error('RPC genesis mismatch');
 requireOperationRpcProfile(rpc,packet);
}
/** A CAS race preserves a competing observation; it never fabricates a failure. */
export async function observeOperation(journal:JournalPort,record:JournalRecord,state:JournalState,status:JournalStatus|null=null):Promise<JournalRecord> {
 try{return validateJournalRecord(await journal.transition(record.id,record.revision,state,status));}
 catch(error){const latest=(await readPersistedOperation(journal,record.id)).record;
  if(latest.packet!==record.packet||latest.packetSha256!==record.packetSha256)throw new Error('Immutable packet changed');
  if(latest.revision!==record.revision)return latest;
  throw error;
 }
}
/** Explicit send/resend of an existing id only, with a fresh copy of exactly old bytes. */
export async function broadcastOperation(journal:JournalPort,rpc:OperationRpcPort,id:string):Promise<JournalRecord> {
 const {record,packet}=await readPersistedOperation(journal,id);
 if(record.state==='finalized'||record.state==='failed')throw new Error('Terminal operation cannot broadcast');
 await requireOperationGenesis(rpc,packet);
 requireOperationRpcProfile(rpc,packet);
 let accepted=false;
 try{accepted=await rpc.sendTransaction(decodeBase64(packet.wireBase64))===packet.signature;}catch{/* Lost response proves no absence. */}
 // Acceptance is lower than an existing chain observation and cannot downgrade it.
 if(accepted&&['processed','confirmed'].includes(record.progress))return record;
 return observeOperation(journal,record,accepted?'RPCaccepted':'UNKNOWN');
}
