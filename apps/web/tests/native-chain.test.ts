// @vitest-environment node
import {test,expect} from 'vitest';
import {address,blockhash,getAddressDecoder,getAddressEncoder,getProgramDerivedAddress,getCompiledTransactionMessageDecoder,getCompiledTransactionMessageEncoder} from '@solana/kit';
import * as sdk from '@flashpoint/client';
import {createNativeChain} from '../src/runtime/native-chain';
import {canonicalBuy} from '../src/purchases/purchase-admission';
import {admitClaim,captureNative} from '../src/claims/claim-admission';
import vectors from '../../../clients/ts/tests/fixtures/abi-vectors.json';
import lifecycleCorpus from '../../../clients/ts/tests/fixtures/fp005-lifecycle-messages.json';
import type {MandatoryDebitsRequest} from '../src/purchases/purchase-admission';

const key=(n:number)=>getAddressDecoder().decode(new Uint8Array(32).fill(n));
const SYSTEM=address('11111111111111111111111111111111');
const CLOCK=address('SysvarC1ock11111111111111111111111111111111');
const SYSVAR=address('Sysvar1111111111111111111111111111111111111');
const LOADER=address('BPFLoaderUpgradeab1e11111111111111111111111');
const MAX=(1n<<64n)-1n;
const rawJSON=(JSON as unknown as {rawJSON:(value:string)=>unknown}).rawJSON;
const json=(value:unknown)=>JSON.stringify(value,(_,v)=>typeof v==='bigint'?rawJSON(v.toString()):v);
type Row={owner:string;executable:boolean;lamports:bigint;rentEpoch:bigint;data:[string,'base64'];space:bigint};
type Call={url:string;init:RequestInit;method:string;params:unknown[];body:string};
async function fixture<M extends 'local-rehearsal'|'devnet'='local-rehearsal'>(tokenAccountHint?:ReturnType<typeof address>,onProfileUnavailable?:()=>void,readUserPreparation?:((selection:Parameters<NonNullable<Parameters<typeof createNativeChain>[0]['readUserPreparation']>>[0])=>Promise<sdk.ReadonlyDeep<sdk.PublicUserPreparation>>),elfByteLength=64,mode:M='local-rehearsal' as M,lifecycleRoles=false,preparationBasis:unknown=90n,readBuyQuoteBundle?:NonNullable<Parameters<typeof createNativeChain>[0]['readBuyQuoteBundle']>){
 const program=sdk.FLASHPOINT_MARKET_PROGRAM_ADDRESS,mint=key(3),buyer=key(4),referrer=key(5),genesis=key(6);
 const [[config,configBump],[referralVault,referralVaultBump],[programData]]=await Promise.all([sdk.findConfigPda(),sdk.findReferralVaultPda(),getProgramDerivedAddress({programAddress:LOADER,seeds:[getAddressEncoder().encode(program)]})]);
 const elf=new Uint8Array(elfByteLength);elf.set([0x7f,69,76,70,2,1,1]);elf[elf.length-1]=11;
 const pins={schemaVersion:1 as const,rpcUrl:mode==='devnet'?'https://api.devnet.solana.com':'http://127.0.0.1:8899',expectedGenesisHash:genesis,programAddress:program,configAddress:config,mintAddress:mint,elfSha256:await sdk.hashBytes(elf),elfByteLength:elf.length,abiSha256:'ab'.repeat(32),roles:{admin:key(11),creatorAuthority:key(lifecycleRoles?11:12),resolverAuthority:key(lifecycleRoles?11:13),pauserAuthority:key(lifecycleRoles?11:14)},treasuryDestination:key(15),referralVault,upgradeAuthority:mode==='devnet'?key(16):null};
 const profile=(mode==='devnet'?sdk.admitDevnetProfile({...pins,upgradeAuthority:key(16)}):sdk.admitLocalRehearsalProfile(pins)) as M extends 'devnet'?sdk.DevnetProfile:sdk.LocalRehearsalProfile,rows=new Map<string,Row>();
 const put=(a:string,owner:string,data:Uint8Array|sdk.WireAccount['data'],executable=false,lamports=1n)=>rows.set(a,{owner,executable,lamports,rentEpoch:MAX,data:[sdk.encodeBase64(new Uint8Array(data)),'base64'],space:BigInt(data.length)});
 const prog=new Uint8Array(36);new DataView(prog.buffer).setUint32(0,2,true);prog.set(getAddressEncoder().encode(programData),4);put(program,LOADER,prog,true);
 const pd=new Uint8Array(45+elf.length);new DataView(pd.buffer).setUint32(0,3,true);pd.set(elf,45);if(mode==='devnet'){new DataView(pd.buffer).setBigUint64(4,7n,true);pd[12]=1;pd.set(getAddressEncoder().encode(key(16)),13);}put(programData,LOADER,pd);
 const cfg={version:1,bump:configBump,...pins.roles,treasuryDestination:pins.treasuryDestination,usdcMint:mint,referralVault,referralVaultBump,seq:2n,koraPaymentDestination:SYSTEM,maxNetworkFeeMicro:0n,reserved:new Uint8Array(128)};
 put(config,program,sdk.getConfigEncoder().encode(cfg));put(mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:null,supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}));
 const token=(owner:string,amount=500_000_000n)=>({mint,owner:address(owner),amount,delegate:null,state:1,isNative:null,delegatedAmount:0n,closeAuthority:null});
 put(referralVault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(config)));
 const original=sdk.getMarketDecoder().decode(new Uint8Array(Buffer.from(vectors.vectors.find(v=>v.category==='account'&&v.name==='Market')!.hex,'hex')));
 const [market,bump]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),original.marketId]});
 const [[vault,vaultBump],[position,positionBump],[accrual,accrualBump],[buyerToken]]=await Promise.all([sdk.findVaultPda({market}),sdk.findPositionPda({market,buyer}),sdk.findReferralAccrualPda({market,referrer}),sdk.findAssociatedTokenPda({mint,owner:buyer,tokenProgram:sdk.TOKEN_PROGRAM_ADDRESS})]);
 let nativeMarket={...original,version:1,bump,vaultBump,status:0,epoch:4,k:2,sourceId:7,fixtureId:77n,admissionDeadlineSlot:100n};
 const marketWrite=(delta:Partial<typeof nativeMarket>={})=>{nativeMarket={...nativeMarket,...delta};put(market,program,sdk.getMarketEncoder().encode(nativeMarket));};marketWrite();
 put(vault,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(market)));put(buyerToken,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(token(buyer)));put(buyer,SYSTEM,new Uint8Array(),false,MAX);
 const pp={version:1,bump:positionBump,market,authority:buyer,rentRefundTo:buyer,shares:Array<bigint>(8).fill(0n),grossPaid:0n,cashbackAccrued:0n,buyCount:0,settled:false,reserved:new Uint8Array(64)};
 const [ledger,ledgerBump]=await sdk.findReferrerLedgerPda({referrer:buyer});put(ledger,program,sdk.getReferrerLedgerEncoder().encode({version:1,bump:ledgerBump,referrer:buyer,rentRefundTo:buyer,balance:20_000_000n,claimedTotal:0n,seq:1n,autoPolicy:new Uint8Array(96),reserved:new Uint8Array(32)}));
 let slot=90n,clockSlot=90n,unix=1000n,genesisReads=0,genesisChangeAt=Infinity;
 const clockWrite=()=>{const bytes=new Uint8Array(40),v=new DataView(bytes.buffer);v.setBigUint64(0,clockSlot,true);v.setBigInt64(32,unix,true);put(CLOCK,SYSVAR,bytes);};
 const terms:sdk.ImmutableTerms=Object.freeze({question:'Synthetic equalizer',period:'Half 1',rules:'Synthetic native account',score:null,evidence:'simulated',outcomes:Object.freeze([{index:0,label:'Yes'},{index:1,label:'No'}]),marketId:Buffer.from(nativeMarket.marketId).toString('hex'),termsHash:Buffer.from(nativeMarket.termsHash).toString('hex')});
 let source:sdk.DemoSourceObservation={schema_version:1,mode:'local-rehearsal',label:'reconstruction',run_id:'1',quote_commitment:'confirmed',fixture_id:'77',cursor:'7',context_slot:'90',config_seq:'2',native_unix_ms:'1000000',source_anchor_unix_ms:'999000',admission_deadline_slot:'100',market_epoch:'4',profile_digest:'aa'.repeat(32),source_digest:'bb'.repeat(32),projection_digest:'cc'.repeat(32),market_id:terms.marketId,terms_hash:terms.termsHash,genesis,program,rpc_endpoint:profile.rpcUrl,source_id:'7',market_status:'OPEN',source_healthy:true,purchase_source_eligible:true,planner_reason:'ready'};
 let sourceWait:Promise<void>|null=null;
 const calls:Call[]=[];let override:((call:Call,result:unknown)=>unknown)|null=null;let sourceReads=0;let rpcWait:((call:Call)=>Promise<void>)|null=null;
 const fetcher:typeof fetch=async(url,init)=>{const body=String(init?.body),p=JSON.parse(body),call={url:String(url),init:init!,method:p.method,params:p.params,body};calls.push(call);let result:unknown;
  if(rpcWait)await rpcWait(call);
  switch(p.method){
   case 'getGenesisHash':result=++genesisReads>=genesisChangeAt?key(99):genesis;break;
   case 'getMultipleAccounts':clockWrite();result={context:{slot},value:p.params[0].map((a:string)=>rows.get(a)??null)};break;
   case 'getLatestBlockhash':result={context:{slot},value:{blockhash:key(9),lastValidBlockHeight:200n}};break;
   case 'getBlockHeight':result=100n;break;
   case 'getSlot':result=slot;break;
   case 'isBlockhashValid':result={context:{slot},value:true};break;
   case 'getFeeForMessage':result={context:{slot},value:5000n};break;
   case 'getMinimumBalanceForRentExemption':result=20000n;break;
   case 'getSignatureStatuses':result={context:{slot},value:[null]};break;
   case 'getTransaction':result=null;break;
   case 'sendTransaction':result='1'.repeat(64);break;
   case 'simulateTransaction':result={context:{slot},value:{err:null,innerInstructions:[{index:1,instructions:[{programIdIndex:2,accounts:[3],data:'11',stackHeight:2}]}],accounts:[]}};break;
   default:throw Error('Unexpected offline RPC '+p.method);
  }
  if(override)result=override(call,result);return new Response(json({jsonrpc:'2.0',id:p.id,result}),{headers:{'content-type':'application/json'}});
 };
 let wallet:sdk.SignOnlyWallet|null={address:buyer,signTransaction:async wire=>wire};let version:'legacy'|0|null=0;
 const chain=createNativeChain({profile,rpcOptions:{fetch:fetcher},...(readUserPreparation?{readUserPreparation:async selection=>Object.freeze({preparation:await readUserPreparation(selection),runContextSlot:preparationBasis as bigint})}:{}),...(readBuyQuoteBundle?{readBuyQuoteBundle}:{}),getWallet:()=>wallet,getVersion:()=>version,readFreshSource:async selected=>{sourceReads++;if(sourceWait)await sourceWait;expect(selected.marketId).toBe(terms.marketId);return structuredClone(source);},...(tokenAccountHint?{tokenAccountHint}:{}),...(onProfileUnavailable?{onProfileUnavailable}:{})});
 return {chain,profile,pins,rows,put,token,terms,market,marketWrite,config,cfg,mint,buyer,buyerToken,referrer,position,pp,vault,ledger,referralVault,accrual,accrualBump,programData,calls,source:()=>source,changeSource:(delta:Partial<sdk.DemoSourceObservation>)=>{source={...source,...delta};},sourceReads:()=>sourceReads,holdSource:(wait:Promise<void>)=>{sourceWait=wait;},holdRpc:(wait:typeof rpcWait)=>{rpcWait=wait;},slots:(s:bigint,c=s)=>{slot=s;clockSlot=c;},unix:(n:bigint)=>{unix=n;},genesisDrift:()=>{genesisChangeAt=genesisReads+2;},override:(fn:typeof override)=>{override=fn;},wallet:(w:sdk.SignOnlyWallet|null)=>{wallet=w;},version:(v:'legacy'|0|null)=>{version=v;}};
}

