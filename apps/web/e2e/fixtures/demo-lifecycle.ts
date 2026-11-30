import {address,getBase58Decoder,getCompiledTransactionMessageDecoder,getCompiledTransactionMessageEncoder,getTransactionDecoder,getTransactionEncoder,type Address} from '@solana/kit';
import {admitLocalRehearsalProfile,commitJournalSigned,decodeBase64,hashBytes,reserveJournalAdmission,transitionJournal,type DemoLifecycleIntent,type DemoLifecyclePreparation,type DemoRunState,type JournalPort,type JournalRecord,type JournalStatus,type LifecycleProfile,type WalletAuthClient} from '@flashpoint/client';
import corpus from '../../../../clients/ts/tests/fixtures/fp005-lifecycle-messages.json';
import {createAuthController,type SignMessageWallet} from '../../src/wallet/auth-controller';
import type {MandatoryDebitsRequest,MandatoryDebitsResponse} from '../../src/purchases/purchase-admission';
import {createDemoLifecycleController} from '../../src/demo/lifecycle-controller';

// Sole simulated fixture owner shared by unit and real-browser consumers.
// No private file, provider, bank admission or actual wallet-auth is involved.
const TOKEN='AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8',API='http://127.0.0.1:9911';
const hexBytes=(value:string)=>Uint8Array.from(value.match(/../g)!,byte=>parseInt(byte,16));
export type DemoFixtureBindings=Readonly<{kind:string;price:string;payer:string;pins:unknown;original:DemoLifecycleIntent;preparation:DemoLifecyclePreparation;run:DemoRunState}>;
export type DemoFixtureOptions=Readonly<{journal?:JournalPort;publicBindings?:DemoFixtureBindings;computeUnitPriceMicroLamports?:string;wallet?:'absent'|'refusing';viewer?:boolean;anonymous?:boolean}>;

