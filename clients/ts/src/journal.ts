import { address } from '@solana/kit';
import {admitDevnetProfile,type DevnetProfileInput} from './config.js';
import {snapshotConfiguredProfile,snapshotLifecycleBinding,validateSignedPacketStructure,type LifecyclePacketBinding} from './transaction.js';
export type JournalIdentity = {readonly id:string;readonly scope:string;readonly payer:string;readonly genesisHash:string;readonly reviewFingerprint:string;readonly messageSha256:string;readonly configuredProfile?:DevnetProfileInput;readonly lifecycleBinding?:LifecyclePacketBinding};
export type JournalState = 'reserved'|'signed'|'RPCaccepted'|'processed'|'confirmed'|'finalized'|'failed'|'UNKNOWN';
export type JournalStatus = {readonly commitment:'processed'|'confirmed'|'finalized';readonly slot:string;readonly error:string|null};
export type JournalRecord = JournalIdentity & {readonly schema:'flashpoint-journal';readonly version:1|2|3;readonly revision:number;readonly state:JournalState;readonly progress:'reserved'|'signed'|'RPCaccepted'|'processed'|'confirmed'|'finalized';readonly packet:string|null;readonly packetSha256:string|null;readonly status:JournalStatus|null};
export type JournalReservation = {readonly record:JournalRecord;readonly created:boolean};
export function reserveJournalAdmission(identity:JournalIdentity,existing:readonly JournalRecord[]):JournalReservation {
 const record=reserveJournal(identity,existing);
 return Object.freeze({record,created:!existing.some(row=>row.id===record.id)});
}
/** Implementations resolve mutations only after the durable transaction completes. */
export interface JournalPort {
 reserve(identity:JournalIdentity):Promise<JournalReservation>;
 get(id:string):Promise<JournalRecord|null>;
 list(filter?:{scope?:string;payer?:string}):Promise<readonly JournalRecord[]>;
 commitSigned(id:string,expectedRevision:number,packet:string,packetSha256:string):Promise<JournalRecord>;
 transition(id:string,expectedRevision:number,state:JournalState,status?:JournalStatus|null):Promise<JournalRecord>;
}
const identityKeys=['id','scope','payer','genesisHash','reviewFingerprint','messageSha256'] as const;
const recordKeys=[...identityKeys,'schema','version','revision','state','progress','packet','packetSha256','status'];
const progressStates=['reserved','signed','RPCaccepted','processed','confirmed','finalized'] as const;
function requireValue(ok:unknown):asserts ok {if(!ok)throw new Error('invalid journal operation');}
function object(value:unknown,keys:readonly string[]):Record<string,unknown> {
 requireValue(value!==null && typeof value==='object' && !Array.isArray(value));
 requireValue(Object.getPrototypeOf(value)===Object.prototype || Object.getPrototypeOf(value)===null);
 const descriptors=Object.getOwnPropertyDescriptors(value);requireValue(Reflect.ownKeys(descriptors).length===keys.length && keys.every(k=>Object.hasOwn(descriptors,k)&&'value' in descriptors[k]!&&descriptors[k]!.enumerable));
 return Object.fromEntries(keys.map(k=>[k,descriptors[k]!.value]));
}
function text(value:unknown,pattern:RegExp):value is string {return typeof value==='string' && pattern.test(value);}
function hash(value:unknown):value is string {return text(value,/^[a-f0-9]{64}$/);}
function validateIdentity(value:unknown):JournalIdentity {
 const configured=value!==null&&typeof value==='object'&&Object.hasOwn(value,'configuredProfile');
 const lifecycle=value!==null&&typeof value==='object'&&Object.hasOwn(value,'lifecycleBinding');
 requireValue(!(configured&&lifecycle));
 const v=object(value,[...identityKeys,...(configured?['configuredProfile']:[]),...(lifecycle?['lifecycleBinding']:[])]);
 requireValue(text(v.id,/^[A-Za-z0-9_-]{1,128}$/)&&text(v.scope,/^[A-Za-z0-9_-]{1,128}$/));
 for(const key of ['payer','genesisHash']) {
  requireValue(text(v[key],/^[1-9A-HJ-NP-Za-km-z]{32,44}$/));
  address(v[key] as string);
 }
 requireValue(hash(v.reviewFingerprint)&&hash(v.messageSha256));
 const profile=configured?snapshotConfiguredProfile(v.configuredProfile):undefined;
 const binding=lifecycle?snapshotLifecycleBinding(v.lifecycleBinding):undefined;
 if(profile)requireValue(v.genesisHash===profile.expectedGenesisHash);
 if(binding)requireValue(v.genesisHash===binding.configuredProfile.expectedGenesisHash&&v.messageSha256===binding.expectedMessageSha256&&binding.originalIntent.required_wallets.includes(v.payer as string));
 return Object.freeze({...v,...(profile?{configuredProfile:profile}:{}),...(binding?{lifecycleBinding:binding}:{})}) as JournalIdentity;
}
function validateStatus(value:unknown):JournalStatus {
 const v=object(value,['commitment','slot','error']);
 requireValue(['processed','confirmed','finalized'].includes(v.commitment as string));
 requireValue(text(v.slot,/^(0|[1-9][0-9]{0,19})$/)&&BigInt(v.slot)<=18446744073709551615n);
 requireValue(v.error===null || text(v.error,/^[\x20-\x7e]{1,256}$/));return Object.freeze({...v}) as JournalStatus;
}
function validatePacket(packet:unknown,digest:unknown,identity:JournalIdentity):void {
 requireValue(typeof packet==='string'&&packet.length>0&&packet.length<=32768&&hash(digest));
 let parsed:unknown;try{parsed=JSON.parse(packet);}catch{throw new Error('invalid journal packet');}
 requireValue(parsed!==null&&typeof parsed==='object'&&!Array.isArray(parsed));
 const p=parsed as Record<string,unknown>;
 if(identity.lifecycleBinding){
  requireValue(p.packetVersion===3&&!Object.hasOwn(p,'configuredProfile')&&Object.hasOwn(p,'lifecycleBinding'));
  const original=validateSignedPacketStructure(p),binding=original.lifecycleBinding!;
  requireValue(JSON.stringify(binding)===JSON.stringify(identity.lifecycleBinding));
  requireValue(p.payer===identity.payer&&p.genesisHash===identity.genesisHash&&p.reviewFingerprint===identity.reviewFingerprint&&p.messageSha256===identity.messageSha256&&p.messageSha256===binding.expectedMessageSha256&&p.programAddress===binding.configuredProfile.programAddress&&p.blockhash===binding.blockhash&&p.lastValidBlockHeight===binding.lastValidBlockHeight);
 } else if(identity.configuredProfile) {
  requireValue(p.packetVersion===2&&Object.hasOwn(p,'configuredProfile'));
  requireValue(admitDevnetProfile(snapshotConfiguredProfile(p.configuredProfile)).canonicalIdentity===admitDevnetProfile(identity.configuredProfile).canonicalIdentity);
 } else requireValue(!Object.hasOwn(p,'configuredProfile')&&!Object.hasOwn(p,'packetVersion')&&!Object.hasOwn(p,'lifecycleBinding'));
}
function rank(progress:JournalRecord['progress']):number {return progressStates.indexOf(progress);}
function terminal(record:JournalRecord):boolean {return record.state==='finalized'||record.state==='failed';}
export function validateJournalRecord(value:unknown):JournalRecord {
 const configured=value!==null&&typeof value==='object'&&Object.hasOwn(value,'configuredProfile');
 const lifecycle=value!==null&&typeof value==='object'&&Object.hasOwn(value,'lifecycleBinding');
 const keys=[...identityKeys,...(configured?['configuredProfile']:[]),...(lifecycle?['lifecycleBinding']:[])];
 const v=object(value,[...recordKeys,...(configured?['configuredProfile']:[]),...(lifecycle?['lifecycleBinding']:[])]);const identity=validateIdentity(Object.fromEntries(keys.map(k=>[k,v[k]])));
 const version=identity.lifecycleBinding?3:identity.configuredProfile?2:1;
 requireValue(v.schema==='flashpoint-journal'&&v.version===version&&Number.isSafeInteger(v.revision)&&Number(v.revision)>=0);
 requireValue(progressStates.includes(v.progress as JournalRecord['progress']));
 requireValue([...progressStates,'UNKNOWN','failed'].includes(v.state as JournalState));
 const progress=v.progress as JournalRecord['progress'];const state=v.state as JournalState;
 requireValue(state==='UNKNOWN'||state==='failed'||state===progress);
 if(progress==='reserved')requireValue(v.packet===null&&v.packetSha256===null);else validatePacket(v.packet,v.packetSha256,identity);
 const status=v.status===null?null:validateStatus(v.status);
 if(rank(progress)>=3){requireValue(status!==null&&status.commitment===progress);}
 else requireValue(status===null);
 if(state==='failed')requireValue(progress==='finalized'&&status?.error!==null);
 if(state==='finalized')requireValue(status?.error===null);
 requireValue(!(state==='UNKNOWN'&&progress==='finalized'));
 return Object.freeze({...identity,schema:'flashpoint-journal',version,revision:Number(v.revision),state,progress,packet:v.packet as string|null,packetSha256:v.packetSha256 as string|null,status});
}
export function journalSnapshot(record:JournalRecord):JournalRecord {return validateJournalRecord(record);}
export function reserveJournal(identity:JournalIdentity,existing:readonly JournalRecord[]):JournalRecord {
 const i=validateIdentity(identity);const records=existing.map(validateJournalRecord);
 const same=records.find(r=>r.id===i.id);
 if(same){requireValue(identityKeys.every(k=>same[k]===i[k]));requireValue(Boolean(same.configuredProfile)===Boolean(i.configuredProfile));if(same.configuredProfile&&i.configuredProfile)requireValue(admitDevnetProfile(same.configuredProfile).canonicalIdentity===admitDevnetProfile(i.configuredProfile).canonicalIdentity);requireValue(JSON.stringify(same.lifecycleBinding)===JSON.stringify(i.lifecycleBinding));return same;}
 requireValue(!records.some(r=>r.scope===i.scope&&!terminal(r)));
 return validateJournalRecord({...i,schema:'flashpoint-journal',version:i.lifecycleBinding?3:i.configuredProfile?2:1,revision:0,state:'reserved',progress:'reserved',packet:null,packetSha256:null,status:null});
}
function cas(record:JournalRecord,revision:number):JournalRecord {
 const r=validateJournalRecord(record);requireValue(Number.isSafeInteger(revision)&&revision===r.revision&&revision<Number.MAX_SAFE_INTEGER&&!terminal(r));return r;
}
export function commitJournalSigned(record:JournalRecord,revision:number,packet:string,digest:string):JournalRecord {
 const r=cas(record,revision);requireValue(r.state==='reserved'&&r.packet===null);validatePacket(packet,digest,r);
 return validateJournalRecord({...r,revision:r.revision+1,state:'signed',progress:'signed',packet,packetSha256:digest});
}
export function transitionJournal(record:JournalRecord,revision:number,state:JournalState,status:JournalStatus|null=null):JournalRecord {
 const r=cas(record,revision);
 requireValue(state!=='reserved'&&state!=='signed');
 if(state==='UNKNOWN'){requireValue(status===null);return validateJournalRecord({...r,revision:r.revision+1,state});}
 requireValue(r.packet!==null);
 const progress=state==='failed'?'finalized':state;
 requireValue(progressStates.includes(progress as JournalRecord['progress'])&&rank(progress as JournalRecord['progress'])>=rank(r.progress));
 const next=status===null?null:validateStatus(status);
 // A stronger commitment can identify an earlier execution on the surviving fork.
 if(r.status&&next&&rank(progress as JournalRecord['progress'])===rank(r.progress))requireValue(BigInt(next.slot)>=BigInt(r.status.slot));
 return validateJournalRecord({...r,revision:r.revision+1,state,progress,status:next});
}