async function lifecycleDebitFixture(){
 const f=await fixture(undefined,undefined,undefined,64,'devnet',true),vector=lifecycleCorpus.vectors.find(v=>v.id==='pause-cu-price-0')!,payer=f.profile.roles.admin;
 const template=getCompiledTransactionMessageDecoder().decode(Uint8Array.from(vector.message_hex.match(/../g)!,byte=>parseInt(byte,16)));
 const message=new Uint8Array(getCompiledTransactionMessageEncoder().encode({...template,staticAccounts:[address(payer),...template.staticAccounts.slice(1)]}));
 const original={...structuredClone(vector.originalIntent),admission_config_seq:'2',required_wallets:[payer],basis:{...vector.originalIntent.basis,genesis:f.profile.expectedGenesisHash,program:f.profile.programAddress}};
 const preparation={...structuredClone(vector.nativePreparation),original_intent:original,required_wallets:[payer],operator_wallet:payer,mode:'devnet',endpoint:f.profile.rpcUrl,genesis:f.profile.expectedGenesisHash,program:f.profile.programAddress,config_seq:'2',expected_message_sha256:await sdk.hashBytes(message)} as sdk.DemoLifecyclePreparation;
 const run={schema_version:1,label:'reconstruction',run_id:'1',match_id:'eng-arg-2026',source_digest:preparation.source_digest,fixture_id:'91',profile_digest:preparation.profile_digest,genesis:f.profile.expectedGenesisHash,program:f.profile.programAddress,operator_wallet:payer,consent_version:1,start_ms:'1700000000000',cursor:'4',context_slot:'101',config_seq:'2',projection_digest:original.basis.projection_digest,intents:[original]} as sdk.DemoRunState;
 const token='AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8',session:sdk.DemoSession={schema_version:1 as const,token,wallet:payer,session_binding:await sdk.hashBytes(new TextEncoder().encode(token)),session_version:'1',expires_at:'1700003600',resources:['profile','privacy','x'],genesis:f.profile.expectedGenesisHash,program:f.profile.programAddress};
 const api=sdk.createDemoApi('http://127.0.0.1:9911',{genesis:f.profile.expectedGenesisHash,program:f.profile.programAddress,profileDigest:preparation.profile_digest,operatorWallet:payer,roles:f.profile.roles},{now:()=>1700000000000,currentSession:()=>session,fetch:async(url)=>Response.json(String(url).endsWith('/prepare')?preparation:run)},f.profile);
 const selected=await api.readRun({run_id:'1',match_id:run.match_id,source_digest:run.source_digest}),handle=await api.prepareIntent(session,selected,original.intent_id,{consent_version:1,expected_cursor:'4',compute_unit_price_micro_lamports:'0'});
 const prepared=await sdk.prepareDemoLifecycleOperation({preparation:handle,currentReview:()=>({payer,genesisHash:f.profile.expectedGenesisHash,reviewFingerprint:'dd'.repeat(32),lifecycleProfile:f.profile,authGeneration:1n,sessionBinding:session.session_binding})});
 expect(prepared.messageBase64).toBe(sdk.encodeBase64(message));expect(prepared.messageSha256).toBe(preparation.expected_message_sha256);
 const request:MandatoryDebitsRequest={messageBase64:prepared.messageBase64,messageSha256:prepared.messageSha256,payer,genesis:f.profile.expectedGenesisHash,minContextSlot:105n,rentAccounts:[]};
 f.put(payer,SYSTEM,new Uint8Array(),false,MAX);f.slots(110n);
 return {...f,handle,request,preparation};
}
const lifecycleClockBatches=(f:{calls:Call[]})=>f.calls.filter(c=>c.method==='getMultipleAccounts'&&(c.params[0] as string[]).includes(CLOCK));
function lifecycleDeferred(){let resolve!:()=>void;const promise=new Promise<void>(yes=>resolve=yes);return {promise,resolve};}

