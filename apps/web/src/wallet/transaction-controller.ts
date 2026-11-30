import {
 broadcastOperation, persistSignedOperation, reconcileOperation, signReviewedOperation,
 admitDevnetProfile, captureOperationIdentity, lifecycleIdentityMatches, requireOperationRpcProfile, validateJournalRecord, verifyPreparedOperation,
 type JournalPort, type JournalRecord, type OperationIdentity, type OperationRpcPort,
 type PreparedOperation, type SignOnlyWallet,
} from '@flashpoint/client';

type ControllerOptions = {
 journal:JournalPort;
 rpc:OperationRpcPort;
 getIdentity:()=>OperationIdentity|null;
 getWallet:()=>SignOnlyWallet|null;
};
type Submission = {id:string;scope:string;prepared:PreparedOperation};

/** Durable operation ownership is the journal's atomic reservation, never session state. */
export function createTransactionController({journal,rpc,getIdentity,getWallet}:ControllerOptions) {
 return {
  async submit(input:Submission):Promise<JournalRecord> {
   // Capture caller-owned metadata synchronously, before verification or port awaits.
   const {id,scope}=input;
   const captured=input.prepared;
   const sourceIdentity=getIdentity();
   if(!sourceIdentity)throw new Error('Active operation identity required');
   const identity=captureOperationIdentity(sourceIdentity);
   const wallet=getWallet();
   const walletAddress=wallet?.address;
   function requireLive():void {
    const source=getIdentity(),live=source?captureOperationIdentity(source):null,selected=getWallet();
    if(!live||source!==sourceIdentity||live.payer!==identity.payer||live.genesisHash!==identity.genesisHash||live.reviewFingerprint!==identity.reviewFingerprint||live.devnetProfile?.canonicalIdentity!==identity.devnetProfile?.canonicalIdentity||!lifecycleIdentityMatches(live,identity)||selected!==wallet||selected?.address!==walletAddress)
     throw new Error('Wallet identity or review changed');
   }
   // The transaction owner snapshots every packet field before its first await.
   const prepared=await verifyPreparedOperation(captured,identity);
   requireLive();
   requireOperationRpcProfile(rpc,prepared);
   const binding={id,scope,payer:identity.payer,genesisHash:identity.genesisHash,reviewFingerprint:identity.reviewFingerprint,messageSha256:prepared.messageSha256,...(prepared.configuredProfile?{configuredProfile:prepared.configuredProfile}:{}),...(prepared.lifecycleBinding?{lifecycleBinding:prepared.lifecycleBinding}:{})};
   const reservation=await journal.reserve(binding);
   if(!reservation||typeof reservation.created!=='boolean')throw new Error('Invalid journal reservation');
   const record=validateJournalRecord(reservation.record);
   for(const key of ['id','scope','payer','genesisHash','reviewFingerprint','messageSha256'] as const)
    if(record[key]!==binding[key])throw new Error('Journal reservation binding mismatch');
   if(Boolean(record.configuredProfile)!==Boolean(binding.configuredProfile)||(record.configuredProfile&&binding.configuredProfile&&admitDevnetProfile(record.configuredProfile).canonicalIdentity!==admitDevnetProfile(binding.configuredProfile).canonicalIdentity))throw new Error('Journal reservation profile mismatch');
   if(JSON.stringify(record.lifecycleBinding)!==JSON.stringify(binding.lifecycleBinding))throw new Error('Journal reservation lifecycle mismatch');
   // An existing id is not permission to prompt, even if its creator disappeared.
   if(!reservation.created)return record;
   if(record.revision!==0||record.state!=='reserved'||record.progress!=='reserved')throw new Error('Invalid new reservation');
   requireLive();
   if(!wallet||typeof wallet.signTransaction!=='function')throw new Error('signTransaction capability required');
   const signed=await signReviewedOperation(wallet,prepared,identity);
   requireLive();
   await persistSignedOperation(journal,id,record.revision,signed);
   return broadcastOperation(journal,rpc,id);
  },
  async track(id:string):Promise<JournalRecord> {
   const record=validateJournalRecord(await journal.get(id));
   if(record.id!==id)throw new Error('Journal id mismatch');
   if(record.packet===null)return record;
   return reconcileOperation(journal,rpc,id);
  },
  async resend(id:string):Promise<JournalRecord> {
   return broadcastOperation(journal,rpc,id);
  },
 };
}
