import {getCompiledTransactionMessageDecoder,getBase58Encoder} from '@solana/kit';
import type {SignedPacket} from './transaction.js';
import {decodeBase64} from './transaction.js';
import type {JournalPort,JournalRecord} from './journal.js';
import {readPersistedOperation,requireOperationGenesis,requireOperationRpcProfile,observeOperation,type OperationRpcPort} from './sender.js';
/** Tracking survives logout/reload: only original persisted signature/genesis are queried. */
export async function reconcileOperation(journal:JournalPort,rpc:OperationRpcPort,id:string):Promise<JournalRecord> {
 const {record,packet}=await readPersistedOperation(journal,id);
 await requireOperationGenesis(rpc,packet);
 if(record.state==='finalized'||record.state==='failed')return record;
 requireOperationRpcProfile(rpc,packet);
 let status;
 try{status=await rpc.getSignatureStatus(packet.signature,{searchTransactionHistory:true});}
 catch{return observeOperation(journal,record,'UNKNOWN');}
 if(status===null)return observeOperation(journal,record,'UNKNOWN');
 if(status.commitment==='finalized') {
  if(status.error!==null)return observeOperation(journal,record,'failed',status);
  if(rpc.getTransaction) {
   requireOperationRpcProfile(rpc,packet);
   try{const receipt=await rpc.getTransaction(packet.signature,{commitment:'finalized',encoding:'base64',maxSupportedTransactionVersion:0});
    const slot=executionReceiptSlot(receipt,packet);
    if(slot!==null&&slot===status.slot)return observeOperation(journal,record,'finalized',{commitment:'finalized',slot,error:null});
   }catch{/* Missing or ambiguous execution proof never authorizes re-signing. */}
  }
  return observeOperation(journal,record,'UNKNOWN');
 }
 return observeOperation(journal,record,status.commitment,status);
}

function plain(value:unknown):value is Record<string,unknown> {
 return value!==null&&typeof value==='object'&&!Array.isArray(value)&&(Object.getPrototypeOf(value)===Object.prototype||Object.getPrototypeOf(value)===null);
}
function u64(value:unknown):string|null {
 if(typeof value==='number'&&!Number.isSafeInteger(value))return null;
 if(!['number','bigint','string'].includes(typeof value))return null;
 const s=String(value);return /^(0|[1-9][0-9]{0,19})$/.test(s)&&BigInt(s)<=18446744073709551615n?s:null;
}
/** Native getTransaction base64 projection, not an economic/event authentication claim.
 * Shape follows @solana/rpc-api getTransaction and transaction-meta declarations.
 * Lookup tables require a future source-owned resolution contract and fail closed here.
 */
function executionReceiptSlot(receipt:unknown,packet:SignedPacket):string|null {
 try {
  if(!plain(receipt)||!plain(receipt.meta))return null;
  const slot=u64(receipt.slot);if(slot===null)return null;
  if(receipt.blockTime!==null&&(typeof receipt.blockTime!=='bigint'&&!(typeof receipt.blockTime==='number'&&Number.isSafeInteger(receipt.blockTime))))return null;
  const tx=receipt.transaction;
  if(!Array.isArray(tx)||tx.length!==2||tx[1]!=='base64'||tx[0]!==packet.wireBase64)return null;
  decodeBase64(tx[0]);
  const message=getCompiledTransactionMessageDecoder().decode(decodeBase64(packet.messageBase64));
  if(message.version!=='legacy'&&message.version!==0)return null;
  if(receipt.version!==message.version)return null;
  if(message.version===0&&(message.addressTableLookups?.length??0)>0)return null;
  const meta=receipt.meta,keys=message.staticAccounts;
  if(meta.err!==null||u64(meta.fee)===null)return null;
  for(const name of ['preBalances','postBalances']) {
   const balances=meta[name];if(!Array.isArray(balances)||balances.length!==keys.length||balances.some(b=>u64(b)===null))return null;
  }
  if(meta.logMessages!==null&&(!Array.isArray(meta.logMessages)||meta.logMessages.length>1024||meta.logMessages.some(l=>typeof l!=='string'||l.length>4096)))return null;
  if(meta.rewards!==null&&(!Array.isArray(meta.rewards)||meta.rewards.length>keys.length))return null;
  if(meta.loadedAddresses!==undefined) {
   const loaded=meta.loadedAddresses;if(!plain(loaded)||!Array.isArray(loaded.readonly)||loaded.readonly.length||!Array.isArray(loaded.writable)||loaded.writable.length)return null;
  }
  const allowed=new Set<string>(message.instructions.map(i=>keys[i.programAddressIndex]!));
  allowed.add(packet.programAddress);allowed.add('11111111111111111111111111111111');allowed.add('TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA');
  const inner=meta.innerInstructions;
  if(inner!==undefined&&inner!==null) {
   if(!Array.isArray(inner)||inner.length>message.instructions.length)return null;
   const parents=new Set<number>();let count=0;
   for(const group of inner) {
    if(!plain(group)||!Number.isInteger(group.index)||Number(group.index)<0||Number(group.index)>=message.instructions.length||parents.has(Number(group.index))||!Array.isArray(group.instructions))return null;
    parents.add(Number(group.index));
    for(const instruction of group.instructions) {
     if(++count>1024||!plain(instruction)||!Number.isInteger(instruction.programIdIndex)||Number(instruction.programIdIndex)<0||Number(instruction.programIdIndex)>=keys.length||!allowed.has(keys[Number(instruction.programIdIndex)]!))return null;
     if(!Array.isArray(instruction.accounts)||instruction.accounts.length>256||instruction.accounts.some(i=>!Number.isInteger(i)||i<0||i>=keys.length))return null;
     if(typeof instruction.data!=='string'||instruction.data.length>2048||!/^[1-9A-HJ-NP-Za-km-z]*$/.test(instruction.data))return null;
     getBase58Encoder().encode(instruction.data);
     if(instruction.stackHeight!==null&&instruction.stackHeight!==undefined&&(!Number.isInteger(instruction.stackHeight)||Number(instruction.stackHeight)<2||Number(instruction.stackHeight)>64))return null;
    }
   }
  }
  if(meta.returnData!==undefined) {
   const returned=meta.returnData;if(!plain(returned)||typeof returned.programId!=='string'||!allowed.has(returned.programId)||!Array.isArray(returned.data)||returned.data.length!==2||returned.data[1]!=='base64'||typeof returned.data[0]!=='string')return null;
   // Empty return data is valid; nonempty data uses the shared canonical decoder.
   if(returned.data[0])decodeBase64(returned.data[0]);
  }
  return slot;
 }catch{return null;}
}