test('lifecycle_devnet_debits_capture_one_original_joint_proof_and_keep_it_when_floor_rises',async()=>{
 const f=await lifecycleDebitFixture(),first=await f.chain.getLifecycleMandatoryDebits(f.request,f.handle);
 expect(first.fee.contextSlot).toBe(110n);expect(first.accounts.payerLamports).toBe(MAX);
 expect(lifecycleClockBatches(f)).toHaveLength(1);expect(lifecycleClockBatches(f)[0].params[1]).toEqual({encoding:'base64',commitment:'confirmed',minContextSlot:105});
 f.slots(120n);const second=await f.chain.getLifecycleMandatoryDebits({...f.request,minContextSlot:120n},f.handle);
 expect(second.fee.contextSlot).toBe(120n);expect(lifecycleClockBatches(f)).toHaveLength(1);
 const costs=f.calls.filter(c=>c.method==='getMultipleAccounts'&&!(c.params[0] as string[]).includes(CLOCK));
 expect(costs).toHaveLength(2);expect(costs[1].params[1]).toMatchObject({commitment:'confirmed',minContextSlot:120});
 expect(f.calls.some(c=>['getLatestBlockhash','getBlockHeight','isBlockhashValid','sendTransaction'].includes(c.method))).toBe(false);expect(f.sourceReads()).toBe(0);
});
test('lifecycle_devnet_debits_first_joint_respects_original_blockhash_floor',async()=>{
 const f=await lifecycleDebitFixture();await f.chain.getLifecycleMandatoryDebits({...f.request,minContextSlot:101n},f.handle);
 expect(lifecycleClockBatches(f)).toHaveLength(1);expect(lifecycleClockBatches(f)[0].params[1]).toMatchObject({commitment:'confirmed',minContextSlot:102});
});
test('lifecycle_devnet_debits_concurrent_first_queries_share_pending_original_capture',async()=>{
 const f=await lifecycleDebitFixture(),wait=lifecycleDeferred();let entered!:()=>void;const entry=new Promise<void>(yes=>entered=yes);
 f.holdRpc(async call=>{if(call.method==='getMultipleAccounts'&&(call.params[0] as string[]).includes(CLOCK)){entered();await wait.promise;}});
 const first=f.chain.getLifecycleMandatoryDebits(f.request,f.handle);await entry;
 const second=f.chain.getLifecycleMandatoryDebits({...f.request},f.handle);wait.resolve();
 await expect(Promise.all([first,second])).resolves.toHaveLength(2);expect(lifecycleClockBatches(f)).toHaveLength(1);
});
test('lifecycle_devnet_debits_capture_owned_request_before_rpc_await',async()=>{
 const f=await lifecycleDebitFixture(),wait=lifecycleDeferred();let entered!:()=>void;const entry=new Promise<void>(yes=>entered=yes),request={...f.request};
 f.holdRpc(async call=>{if(call.method==='getMultipleAccounts'&&(call.params[0] as string[]).includes(CLOCK)){entered();await wait.promise;}});
 const pending=f.chain.getLifecycleMandatoryDebits(request,f.handle);await entry;
 request.messageBase64='AA==';request.messageSha256='ef'.repeat(32);request.payer=key(99);request.genesis=key(98);request.minContextSlot=900n;
 wait.resolve();await expect(pending).resolves.toMatchObject({messageSha256:f.request.messageSha256,payer:f.request.payer,genesis:f.request.genesis,fee:{contextSlot:110n}});
});
test.each(['absent','clone','proxy','getter'] as const)('lifecycle_devnet_debits_%s_handle_refuses_before_request_getter_or_rpc',async fault=>{
 const f=await lifecycleDebitFixture();let reads=0;const request=Object.defineProperty({...f.request},'genesis',{enumerable:true,get(){reads++;throw Error('request getter');}});
 const handle=fault==='absent'?undefined:fault==='clone'?{...f.handle}:fault==='proxy'?new Proxy(f.handle,{get(){reads++;throw Error('handle proxy');}}):Object.defineProperty({},'mode',{enumerable:true,get(){reads++;throw Error('handle getter');}});
 await expect(f.chain.getLifecycleMandatoryDebits(request,handle as sdk.DemoLifecyclePreparationHandle)).rejects.toThrow();expect(reads).toBe(0);expect(f.calls).toHaveLength(0);
});
test.each(['payer','genesis','sha','bytes','message-hash','cu-limit','cu-price','getter','rent-getter','rent-array-getter','stale-source-floor','bad-floor','rent-footprint'] as const)('lifecycle_devnet_debits_preflight_%s_refuses_without_rpc',async fault=>{
 const f=await lifecycleDebitFixture(),request={...f.request};let reads=0;
 if(fault==='payer')request.payer=key(99);if(fault==='genesis')request.genesis=key(99);if(fault==='sha')request.messageSha256='ef'.repeat(32);if(fault==='bytes')request.messageBase64='AA==';
 if(['message-hash','cu-limit','cu-price'].includes(fault)){
  const compiled=getCompiledTransactionMessageDecoder().decode(sdk.decodeBase64(request.messageBase64));
  if(compiled.version!=='legacy')throw Error('Expected legacy lifecycle fixture');
  const index=fault==='cu-limit'?0:fault==='cu-price'?1:compiled.instructions.length-1;
  const instructions=compiled.instructions.map((instruction,i)=>{if(i!==index)return instruction;const data=new Uint8Array(instruction.data!);data[data.length-1]^=1;return {...instruction,data};});
  request.messageBase64=sdk.encodeBase64(getCompiledTransactionMessageEncoder().encode({...compiled,instructions}));
 }
 if(fault==='getter')Object.defineProperty(request,'messageBase64',{enumerable:true,get(){reads++;throw Error('request getter');}});
 if(fault==='rent-getter')request.rentAccounts=[Object.defineProperty({kind:'market',address:key(99),payer:request.payer,space:792},'address',{enumerable:true,get(){reads++;throw Error('rent getter');}}) as any];
 if(fault==='rent-array-getter'){const rents=new Array(1);Object.defineProperty(rents,'0',{enumerable:true,get(){reads++;throw Error('rent array getter');}});request.rentAccounts=rents;}
 if(fault==='stale-source-floor')request.minContextSlot=100n;if(fault==='bad-floor')request.minContextSlot=MAX+1n;if(fault==='rent-footprint')request.rentAccounts=[{kind:'market',address:key(99),payer:request.payer,space:792}];
 await expect(f.chain.getLifecycleMandatoryDebits(request,f.handle)).rejects.toThrow();expect(reads).toBe(0);expect(f.calls).toHaveLength(0);
});
test('lifecycle_devnet_debits_foreign_checked_profile_refuses_before_request_or_rpc',async()=>{
 const f=await lifecycleDebitFixture(),other=await fixture(undefined,undefined,undefined,65,'devnet',true);let reads=0;
 const request=Object.defineProperty({...f.request},'genesis',{enumerable:true,get(){reads++;throw Error('request getter');}});
 await expect(other.chain.getLifecycleMandatoryDebits(request,f.handle)).rejects.toThrow('lifecycle profile');expect(reads).toBe(0);expect(other.calls).toHaveLength(0);
});
test('lifecycle_devnet_debits_config_seq_refusal_sticks_without_revoking_valid_base_profile',async()=>{
 let unavailable=0;const f=await lifecycleDebitFixture();
 const chain=createNativeChain({profile:f.profile,rpcOptions:{fetch:async(_url,init)=>{
  const request=JSON.parse(String(init?.body)),call={url:f.profile.rpcUrl,init:init!,method:request.method,params:request.params,body:String(init?.body)};f.calls.push(call);
  if(request.method==='getGenesisHash')return new Response(json({jsonrpc:'2.0',id:request.id,result:f.profile.expectedGenesisHash}),{headers:{'content-type':'application/json'}});
  if(request.method==='getMultipleAccounts')return new Response(json({jsonrpc:'2.0',id:request.id,result:{context:{slot:110n},value:request.params[0].map((key:string)=>f.rows.get(key)??null)}}),{headers:{'content-type':'application/json'}});
  throw Error('Unexpected offline RPC');
 }},getWallet:()=>null,getVersion:()=>null,readFreshSource:async()=>{throw Error('source must not run');},onProfileUnavailable:()=>{unavailable++;}});
 const clock=new Uint8Array(40);new DataView(clock.buffer).setBigUint64(0,110n,true);new DataView(clock.buffer).setBigInt64(32,1000n,true);f.put(CLOCK,SYSVAR,clock);
 f.put(f.config,f.profile.programAddress,sdk.getConfigEncoder().encode({...f.cfg,seq:3n}));
 await expect(chain.getLifecycleMandatoryDebits(f.request,f.handle)).rejects.toThrow('lifecycle Config sequence');const count=f.calls.length;
 f.put(f.config,f.profile.programAddress,sdk.getConfigEncoder().encode(f.cfg));
 await expect(chain.getLifecycleMandatoryDebits(f.request,f.handle)).rejects.toThrow('lifecycle Config sequence');expect(f.calls).toHaveLength(count);expect(unavailable).toBe(0);
});
test.each(['config','mint','roles'] as const)('lifecycle_devnet_debits_later_%s_drift_refuses_against_original_quote',async fault=>{
 const f=await lifecycleDebitFixture();await f.chain.getLifecycleMandatoryDebits(f.request,f.handle);const count=lifecycleClockBatches(f).length;
 if(fault==='config')f.put(f.config,f.profile.programAddress,sdk.getConfigEncoder().encode({...f.cfg,seq:3n}));
 if(fault==='roles')f.put(f.config,f.profile.programAddress,sdk.getConfigEncoder().encode({...f.cfg,pauserAuthority:key(99)}));
 if(fault==='mint')f.put(f.mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:null,supply:1_000_000_001n,decimals:6,isInitialized:true,freezeAuthority:null}));
 f.slots(120n);await expect(f.chain.getLifecycleMandatoryDebits({...f.request,minContextSlot:120n},f.handle)).rejects.toThrow();expect(lifecycleClockBatches(f)).toHaveLength(count);
});
test('lifecycle_devnet_debits_changed_first_rent_footprint_cannot_replace_original_capture',async()=>{
 const f=await lifecycleDebitFixture();await f.chain.getLifecycleMandatoryDebits(f.request,f.handle);const count=f.calls.length;
 await expect(f.chain.getLifecycleMandatoryDebits({...f.request,rentAccounts:[{kind:'market',address:key(99),payer:f.request.payer,space:792}]},f.handle)).rejects.toThrow();expect(f.calls).toHaveLength(count);
});
test('lifecycle_devnet_debits_requested_floor_cannot_regress_after_first_capture',async()=>{
 const f=await lifecycleDebitFixture();await f.chain.getLifecycleMandatoryDebits(f.request,f.handle);const count=f.calls.length;
 await expect(f.chain.getLifecycleMandatoryDebits({...f.request,minContextSlot:104n},f.handle)).rejects.toThrow('lifecycle debit original changed');expect(f.calls).toHaveLength(count);
});
test('lifecycle_local_debit_adapter_keeps_original_calculator_and_rejects_handle',async()=>{
 const f=await fixture(),request=await debitRequest(f);
 await expect(f.chain.getLifecycleMandatoryDebits(request)).resolves.toMatchObject({fee:{value:5000n},accounts:{payerLamports:MAX}});
 const count=f.calls.length;await expect(f.chain.getLifecycleMandatoryDebits(request,{} as sdk.DemoLifecyclePreparationHandle)).rejects.toThrow('local transport');expect(f.calls).toHaveLength(count);
});