export async function fixture(kind='create_then_pause',override:DemoFixtureOptions={}){
 const price=override.publicBindings?.price??override.computeUnitPriceMicroLamports??'0';
 const vector=corpus.vectors.find(v=>v.id===kind+'-cu-price-'+price);
 if(!vector)throw Error('Public native lifecycle vector missing');
 // A new non-extractable private key exists only in the first live fixture closure.
 // Reload/other tabs receive public bindings and never recreate that signer.
 const pair=override.publicBindings?null:await crypto.subtle.generateKey({name:'Ed25519'},false,['sign','verify']);
 const payer=override.publicBindings?address(override.publicBindings.payer):address(getBase58Decoder().decode(new Uint8Array(await crypto.subtle.exportKey('raw',pair!.publicKey))));
 const pins=override.publicBindings?structuredClone(override.publicBindings.pins):{...structuredClone(vector.expectedLifecycleProfile),roles:{admin:payer,creatorAuthority:payer,resolverAuthority:payer,pauserAuthority:payer}};
 const profile=admitLocalRehearsalProfile(pins);
 let selectedProfile:LifecycleProfile|null=profile,time=1700000000n,signs=0;
 let signWait:Promise<void>|undefined,commitWait:Promise<void>|undefined,reserveWait:Promise<void>|undefined;
 const events:string[]=[],rows=new Map<string,JournalRecord>();
 const memoryJournal:JournalPort={async reserve(binding){const result=reserveJournalAdmission(binding,[...rows.values()]);rows.set(binding.id,result.record);events.push('reserve');if(reserveWait)await reserveWait;return result;},async get(id){events.push('readback');return rows.get(id)??null;},async list(){return [...rows.values()];},async commitSigned(id,revision,packet,digest){events.push('commit-start');if(commitWait)await commitWait;const record=commitJournalSigned(rows.get(id)!,revision,packet,digest);rows.set(id,record);events.push('durable');return record;},async transition(id,revision,state,status){const record=transitionJournal(rows.get(id)!,revision,state,status);rows.set(id,record);return record;}};
 const baseJournal=override.journal??memoryJournal;
 const journal:JournalPort=override.journal?{
  async reserve(binding){const result=await baseJournal.reserve(binding);events.push('reserve');if(reserveWait)await reserveWait;return result;},
  async get(id){events.push('readback');return baseJournal.get(id);},list:()=>baseJournal.list(),
  async commitSigned(id,revision,packet,digest){events.push('commit-start');if(commitWait)await commitWait;const record=await baseJournal.commitSigned(id,revision,packet,digest);events.push('durable');return record;},
  transition:(id,revision,state,status)=>baseJournal.transition(id,revision,state,status),
 }:memoryJournal;
 let selectedWallet:{address:Address;signTransaction:(wire:Uint8Array)=>Promise<Uint8Array>}|null={address:payer,async signTransaction(wire){signs++;events.push('wallet');if(signWait)await signWait;if(!pair)throw Error('Original signer unavailable in this tab');const transaction=getTransactionDecoder().decode(wire);const signature=new Uint8Array(await crypto.subtle.sign('Ed25519',pair!.privateKey,new Uint8Array(transaction.messageBytes)));return new Uint8Array(getTransactionEncoder().encode({...transaction,signatures:{[payer]:signature}} as any));}};
 if((override.publicBindings&&override.wallet!=='refusing')||override.wallet==='absent')selectedWallet=null;
 const authPayer=override.viewer?address(profile.programAddress):payer;
 // Deliberately simulated auth: it is never wallet-auth/runtime evidence.
 const authWallet:SignMessageWallet={address:authPayer,async signMessage(message){return {account:authPayer,signedMessage:new Uint8Array(message),signature:new Uint8Array(64).fill(7),signatureType:'ed25519'};}};
 const tokenBinding=await hashBytes(new TextEncoder().encode(TOKEN));
 const authClient:WalletAuthClient={async challenge(){return {schema_version:1,challenge_id:'a'.repeat(64),wallet:authPayer,domain:'127.0.0.1:4173',audience:'flashpoint-local-wallet-auth-v1',origin:'http://127.0.0.1:4173',genesis:profile.expectedGenesisHash,program:profile.programAddress,issued_at:String(time),expires_at:String(time+300n),resources:['profile','privacy','x'],message:'Synthetic checked challenge'};},async verify(){return {schema_version:1,token:TOKEN,wallet:authPayer,session_binding:tokenBinding,session_version:'1',expires_at:String(time+3600n),resources:['profile','privacy','x']};},async logout(){return {schema_version:1,logged_out:true};}};
 const auth=createAuthController({client:authClient,getWallet:()=>override.publicBindings||override.viewer?authWallet:selectedWallet?.address===payer?authWallet:null,now:()=>time});
 if(!override.anonymous)await auth.login();
 // Independent native Message template is a test oracle only. Only its sole signer
 // prefix changes to the RAM public key; production receives typed preparation.
 const template=getCompiledTransactionMessageDecoder().decode(hexBytes(vector.message_hex));
 if(template.header.numSignerAccounts!==1)throw Error('Native vector requires exactly one signer');
 const message=getCompiledTransactionMessageEncoder().encode({...template,staticAccounts:[payer,...template.staticAccounts.slice(1)]});
 const original=override.publicBindings?structuredClone(override.publicBindings.original):{...structuredClone(vector.originalIntent),required_wallets:[payer]} as DemoLifecycleIntent;
 const preparation=override.publicBindings?structuredClone(override.publicBindings.preparation):{...structuredClone(vector.nativePreparation),operator_wallet:payer,required_wallets:[payer],original_intent:original,expected_message_sha256:await hashBytes(message)} as DemoLifecyclePreparation;
 let run:any={schema_version:1,label:'reconstruction',run_id:'1',match_id:'eng-arg-2026',source_digest:preparation.source_digest,fixture_id:'91',profile_digest:preparation.profile_digest,genesis:profile.expectedGenesisHash,program:profile.programAddress,operator_wallet:payer,consent_version:1,start_ms:'1700000000000',cursor:'4',context_slot:'101',config_seq:'1',projection_digest:original.basis.projection_digest,intents:[original]};
 if(override.publicBindings)run=structuredClone(override.publicBindings.run);
 let nativeStatus:any={schema_version:1,label:'reconstruction',preparation,signature:null,wire_sha256:null,transport:'Planned',attempted:false,accounts_satisfied:false,observation_context_slot:'101',persisted_source_eligible:true};
 let submitRefusal:'source'|'height'|null=null,transportExecutions=0;
 const calls:{url:string;method:string;body:any;authorization:string|null}[]=[],debRequests:MandatoryDebitsRequest[]=[];
 let fetchHook:((url:string)=>Promise<void>)|undefined,debitHook:((response:MandatoryDebitsResponse)=>void)|undefined,debitWait:Promise<void>|undefined;
 const fetcher:typeof fetch=async(url,options)=>{
  const target=String(url),method=options?.method??'GET',body=options?.body?JSON.parse(String(options.body)):null;
  calls.push({url:target,method,body,authorization:new Headers(options?.headers).get('authorization')});
  if(fetchHook)await fetchHook(target);
  if(target.endsWith('/catalog'))return Response.json({schema_version:1,items:[{match_id:run.match_id,date:'2026-07-15',source_id:7,source_digest:run.source_digest,label:'England vs Argentina',evidence_class:'tracking-only',timing:'model'}]});
  if(target.endsWith('/prepare'))return Response.json(preparation);
  if(target.endsWith('/submit')){
   events.push('backend-submit');
   // The fake native transport models its final source/HEIGHT refusal only.
   // This is not execution of the real backend or a source-admission proof.
   if(submitRefusal)return Response.json({error:'Simulated final '+submitRefusal+' refusal'},{status:409});
   transportExecutions++;const tx=getTransactionDecoder().decode(decodeBase64(body.wire_base64));
   nativeStatus={...nativeStatus,signature:getBase58Decoder().decode(tx.signatures[payer]!),wire_sha256:await hashBytes(decodeBase64(body.wire_base64)),transport:'Unknown',attempted:true};
   return Response.json(nativeStatus);
  }
  if(/\/intents\//.test(target))return Response.json(nativeStatus);
  if(target.endsWith('/advance')){run={...run,cursor:body.through_seq,context_slot:'102',projection_digest:'a'.repeat(64)};return Response.json(run);}
  if(target.endsWith('/v1/demo/runs')&&method==='POST')return Response.json({...run,cursor:'0',projection_digest:null,intents:[]});
  return Response.json(run);
 };
 const getMandatoryDebits=async(request:MandatoryDebitsRequest):Promise<MandatoryDebitsResponse>=>{
  debRequests.push(structuredClone(request));
  const response:MandatoryDebitsResponse={messageSha256:request.messageSha256,payer:request.payer,genesis:request.genesis,fee:{contextSlot:request.minContextSlot,value:5000n},accounts:{contextSlot:request.minContextSlot,payerLamports:10000000n,rentAccounts:request.rentAccounts.map(account=>({...account,exists:false,owner:null,executable:false,dataLength:0,lamports:0n,rentMinimum:20000n}))}};
  debitHook?.(response);if(debitWait)await debitWait;return response;
 };
 let status:JournalStatus|null=null,receipt:unknown=null,height:unknown=104n,finalizedSlot:unknown=102n,genesis:string=profile.expectedGenesisHash;
 let readinessHook:(()=>void|Promise<void>)|undefined;const reads:string[]=[];
 const chain={async getGenesisHash(){reads.push('genesis');return genesis;},async getLifecycleReadiness(minContextSlot:bigint){reads.push('readiness:'+minContextSlot);await readinessHook?.();return {confirmedHeight:height as bigint,finalizedSlot:finalizedSlot as bigint};},async getSignatureStatus(){reads.push('status');return status;},async getTransaction(){reads.push('receipt');return receipt;}};
 const options={endpoint:API,profile,binding:{genesis:profile.expectedGenesisHash,program:profile.programAddress,profileDigest:preparation.profile_digest,operatorWallet:payer,roles:profile.roles},auth,journal,getWallet:()=>selectedWallet,getProfile:()=>selectedProfile,chain,getMandatoryDebits,apiOptions:{fetch:fetcher,now:()=>Number(time*1000n)}};
 const make=()=>createDemoLifecycleController(options),controller=make();
 const selection={run_id:'1',match_id:run.match_id,source_digest:run.source_digest};
 const select=()=>controller.readRun(selection);
 const prepare=()=>controller.prepare({intentId:original.intent_id,computeUnitPriceMicroLamports:price});
 return {controller,make,options,auth,journal,rows,events,calls,debRequests,reads,profile,payer,original,preparation,selection,select,prepare,
  publicBindings:():DemoFixtureBindings=>structuredClone({kind,price,payer,pins,original,preparation,run}),setSubmitRefusal:(value:typeof submitRefusal)=>{submitRefusal=value;},get transportExecutions(){return transportExecutions;},dropWallet:()=>{selectedWallet=null;},get signs(){return signs;},get run(){return run;},setTime:(next:bigint)=>{time=next;},setProfile:(next:LifecycleProfile|null)=>{selectedProfile=next;},setHeight:(next:unknown)=>{height=next;},setFinalizedSlot:(next:unknown)=>{finalizedSlot=next;},setGenesis:(next:string)=>{genesis=next;},onReadiness:(hook:typeof readinessHook)=>{readinessHook=hook;},replaceWallet:()=>{selectedWallet=selectedWallet?{...selectedWallet}:null;},logout:()=>auth.logout(),setRun:(next:any)=>{run=next;},setNativeStatus:(delta:any)=>{nativeStatus={...nativeStatus,...delta};},setChain:(next:JournalStatus|null,proof:unknown)=>{status=next;receipt=proof;},onFetch:(hook:typeof fetchHook)=>{fetchHook=hook;},onDebits:(hook:typeof debitHook)=>{debitHook=hook;},waitDebits:(wait:Promise<void>)=>{debitWait=wait;},waitSign:(wait:Promise<void>)=>{signWait=wait;},waitCommit:(wait:Promise<void>)=>{commitWait=wait;},waitReserve:(wait:Promise<void>)=>{reserveWait=wait;}};
}