test('native_account_base64_large_program_data_keeps_exact_bytes_and_frozen_hash',async()=>{
 const f=await fixture(undefined,undefined,undefined,4096),row=f.rows.get(f.programData)!;
 const bytes=Uint8Array.from(atob(row.data[0]),c=>c.charCodeAt(0));
 expect(bytes.length).toBe(45+4096);expect(Array.from(bytes.slice(45,52))).toEqual([0x7f,69,76,70,2,1,1]);expect(bytes.at(-1)).toBe(11);
 await expect(f.chain.admitProfile()).resolves.toMatchObject({contextSlot:90});
 bytes[45+2048]=29;f.put(f.programData,row.owner,bytes);
 await expect(f.chain.admitProfile()).rejects.toThrow('Local rehearsal account admission refused');
});
test('native_account_base64_decoded_1MiB_limit_is_exact',()=>{
 const bytes=new Uint8Array(1_048_576);for(let i=0;i<bytes.length;i++)bytes[i]=i%251;
 expect(sdk.decodeAccountBase64(sdk.encodeBase64(bytes))).toEqual(bytes);
 for(const length of [1_048_577,1_048_579])expect(()=>sdk.decodeAccountBase64(sdk.encodeBase64(new Uint8Array(length)))).toThrow('Missing or invalid returned account');
 expect(sdk.decodeAccountBase64('')).toEqual(new Uint8Array());
});
test('native_account_base64_existing_rpc_account_encoded_16KiB_precheck_remains',()=>{
 const row={owner:SYSTEM,executable:false,data:[sdk.encodeBase64(new Uint8Array(12_288)),'base64'] as [string,string]};
 expect(row.data[0]).toHaveLength(16_384);expect(sdk.rpcAccount(SYSTEM,row).data).toHaveLength(12_288);
 expect(()=>sdk.rpcAccount(SYSTEM,{...row,data:[sdk.encodeBase64(new Uint8Array(12_289)),'base64']})).toThrow('Missing or invalid returned account');
});
test('native_account_base64_transaction_decoded_1232_limit_remains',()=>{
 const wire=new Uint8Array(1232);wire[1231]=31;expect(sdk.decodeBase64(sdk.encodeBase64(wire))).toEqual(wire);
 const accountBytes=new Uint8Array(1233);accountBytes[1232]=47;const encoded=sdk.encodeBase64(accountBytes);
 expect(sdk.decodeAccountBase64(encoded)).toEqual(accountBytes);expect(()=>sdk.decodeBase64(encoded)).toThrow('base64 size or canonical form');
 expect(()=>sdk.decodeBase64('')).toThrow('base64');
});
test.each(['AB==','AAF=','AQID\n','AQ','====','AA-_'])('native_account_base64_noncanonical_wire_%s_refuses',wire=>{
 expect(()=>sdk.decodeAccountBase64(wire)).toThrow('Missing or invalid returned account');
});
test.each(['arity','encoding','data_type','space'] as const)('native_account_base64_malformed_account_shape_%s_still_refuses',async fault=>{
 const f=await fixture();f.override((call,result)=>{
  if(call.method!=='getMultipleAccounts')return result;
  const batch=result as {context:unknown;value:unknown[]};
  return {...batch,value:batch.value.map((row,index)=>{
   if(index!==1)return row;
   const value=row as Row;
   return {...value,...(fault==='space'?{space:value.space+1n}:{data:fault==='arity'?[value.data[0],'base64','extra']:fault==='encoding'?[value.data[0],'base58']:[1,'base64']})};
  })};
 });
 await expect(f.chain.admitProfile()).rejects.toThrow(fault==='space'?'native account length':'native account wire');
});

async function debitRequest(f:Awaited<ReturnType<typeof fixture>>){
 const message=new Uint8Array(getCompiledTransactionMessageEncoder().encode({version:'legacy',header:{numSignerAccounts:1,numReadonlySignerAccounts:0,numReadonlyNonSignerAccounts:1},staticAccounts:[address(f.buyer),address(f.profile.programAddress)],lifetimeToken:blockhash(key(9)),instructions:[{programAddressIndex:1,accountIndices:[0],data:new Uint8Array([1])}]}));
 return {messageBase64:sdk.encodeBase64(message),messageSha256:await sdk.hashBytes(message),payer:f.buyer,genesis:f.profile.expectedGenesisHash,minContextSlot:90n,rentAccounts:[]};
}
test.each([1,2])('mandatory-debit received genesis read %s mismatch notifies the admitted profile owner',async read=>{
 let unavailable=0;const f=await fixture(undefined,()=>{unavailable++;});await f.chain.admitProfile();const request=await debitRequest(f);let reads=0;
 f.override((c,r)=>c.method==='getGenesisHash'&&++reads===read?key(99):r);
 await expect(f.chain.getMandatoryDebits(request)).rejects.toThrow('native genesis changed');expect(reads).toBe(read);expect(unavailable).toBe(1);
});
test.each([1,2])('mandatory-debit unreceived genesis read %s rejects only that read without revoking',async read=>{
 let unavailable=0;const f=await fixture(undefined,()=>{unavailable++;});await f.chain.admitProfile();const request=await debitRequest(f);let reads=0;
 f.override((c,r)=>{if(c.method==='getGenesisHash'&&++reads===read)throw Error('Synthetic genesis RPC refusal');return r;});
 await expect(f.chain.getMandatoryDebits(request)).rejects.toThrow();expect(reads).toBe(read);expect(unavailable).toBe(0);
 // Retry re-reads cost and balance at the same pins; nothing was cached by the failed read.
 f.override(null);const count=f.calls.length;await expect(f.chain.getMandatoryDebits(request)).resolves.toMatchObject({fee:{value:5000n}});
 expect(f.calls.slice(count).map(c=>c.method)).toEqual(['getGenesisHash','getFeeForMessage','getMultipleAccounts','getGenesisHash']);expect(unavailable).toBe(0);
});
test('mandatory-debit caller genesis mismatch and feature-only refusal do not revoke the admitted profile',async()=>{
 let unavailable=0;const f=await fixture(undefined,()=>{unavailable++;});await f.chain.admitProfile();const request=await debitRequest(f),count=f.calls.length;
 await expect(f.chain.getMandatoryDebits({...request,genesis:key(99)})).rejects.toThrow();expect(f.calls).toHaveLength(count);expect(unavailable).toBe(0);
 f.override((c,r)=>{if(c.method==='getFeeForMessage')throw Error('Synthetic fee RPC refusal');return r;});
 await expect(f.chain.getMandatoryDebits(request)).rejects.toThrow();expect(unavailable).toBe(0);
 f.override(null);await expect(f.chain.admitProfile()).resolves.toBeTruthy();
});
test('mandatory-debit notification failure retains the native genesis refusal',async()=>{
 const f=await fixture(undefined,()=>{throw Error('Callback failure');});await f.chain.admitProfile();const request=await debitRequest(f);
 f.override((c,r)=>c.method==='getGenesisHash'?key(99):r);
 await expect(f.chain.getMandatoryDebits(request)).rejects.toThrow('Local RPC rejected: native genesis changed');
});
test.each(['genesis','genesis_first','context','base_wire','missing_base','elf','roles','supply','clock'])('base-profile received %s refusal notifies the existing host boundary',async fault=>{
 let unavailable=0;const f=await fixture(undefined,()=>{unavailable++;});await f.chain.admitProfile();expect(unavailable).toBe(0);
 if(fault==='genesis')f.genesisDrift();
 if(fault==='genesis_first')f.override((c,r)=>c.method==='getGenesisHash'?key(99):r);
 if(fault==='context')f.override((c,r)=>c.method==='getMultipleAccounts'?{...(r as object),context:{slot:89n}}:r);
 if(fault==='base_wire')f.rows.get(f.config)!.data=['!','base64'];
 if(fault==='missing_base')f.rows.delete(f.mint);
 if(fault==='elf'){const row=f.rows.get(f.programData)!,bytes=sdk.decodeBase64(row.data[0]);bytes[45]=0;f.put(f.programData,row.owner,bytes);}
 if(fault==='roles')f.put(f.config,f.profile.programAddress,sdk.getConfigEncoder().encode({...f.cfg,admin:key(99)}));
 if(fault==='supply')f.put(f.mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:null,supply:1_000_000_001n,decimals:6,isInitialized:true,freezeAuthority:null}));
 if(fault==='clock')f.slots(90n,89n);
 await expect(f.chain.admitProfile()).rejects.toThrow();expect(unavailable).toBe(1);
 // The received refusal stays a refusal: the next read observes the same native bytes and revokes again.
 await expect(f.chain.getChain(f.terms)).rejects.toThrow();expect(unavailable).toBe(2);
});
test.each([['getMultipleAccounts',1],['getGenesisHash',1],['getGenesisHash',2]] as const)('base-profile unreceived %s read %s rejects only that read and the next refresh succeeds',async(method,nth)=>{
 let unavailable=0;const f=await fixture(undefined,()=>{unavailable++;});await f.chain.admitProfile();let reads=0;
 f.override((c,r)=>{if(c.method===method&&++reads===nth)throw Error('Synthetic RPC unavailable');return r;});
 await expect(f.chain.getChain(f.terms)).rejects.toThrow();expect(reads).toBe(nth);expect(unavailable).toBe(0);
 f.override(null);await expect(f.chain.getChain(f.terms)).resolves.toMatchObject({genesis:f.profile.expectedGenesisHash,contextSlot:90n});
 await expect(f.chain.admitProfile()).resolves.toBeTruthy();expect(unavailable).toBe(0);
 // Unreceived reads never relax a pin: a later received mismatch still revokes.
 f.genesisDrift();await expect(f.chain.getChain(f.terms)).rejects.toThrow('genesis drift');expect(unavailable).toBe(1);
});
test('a throwing profile-unavailable callback preserves the original refusal',async()=>{
 const f=await fixture(undefined,()=>{throw Error('Callback failure');});await f.chain.admitProfile();f.genesisDrift();
 await expect(f.chain.admitProfile()).rejects.toThrow('Native chain unavailable: genesis drift');
});
test.each(['source_false','market_epoch','market_wire','missing_position','position_wire','missing_ledger','simulation'])('feature-only %s does not revoke base-profile admission',async fault=>{
 let unavailable=0;const f=await fixture(undefined,()=>{unavailable++;});await f.chain.admitProfile();
 if(fault==='source_false'){f.changeSource({purchase_source_eligible:false,planner_reason:'awaiting_fence'});expect((await f.chain.getChain(f.terms)).sourceHealthy).toBe(false);}
 if(fault==='market_epoch'){f.marketWrite({epoch:5});await expect(f.chain.getChain(f.terms)).rejects.toThrow();}
 if(fault==='market_wire'){f.rows.get(f.market)!.data=['!','base64'];await expect(f.chain.getChain(f.terms)).rejects.toThrow();}
 if(fault==='missing_position')await expect(f.chain.getNativeState({kind:'settle_position',market:f.market},f.buyer)).rejects.toThrow('missing joint account');
 if(fault==='position_wire'){f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode(f.pp));f.rows.get(f.position)!.data=['!','base64'];await expect(f.chain.getNativeState({kind:'settle_position',market:f.market},f.buyer)).rejects.toThrow();}
 if(fault==='missing_ledger'){f.rows.delete(f.ledger);await expect(f.chain.getNativeState({kind:'claim_referral',recipient:f.buyerToken,amount:10_000_000n},f.buyer)).rejects.toThrow('missing joint account');}
 if(fault==='simulation'){
  f.override((c,r)=>c.method==='simulateTransaction'?{...(r as object),context:{slot:9007199254740992n}}:r);
  await expect(f.chain.simulation({method:'simulateTransaction',params:['AA==',{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:'finalized',replaceRecentBlockhash:false,minContextSlot:90,accounts:{encoding:'base64',addresses:[]}}]})).rejects.toThrow();
 }
 expect(unavailable).toBe(0);await expect(f.chain.admitProfile()).resolves.toBeTruthy();expect(unavailable).toBe(0);
});

test('production_factory_proves_actual_local_accounts_and_exposes_only_read_ports_to_lifecycle',async()=>{
 const f=await fixture(),proof=await f.chain.admitProfile(90n);expect(proof.contextSlot).toBe(90);expect(proof.canonicalIdentity).toBe(f.profile.canonicalIdentity);
 expect(Object.keys(f.chain.chainReads).sort()).toEqual(['getGenesisHash','getLifecycleReadiness','getSignatureStatus','getTransaction']);
 expect('sendTransaction' in f.chain.chainReads).toBe(false);expect(f.calls.every(c=>c.url===f.profile.rpcUrl)).toBe(true);
 const batch=f.calls.find(c=>c.method==='getMultipleAccounts')!;expect((batch.params[0] as string[])).toContain(CLOCK);
 // Installed Kit omits explicit finalized because it is Solana's native default.
 expect(batch.params[1]).toEqual({encoding:'base64',minContextSlot:90});
});
test('lifecycle readiness uses confirmed height at the captured minimum and finalized account slot',async()=>{
 const f=await fixture();f.slots(102n);
 await expect(f.chain.chainReads.getLifecycleReadiness(102n)).resolves.toEqual({confirmedHeight:100n,finalizedSlot:102n});
 const height=f.calls.find(c=>c.method==='getBlockHeight')!,finalized=f.calls.find(c=>c.method==='getSlot')!;
 expect(height.params[0]).toMatchObject({commitment:'confirmed',minContextSlot:102});
 // Installed Kit omits explicit finalized because it is the RPC default.
 expect(finalized.params).toEqual([]);
 expect(f.calls.filter(c=>c.method==='getGenesisHash')).toHaveLength(2);
 expect(f.calls.every(c=>c.url===f.profile.rpcUrl)).toBe(true);
});
test('lifecycle readiness refuses profile genesis drift across the native reads',async()=>{
 const f=await fixture();f.genesisDrift();
 await expect(f.chain.chainReads.getLifecycleReadiness(102n)).rejects.toThrow('genesis drift');
});
test('source_purchase_eligibility_is_separate_from_health_and_native_deadline_matches_equality',async()=>{
 const f=await fixture();f.changeSource({purchase_source_eligible:false,planner_reason:'awaiting_fence'});const blocked=await f.chain.getChain(f.terms);expect(blocked.sourceHealthy).toBe(false);expect(blocked.status).toBe(0);
 f.changeSource({purchase_source_eligible:true,planner_reason:'ready',context_slot:'100'});f.slots(100n);expect((await f.chain.getChain(f.terms)).status).toBe(0);
 f.slots(101n);expect((await f.chain.getChain(f.terms)).status).toBe(1);
});
test.each(['genesis','clock_slot','clock_time','clock_owner','config_seq','market_epoch','market_status','deadline','source_terms','source_endpoint','source_floor','elf','mint_authority'])('joint_native_admission_refuses_%s',async fault=>{
 const f=await fixture();
 if(fault==='genesis')f.genesisDrift();if(fault==='clock_slot')f.slots(90n,89n);if(fault==='clock_time')f.unix(998n);if(fault==='clock_owner')f.override((c,r)=>c.method==='getMultipleAccounts'?{...(r as object),value:(r as {value:(Row|null)[]}).value.map((a,i)=>(c.params[0] as string[])[i]===CLOCK?{...a,owner:SYSTEM}:a)}:r);
 if(fault==='config_seq')f.put(f.config,f.profile.programAddress,sdk.getConfigEncoder().encode({...f.cfg,seq:3n}));if(fault==='market_epoch')f.marketWrite({epoch:5});if(fault==='market_status')f.marketWrite({status:1});if(fault==='deadline')f.marketWrite({admissionDeadlineSlot:101n});
 if(fault==='source_terms')f.changeSource({terms_hash:'ff'.repeat(32)});if(fault==='source_endpoint')f.changeSource({rpc_endpoint:'http://127.0.0.1:9999/'});if(fault==='source_floor')f.changeSource({context_slot:'91'});
 if(fault==='elf'){const row=f.rows.get(f.programData)!;const bytes=sdk.decodeBase64(row.data[0]);bytes[45]=0;f.put(f.programData,row.owner,bytes);}
 if(fault==='mint_authority')f.put(f.mint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getMintCodec().encode({mintAuthority:f.buyer,supply:1_000_000_000n,decimals:6,isInitialized:true,freezeAuthority:null}));
 await expect(f.chain.getChain(f.terms)).rejects.toThrow();
});
test.each([0,'legacy'] as const)('arbitrary_purchase_draft_uses_selected_wallet_referral_and_version_%s',async version=>{
 const f=await fixture();f.version(version);const chain=await f.chain.getChain(f.terms),draft={outcome:1,gross:123456789n,toleranceBps:500,referrer:f.referrer};
 const loaded=await f.chain.quoteContext(draft,chain),buy=sdk.getBuyInstructionDataDecoder().decode(sdk.getBuyInstruction(loaded.context.build.input.buy).data);
 expect(buy.gross).toBe(draft.gross);expect(buy.outcome).toBe(1);expect(buy.referrer).toEqual({__option:'Some',value:f.referrer});expect(buy.expectedEpoch).toBe(4);expect(buy.clientIntentId.length).toBe(16);
 expect(loaded.context.build.input.version).toBe(version);expect(loaded.context.build.input.feePayer).toBe(f.buyer);expect(loaded.context.toleranceBps).toBe(500);expect(loaded.mint).toBe(f.mint);
 const canonical=await canonicalBuy(loaded.context.build,loaded.context.preState,f.buyer);expect(canonical.rentAccounts.map(a=>a.kind)).toEqual(['position','referralAccrual']);expect(f.sourceReads()).toBe(2);
 const again=await f.chain.quoteContext(draft,chain);expect(sdk.encodeBase64(again.context.build.input.buy.clientIntentId)).not.toBe(sdk.encodeBase64(loaded.context.build.input.buy.clientIntentId));
});
test('quote_refuses_stale_source_wallet_and_version',async()=>{
 const f=await fixture(),chain=await f.chain.getChain(f.terms),draft={outcome:0,gross:41n,toleranceBps:200,referrer:null};
 f.changeSource({purchase_source_eligible:false});await expect(f.chain.quoteContext(draft,chain)).rejects.toThrow();f.changeSource({purchase_source_eligible:true});f.version(null);await expect(f.chain.quoteContext(draft,chain)).rejects.toThrow();
 f.version(0);f.wallet(null);await expect(f.chain.quoteContext(draft,chain)).rejects.toThrow();
});
test('optional_token_hint_requires_current_canonical_owned_classic_account',async()=>{
 const hint=key(81),f=await fixture(hint),chain=await f.chain.getChain(f.terms),draft={gross:41n,outcome:0,toleranceBps:200,referrer:null};
 f.put(hint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(f.referrer)));await expect(f.chain.quoteContext(draft,chain)).rejects.toThrow('Token identity');
 f.put(hint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode({...f.token(f.buyer),mint:f.referrer}));await expect(f.chain.quoteContext(draft,chain)).rejects.toThrow('Token identity');
 f.put(hint,sdk.TOKEN_PROGRAM_ADDRESS,sdk.getTokenCodec().encode(f.token(f.buyer)));expect((await f.chain.quoteContext(draft,chain)).context.preState.buyerToken.address).toBe(hint);
});
test('arbitrary_caller_draft_is_captured_before_the_source_await_and_wallet_drift_refuses',async()=>{
 const f=await fixture(),chain=await f.chain.getChain(f.terms);let release!:()=>void;const wait=new Promise<void>(resolve=>{release=resolve;});f.holdSource(wait);
 const draft={gross:731n,outcome:1,toleranceBps:500,referrer:f.referrer};const pending=f.chain.quoteContext(draft,chain);draft.gross=999n;draft.outcome=0;release();
 const loaded=await pending,args=sdk.getBuyInstructionDataDecoder().decode(sdk.getBuyInstruction(loaded.context.build.input.buy).data);expect(args.gross).toBe(731n);expect(args.outcome).toBe(1);
 let changed=false;f.override((call,result)=>{if(call.method==='getLatestBlockhash'&&!changed){changed=true;f.wallet({address:key(88),signTransaction:async wire=>wire});}return result;});await expect(f.chain.quoteContext({...draft,gross:61n},chain)).rejects.toThrow('wallet or version changed');
});
test('null_or_missing_clock_and_context_numeric_fields_never_become_zero',async()=>{
 for(const bad of [null,undefined]){const f=await fixture();f.override((c,r)=>c.method==='getMultipleAccounts'?{...(r as object),context:{slot:bad}}:r);await expect(f.chain.getChain(f.terms)).rejects.toThrow();}
 const f=await fixture();f.unix(-1n);await expect(f.chain.admitProfile()).rejects.toThrow('native Clock');
});
test('simulation_preserves_original_request_and_refuses_unsafe_native_number_boundaries',async()=>{
 const f=await fixture(),request:sdk.SimulationRequest={method:'simulateTransaction',params:['AA==',{encoding:'base64',sigVerify:false,innerInstructions:true,commitment:'finalized',replaceRecentBlockhash:false,minContextSlot:90,accounts:{encoding:'base64',addresses:[]}}]};
 const result=await f.chain.simulation(request);expect(result.context.slot).toBe(90);expect(result.value.innerInstructions![0]!.instructions[0]).toMatchObject({programIdIndex:2,accounts:[3],stackHeight:2});
 const {commitment,...nativeOptions}=request.params[1];expect(commitment).toBe('finalized');expect(f.calls.find(c=>c.method==='simulateTransaction')!.params).toEqual([request.params[0],nativeOptions]);
 f.override((c,r)=>c.method==='simulateTransaction'?{...(r as object),context:{slot:9007199254740992n}}:r);await expect(f.chain.simulation(request)).rejects.toThrow();
});
test('claims_read_real_terminal_position_and_referral_accounts_without_purchase_source_grant',async()=>{
 const f=await fixture();f.marketWrite({status:2});f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode(f.pp));f.changeSource({purchase_source_eligible:false});
 const position=await f.chain.getNativeState({kind:'settle_position',market:f.market},f.buyer);captureNative(position,{kind:'settle_position',market:f.market});await expect(admitClaim({kind:'settle_position',market:f.market},position,f.buyer,{genesis:f.profile.expectedGenesisHash,program:address(f.profile.programAddress),mint:f.mint},0)).resolves.toBeTruthy();
 const referral=await f.chain.getNativeState({kind:'claim_referral',recipient:f.buyerToken,amount:10000000n},f.buyer);captureNative(referral,{kind:'claim_referral',recipient:f.buyerToken,amount:10000000n});await expect(admitClaim({kind:'claim_referral',recipient:f.buyerToken,amount:10000000n},referral,f.buyer,{genesis:f.profile.expectedGenesisHash,program:address(f.profile.programAddress),mint:f.mint},0)).resolves.toBeTruthy();expect(f.sourceReads()).toBe(0);
});
test('settle_claims_read_the_claim_cursor_and_the_bank_clock_from_the_same_bank',async()=>{
 const f=await fixture();f.marketWrite({status:2});f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode(f.pp));
 const [cursor,bump]=await sdk.findClaimCursorPda({position:f.position}),draft={kind:'settle_position' as const,market:f.market};
 const vacant=await f.chain.getNativeState(draft,f.buyer);
 if(!('marketAccount' in vacant))throw Error('settle snapshot');expect(vacant.claimCursor).toBeNull();expect(vacant.clockUnix).toBe(1000n);
 expect(f.calls.filter(c=>c.method==='getMultipleAccounts').at(-1)!.params[0]).toContain(cursor);
 const bytes=sdk.getClaimCursorEncoder().encode({version:1,bump,position:f.position,authority:f.buyer,chain:new Uint8Array(32).fill(1),count:21,adjustment:-5n,winningShares:9n,reserved:new Uint8Array(32)});
 f.put(cursor,f.profile.programAddress,bytes);
 const open=await f.chain.getNativeState(draft,f.buyer,'operation');
 if(!('marketAccount' in open))throw Error('settle snapshot');expect(open.claimCursor).toEqual({address:cursor,owner:f.profile.programAddress,data:new Uint8Array(bytes),executable:false});
 expect(()=>captureNative(open,draft)).not.toThrow();
 // A cursor rent target is observed only at the generated ClaimCursor size.
 const request={...await debitRequest(f),rentAccounts:[{kind:'claimCursor' as const,address:key(77),payer:f.buyer,space:sdk.getClaimCursorSize()}]};
 expect((await f.chain.getMandatoryDebits(request)).accounts.rentAccounts).toEqual([{kind:'claimCursor',address:key(77),payer:f.buyer,space:174,exists:false,owner:null,executable:false,dataLength:0,lamports:0n,rentMinimum:20000n}]);
 await expect(f.chain.getMandatoryDebits({...request,rentAccounts:[{...request.rentAccounts[0]!,space:175}]})).rejects.toThrow('exact generated rent footprint');
});
test('mandatory_debits_use_exact_final_message_and_keep_u64_unknowns_and_recovery_independent_of_wallet',async()=>{
 const f=await fixture(),chain=await f.chain.getChain(f.terms),loaded=await f.chain.quoteContext({gross:1000n,outcome:0,referrer:null,toleranceBps:200},chain),build=loaded.context.build;
 const messageBase64=sdk.encodeBase64(build.messageBytes),messageSha256=await sdk.hashBytes(build.messageBytes),debits=await f.chain.getMandatoryDebits({messageBase64,messageSha256,payer:f.buyer,genesis:f.profile.expectedGenesisHash,minContextSlot:90n,rentAccounts:[]});
 expect(debits.accounts.payerLamports).toBe(MAX);expect(debits.fee.value).toBe(5000n);expect(getCompiledTransactionMessageDecoder().decode(sdk.decodeBase64(messageBase64)).staticAccounts[0]).toBe(f.buyer);
 f.wallet(null);const original=new Uint8Array([1,2,3]);await f.chain.operationRpc.sendTransaction(original);const sent=f.calls.find(c=>c.method==='sendTransaction')!;expect(sent.params).toEqual(['AQID',{encoding:'base64',skipPreflight:false,preflightCommitment:'confirmed',maxRetries:0}]);
 expect(await f.chain.chainReads.getSignatureStatus('1'.repeat(64),{searchTransactionHistory:true})).toBeNull();expect(await f.chain.chainReads.getTransaction!('1'.repeat(64),{encoding:'base64',commitment:'finalized',maxSupportedTransactionVersion:0})).toBeNull();
});
test('real_signature_history_and_original_receipt_remain_lossless_and_unknown_debits_stay_null',async()=>{
 const f=await fixture();f.override((c,r)=>c.method==='getSignatureStatuses'?{context:{slot:MAX},value:[{confirmationStatus:'finalized',slot:MAX,err:null,confirmations:null}]}:c.method==='getTransaction'?{slot:MAX,blockTime:null,version:0,transaction:['AQID','base64'],meta:{err:null,fee:MAX}}:c.method==='getFeeForMessage'?{context:{slot:90n},value:null}:r);
 expect(await f.chain.operationRpc.getSignatureStatus('1'.repeat(64),{searchTransactionHistory:true})).toEqual({commitment:'finalized',slot:MAX.toString(),error:null});
 const receipt=await f.chain.operationRpc.getTransaction!('1'.repeat(64),{commitment:'finalized',encoding:'base64',maxSupportedTransactionVersion:0});expect(receipt).toMatchObject({slot:MAX,transaction:['AQID','base64'],meta:{fee:MAX}});
 const chain=await f.chain.getChain(f.terms),loaded=await f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},chain),bytes=loaded.context.build.messageBytes;
 const proof=await f.chain.getMandatoryDebits({messageBase64:sdk.encodeBase64(bytes),messageSha256:await sdk.hashBytes(bytes),payer:f.buyer,genesis:f.profile.expectedGenesisHash,minContextSlot:90n,rentAccounts:[]});expect(proof.fee.value).toBeNull();
});

function publicPreparation(f:Awaited<ReturnType<typeof fixture>>,kind:'buy'|'claim'='buy'):sdk.PublicUserPreparation{
 return {schema:'fp005.public-user-preparation/v1',id:'de'.repeat(32),kind,run_id:'1',market_id:f.terms.marketId,market_pda:f.market,wallet:f.buyer,program:f.profile.programAddress,genesis:f.profile.expectedGenesisHash,profile_digest:f.source().profile_digest,source_digest:f.source().source_digest,terms_hash:f.terms.termsHash,market_epoch:'4',config_seq:'2',minimum_context_slot:'90',blockhash:key(9),last_valid_block_height:'200',intent_id:'a1'.repeat(16),version:'legacy',gross_micro:kind==='buy'?'41':null,outcome:kind==='buy'?'0':null,tolerance_bps:kind==='buy'?'200':null,referrer:null};
}
test('root_preparation_is_independently_built_without_packet_or_minimum_adoption',async()=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared);f.version('legacy');prepared=publicPreparation(f);
 const selected=await f.chain.getChain(f.terms),loaded=await f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected);
 expect(loaded.context.quoteCommitment).toBe('confirmed');expect(loaded.context.build.input.buy.minShares).toBe(0n);
 expect(Buffer.from(loaded.context.build.input.buy.clientIntentId).toString('hex')).toBe(prepared.intent_id);
 expect(loaded.context.build.input.blockhash).toBe(prepared.blockhash);
 expect(f.calls.filter(c=>c.method==='getLatestBlockhash')).toHaveLength(0);
 expect(f.calls.some(c=>c.method==='isBlockhashValid')).toBe(true);
 sdk.requireLocalRehearsalQuoteAccounts(loaded.context.localRehearsalQuoteAdmission,f.profile,90,loaded.context.preState.config,loaded.context.preState.mint);
 expect(()=>sdk.requireLocalRehearsalAccounts(loaded.context.localRehearsalQuoteAdmission,f.profile,90)).toThrow();
});
test('root_preparation_advancing_native_bank_keeps_original_and_fresh_floor',async()=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared);f.version('legacy');prepared=publicPreparation(f);
 const original=structuredClone(prepared);f.slots(91n);f.changeSource({context_slot:'91'});
 const selected=await f.chain.getChain(f.terms),loaded=await f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected);
 expect(prepared).toEqual(original);expect(loaded.context.minContextSlot).toBe(91);
 expect(loaded.context.build.input.blockhash).toBe(original.blockhash);
 expect(loaded.context.build.input.lastValidBlockHeight).toBe(BigInt(original.last_valid_block_height));
 expect(Buffer.from(loaded.context.build.input.buy.clientIntentId).toString('hex')).toBe(original.intent_id);
 expect(f.calls.filter(c=>c.method==='getMultipleAccounts').at(-1)!.params[1]).toMatchObject({minContextSlot:91});
 expect(f.calls.some(c=>c.method==='getLatestBlockhash'||c.method==='sendTransaction')).toBe(false);
});
test('root_preparation_effective_floor_keeps_prior_confirmed_bank',async()=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared);f.version('legacy');prepared=publicPreparation(f);
 const old=await f.chain.getChain(f.terms);f.slots(95n);f.changeSource({context_slot:'95'});await f.chain.getChain(f.terms);
 f.slots(96n);f.changeSource({context_slot:'91'});
 const loaded=await f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},old);
 expect(loaded.context.minContextSlot).toBe(96);expect(prepared.minimum_context_slot).toBe('90');
 expect(f.calls.filter(c=>c.method==='getMultipleAccounts').at(-1)!.params[1]).toMatchObject({minContextSlot:95});
 expect(f.calls.filter(c=>c.method==='isBlockhashValid').at(-1)!.params[1]).toMatchObject({minContextSlot:96});
});
test.each([20n,21n])('root_preparation_later_bank_age_%s_preserves_twenty_slot_boundary',async age=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared);f.version('legacy');prepared=publicPreparation(f);
 f.marketWrite({admissionDeadlineSlot:200n});f.changeSource({context_slot:'110',admission_deadline_slot:'200'});f.slots(110n);
 const selected=await f.chain.getChain(f.terms);f.slots(90n+age);f.changeSource({context_slot:(90n+age).toString()});
 const quote=f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected);
 if(age===20n)expect((await quote).context.minContextSlot).toBe(110);else await expect(quote).rejects.toThrow('public preparation slot age');
 expect(prepared.minimum_context_slot).toBe('90');expect(f.calls.some(c=>c.method==='getLatestBlockhash'||c.method==='sendTransaction')).toBe(false);
});
test.each([20n,21n])('buy_bundle_later_confirmed_bank_age_%s_preserves_original_and_refuses_fallback',async age=>{
 let f!:Awaited<ReturnType<typeof fixture>>,prepared!:sdk.PublicUserPreparation,bundleReads=0;
 const bundle:NonNullable<Parameters<typeof createNativeChain>[0]['readBuyQuoteBundle']>=async()=>{
  bundleReads++;return {source:f.source(),preparation:prepared,runContextSlot:90n};
 };
 f=await fixture(undefined,undefined,undefined,64,'local-rehearsal',false,90n,bundle);f.version('legacy');prepared=publicPreparation(f);
 f.marketWrite({admissionDeadlineSlot:200n});f.slots(110n);f.changeSource({context_slot:'110',admission_deadline_slot:'200'});
 const selected=await f.chain.getChain(f.terms);f.slots(90n+age);f.changeSource({context_slot:(90n+age).toString()});
 const beforeSourceReads=f.sourceReads(),quote=f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected);
 if(age===20n)expect((await quote).context.minContextSlot).toBe(110);else await expect(quote).rejects.toThrow('public preparation slot age');
 expect(bundleReads).toBe(1);expect(f.sourceReads()).toBe(beforeSourceReads);
 expect(prepared.minimum_context_slot).toBe('90');expect(f.calls.some(c=>c.method==='getLatestBlockhash'||c.method==='sendTransaction')).toBe(false);
});
test('buy_bundle_keeps_source_floor_separate_from_held_original_and_never_falls_back',async()=>{
 let f!:Awaited<ReturnType<typeof fixture>>,prepared!:sdk.PublicUserPreparation,refuse=false,basis=90n;
 const bundle:NonNullable<Parameters<typeof createNativeChain>[0]['readBuyQuoteBundle']>=async()=>{
  if(refuse)throw Error('bundle unavailable');
  return {source:f.source(),preparation:prepared,runContextSlot:basis};
 };
 f=await fixture(undefined,undefined,undefined,64,'local-rehearsal',false,90n,bundle);f.version('legacy');prepared=publicPreparation(f);
 const selected=await f.chain.getChain(f.terms),before=f.sourceReads();f.slots(91n);f.changeSource({context_slot:'91'});
 const loaded=await f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected);
 expect(loaded.context.minContextSlot).toBe(91);expect(f.sourceReads()).toBe(before);
 expect(f.calls.filter(c=>c.method==='getMultipleAccounts').at(-1)!.params[1]).toMatchObject({minContextSlot:91});
 basis=91n;await expect(f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected)).rejects.toThrow('public preparation context');
 refuse=true;await expect(f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected)).rejects.toThrow('bundle unavailable');
 expect(f.sourceReads()).toBe(before);expect(f.calls.some(c=>c.method==='getLatestBlockhash'||c.method==='sendTransaction')).toBe(false);
});
test.each([0n,-1n,1n<<64n,90,null,'90'])('root_preparation_invalid_run_basis_%s_refuses',async basis=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared,64,'local-rehearsal',false,basis);f.version('legacy');prepared=publicPreparation(f);
 const selected=await f.chain.getChain(f.terms);await expect(f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected)).rejects.toThrow();
 expect(f.calls.some(c=>c.method==='isBlockhashValid'||c.method==='getLatestBlockhash'||c.method==='sendTransaction')).toBe(false);
});
test.each([91n,1000n])('root_preparation_run_basis_%s_after_original_refuses',async basis=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared,64,'local-rehearsal',false,basis);f.version('legacy');prepared=publicPreparation(f);
 const selected=await f.chain.getChain(f.terms);await expect(f.chain.quoteContext({gross:41n,outcome:0,toleranceBps:200,referrer:null},selected)).rejects.toThrow('public preparation context');
 expect(f.calls.some(c=>c.method==='isBlockhashValid'||c.method==='getLatestBlockhash'||c.method==='sendTransaction')).toBe(false);
});
test.each(['missing','foreign_wallet','foreign_profile','stale_floor','expired_lifetime','bad_blockhash','replayed_intent'] as const)('root_preparation_%s_refuses_without_anonymous_or_latest_fallback',async fault=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>{if(fault==='missing')throw Error('HTTP503');return prepared;});f.version('legacy');prepared=publicPreparation(f);
 if(fault==='foreign_wallet')prepared={...prepared,wallet:key(99)};if(fault==='foreign_profile')prepared={...prepared,profile_digest:'ef'.repeat(32)};if(fault==='stale_floor')prepared={...prepared,minimum_context_slot:'89'};if(fault==='expired_lifetime')prepared={...prepared,last_valid_block_height:'99'};
 if(fault==='bad_blockhash')f.override((c,r)=>c.method==='isBlockhashValid'?{context:{slot:90n},value:false}:r);
 const selected=await f.chain.getChain(f.terms),draft={gross:41n,outcome:0,toleranceBps:200,referrer:null};
 if(fault==='replayed_intent')await f.chain.quoteContext(draft,selected);
 await expect(f.chain.quoteContext(draft,selected)).rejects.toThrow();expect(f.calls.filter(c=>c.method==='getLatestBlockhash')).toHaveLength(0);
});
test.each([1n,21n])('claim_preparation_advancing_native_bank_%s_preserves_original_and_age',async age=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared);f.version('legacy');prepared=publicPreparation(f,'claim');
 const original=structuredClone(prepared);f.marketWrite({status:2});f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode(f.pp));f.slots(90n+age);
 const state=f.chain.getNativeState({kind:'settle_position',market:f.market},f.buyer,'operation');
 if(age===1n){const loaded=await state;expect(loaded.contextSlot).toBe(91n);expect(loaded.blockhash).toBe(original.blockhash);expect(loaded.lastValidBlockHeight).toBe(200n);
  expect(f.calls.filter(c=>c.method==='getMultipleAccounts').at(-1)!.params[1]).toMatchObject({minContextSlot:90});
  expect(f.calls.filter(c=>c.method==='isBlockhashValid').at(-1)!.params[1]).toMatchObject({minContextSlot:91});
 }else await expect(state).rejects.toThrow('public preparation slot age');
 expect(prepared).toEqual(original);expect(f.calls.some(c=>c.method==='getLatestBlockhash'||c.method==='sendTransaction')).toBe(false);
});
test('claim_operation_confirmed_proof_is_distinct_from_finalized_financial_refresh',async()=>{
 let prepared!:sdk.PublicUserPreparation;const f=await fixture(undefined,undefined,async()=>prepared);f.version('legacy');prepared=publicPreparation(f,'claim');f.marketWrite({status:2});f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode(f.pp));
 const draft={kind:'settle_position' as const,market:f.market},financial=await f.chain.getNativeState(draft,f.buyer),operation=await f.chain.getNativeState(draft,f.buyer,'operation');
 expect(financial.quoteCommitment).toBeUndefined();expect(operation.quoteCommitment).toBe('confirmed');
 expect(()=>captureNative(operation,draft)).not.toThrow();
 expect(()=>captureNative({...operation,quoteAdmission:{} as sdk.AdmittedLocalRehearsalQuoteAccounts},draft)).toThrow();
 expect(()=>sdk.requireLocalRehearsalAccounts(operation.quoteAdmission,f.profile,90)).toThrow();
 const operationBatch=f.calls.filter(c=>c.method==='getMultipleAccounts').at(-1)!;expect(operationBatch.params[1]).toMatchObject({commitment:'confirmed',minContextSlot:90});
});


test('native_chain_devnet_finalized_base_uses_original_immutable_profile_and_public_transport',async()=>{
 const f=await fixture(undefined,undefined,undefined,4096,'devnet');
 expect(f.calls).toHaveLength(0);
 const configured=Object.getOwnPropertyDescriptor(f.chain.operationRpc,'configuredProfile');
 expect(configured).toMatchObject({value:f.profile,enumerable:true,writable:false,configurable:false});
 const admitted=await f.chain.admitProfile();expect(admitted.contextSlot).toBe(90);
 expect(sdk.requireDevnetAccounts(admitted,sdk.requireDevnetProfile(f.profile),90)).toBe(admitted);
 expect(()=>sdk.requireDevnetQuoteAccounts(admitted,sdk.requireDevnetProfile(f.profile),0)).toThrow();
 expect(f.calls.every(call=>call.url==='https://api.devnet.solana.com')).toBe(true);
 // Installed Kit omits finalized because it is the server default; the SDK proof domain above stays finalized.
 expect(f.calls.find(call=>call.method==='getMultipleAccounts')!.params[1]).toEqual({encoding:'base64',minContextSlot:0});
});
test('native_chain_devnet_confirmed_claim_and_finalized_refresh_keep_distinct_account_domains',async()=>{
 const f=await fixture(undefined,undefined,undefined,64,'devnet');f.marketWrite({status:2});f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode(f.pp));
 const draft={kind:'settle_position' as const,market:f.market};
 const finalized=await f.chain.getNativeState(draft,f.buyer),confirmed=await f.chain.getNativeState(draft,f.buyer,'operation');
 expect(finalized.quoteAdmission).toBeUndefined();expect(confirmed.quoteCommitment).toBe('confirmed');expect(confirmed.quoteProfile).toBe(f.profile);
 expect(sdk.requireDevnetQuoteAccounts(confirmed.quoteAdmission,sdk.requireDevnetProfile(f.profile),90,confirmed.config,confirmed.mintAccount)).toBe(confirmed.quoteAdmission);
 expect(()=>sdk.requireDevnetAccounts(confirmed.quoteAdmission,sdk.requireDevnetProfile(f.profile),0)).toThrow();
 expect(()=>captureNative(confirmed,draft)).not.toThrow();
 await expect(admitClaim(draft,confirmed,f.buyer,{genesis:f.profile.expectedGenesisHash,program:address(f.profile.programAddress),mint:f.mint},0)).resolves.toBeTruthy();
 expect(f.sourceReads()).toBe(0);
});
test('native_chain_devnet_claim_uses_browser_lifetime_without_local_staged_preparation_callback',async()=>{
 let preparations=0;const f=await fixture(undefined,undefined,async()=>{preparations++;throw Error('local staged owner must not run');},64,'devnet');
 f.marketWrite({status:2});f.put(f.position,f.profile.programAddress,sdk.getPositionEncoder().encode(f.pp));
 const snapshot=await f.chain.getNativeState({kind:'settle_position',market:f.market},f.buyer,'operation');
 expect(snapshot.quoteCommitment).toBe('confirmed');expect(preparations).toBe(0);
 expect(f.calls.some(call=>call.method==='getLatestBlockhash')).toBe(true);expect(f.calls.some(call=>call.method==='isBlockhashValid')).toBe(false);
});
test('native_chain_devnet_missing_binding_refuses_before_request_getter_or_fetch',async()=>{
 const f=await fixture(undefined,undefined,undefined,64,'devnet'),request=await debitRequest(f);let reads=0;
 const hostile=Object.defineProperty({...request},'genesis',{enumerable:true,get(){reads++;throw Error('must not read request');}});
 await expect(f.chain.getMandatoryDebits(hostile)).rejects.toThrow('devnet debit binding');expect(reads).toBe(0);expect(f.calls).toHaveLength(0);
});
test('native_chain_devnet_debits_preserve_original_quote_at_own_slot_when_fee_floor_advances',async()=>{
 const f=await fixture(undefined,undefined,undefined,64,'devnet'),snapshot=await f.chain.getNativeState({kind:'claim_referral',recipient:f.buyerToken,amount:10_000_000n},f.buyer,'operation');
 const profile=sdk.requireDevnetProfile(f.profile),quoteAccounts=sdk.requireDevnetQuoteAccounts(snapshot.quoteAdmission,profile,90,snapshot.config,snapshot.mintAccount),binding=Object.freeze({profile,quoteAccounts});
 const request=await debitRequest(f);f.slots(95n);f.calls.length=0;
 const debits=await f.chain.getMandatoryDebits({...request,minContextSlot:95n},binding);
 expect(quoteAccounts.contextSlot).toBe(90);expect(debits.fee.contextSlot).toBe(95n);expect(debits.accounts.contextSlot).toBe(95n);expect(debits.accounts.payerLamports).toBe(MAX);
 expect(f.calls.find(call=>call.method==='getFeeForMessage')!.params[1]).toMatchObject({commitment:'confirmed',minContextSlot:95});
 const batch=f.calls.find(call=>call.method==='getMultipleAccounts')!;expect(batch.params[1]).toMatchObject({commitment:'confirmed',minContextSlot:95});expect(batch.params[0]).toEqual([profile.programAddress,f.programData,profile.configAddress,profile.mintAddress,profile.referralVault,f.buyer]);
});
test.each(['proof-clone','profile-clone','foreign-profile','profile-getter','proof-getter'] as const)('native_chain_devnet_binding_%s_refuses_before_request_or_fetch',async fault=>{
 const f=await fixture(undefined,undefined,undefined,64,'devnet'),snapshot=await f.chain.getNativeState({kind:'claim_referral',recipient:f.buyerToken,amount:10_000_000n},f.buyer,'operation');
 const profile=sdk.requireDevnetProfile(f.profile),quoteAccounts=sdk.requireDevnetQuoteAccounts(snapshot.quoteAdmission,profile,0),binding={profile,quoteAccounts};let reads=0;
 if(fault==='proof-clone')binding.quoteAccounts={...quoteAccounts};if(fault==='profile-clone')binding.profile={...profile};
 if(fault==='foreign-profile')binding.profile=sdk.admitDevnetProfile({...f.pins,upgradeAuthority:key(16)});
 if(fault==='profile-getter')Object.defineProperty(binding,'profile',{enumerable:true,get(){reads++;throw Error('profile getter');}});
 if(fault==='proof-getter')Object.defineProperty(binding,'quoteAccounts',{enumerable:true,get(){reads++;throw Error('proof getter');}});
 const request=Object.defineProperty(await debitRequest(f),'genesis',{enumerable:true,get(){reads++;throw Error('request getter');}});f.calls.length=0;
 await expect(f.chain.getMandatoryDebits(request,binding)).rejects.toThrow();expect(reads).toBe(0);expect(f.calls).toHaveLength(0);
});
test('native_chain_devnet_source_stays_fail_closed_until_canonical_producer_is_admitted',async()=>{
 const f=await fixture(undefined,undefined,undefined,64,'devnet');await expect(f.chain.getChain(f.terms)).rejects.toThrow('selected native source pins');expect(f.calls).toHaveLength(0);expect(f.sourceReads()).toBe(1);
});
test('native_chain_devnet_genesis_drift_does_not_admit_claim_or_quote_bank',async()=>{
 const f=await fixture(undefined,undefined,undefined,64,'devnet');f.genesisDrift();
 await expect(f.chain.getNativeState({kind:'claim_referral',recipient:f.buyerToken,amount:10_000_000n},f.buyer,'operation')).rejects.toThrow('genesis drift');expect(f.sourceReads()).toBe(0);
});
test('native_chain_devnet_local_default_has_no_devnet_sender_property_or_binding_requirement',async()=>{
 const f=await fixture();expect(Object.hasOwn(f.chain.operationRpc,'configuredProfile')).toBe(false);
 const request=await debitRequest(f);await expect(f.chain.getMandatoryDebits(request)).resolves.toMatchObject({fee:{value:5000n},accounts:{payerLamports:MAX}});
 expect(f.profile.rpcUrl).toBe('http://127.0.0.1:8899/');
 expect(f.calls.every(call=>call.url===f.profile.rpcUrl)).toBe(true);
});
