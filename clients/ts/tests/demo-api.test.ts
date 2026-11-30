import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import * as api from '../src/index.js';
import * as wire from '../src/generated/api/index.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from '../src/generated/programs/index.js';
import {hashBytes} from '../src/transaction.js';
import {address,blockhash,createTransactionMessage,setTransactionMessageFeePayer,setTransactionMessageLifetimeUsingBlockhash,setTransactionMessageComputeUnitLimit,setTransactionMessageComputeUnitPrice,appendTransactionMessageInstruction,compileTransaction,generateKeyPair,getAddressFromPublicKey,getTransactionEncoder,getTransactionDecoder,getBase58Decoder,signBytes} from '@solana/kit';

const endpoint='http://127.0.0.1:9911',wallet='11111111111111111111111111111111',other='So11111111111111111111111111111111111111112';
const genesis=other,program=FLASHPOINT_MARKET_PROGRAM_ADDRESS,token='A'.repeat(43),zero='0'.repeat(64),source='b'.repeat(64),profile='c'.repeat(64),projection='d'.repeat(64);
const now=()=>1_700_000_000_000,fixture=JSON.parse(readFileSync(new URL('../../tests/fixtures/market-projection.json',import.meta.url),'utf8')).markets[1];
const binding=()=>({genesis,program,profileDigest:profile,operatorWallet:wallet,roles:{admin:wallet,creatorAuthority:wallet,resolverAuthority:wallet,pauserAuthority:wallet}});
const selection=()=>({run_id:'1',match_id:'eng-arg-2026',source_digest:source});
const start=()=>({...selection(),request_id:'start-1',expected_cursor:'0',consent_version:1});
const advance=()=>({request_id:'advance-1',expected_cursor:'0',through_seq:'4',consent_version:1});
const state=()=>({schema_version:1,label:'reconstruction',...selection(),fixture_id:'91',profile_digest:profile,genesis,program,operator_wallet:wallet,consent_version:1,start_ms:'1700000000000',cursor:'0',context_slot:'42',config_seq:'1',projection_digest:null as string|null,intents:[] as any[]});
const intent=()=>({schema_version:1,intent_id:'e'.repeat(64),market_id:fixture.market_id,question_key:fixture.question_key,terms_hash:fixture.terms_hash,original_terms:structuredClone(fixture.original_terms),expected:null as any,basis:{genesis,program,source_id:7,fixture_id:'91',seq:'4',projection_digest:projection,context_slot:'42'},action:{kind:'create_then_pause',admission_deadline_slot:'43'} as any,required_wallets:[wallet],admission_config_seq:'1'});
const progressed=()=>({...state(),cursor:'4',projection_digest:projection,intents:[intent()]});
const catalog=()=>({schema_version:1,items:[{match_id:'eng-arg-2026',date:'2026-07-15',source_id:7,source_digest:source,label:'England vs Argentina',evidence_class:'tracking-only',timing:'model'}]});
const fake=(value:any):typeof fetch=>async()=>Response.json(value);
const make=(fetcher:typeof fetch=fake(state()),options:any={},pins:any=binding()):any=>(api as any).createDemoApi(endpoint,pins,{fetch:fetcher,now,...options});
async function session(){return {schema_version:1,token,wallet,session_binding:await hashBytes(new TextEncoder().encode(token)),session_version:'1',expires_at:'1700003600',resources:['profile','privacy','x'],genesis,program};}
function safe(error:unknown){return error instanceof (api as any).DemoApiError&&(error as any).message==='Demo API refused'&&(error as any).code==='refused';}

test('demo_catalog_and_public_run_use_configured_endpoint_without_session_secrets',async()=>{
 const calls:any[]=[];const client=make(async(url,options)=>{calls.push({url,options});return Response.json(String(url).endsWith('/catalog')?catalog():state());});
 assert.deepEqual(await client.catalog(),catalog());assert.deepEqual(await client.readRun(selection()),state());
 assert.deepEqual(calls.map(call=>call.url),[endpoint+'/v1/demo/catalog',endpoint+'/v1/demo/runs/1']);
 for(const {options} of calls){assert.equal(options.method,'GET');assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');assert.equal(options.referrerPolicy,'no-referrer');assert.equal(options.headers.authorization,undefined);assert.equal(options.body,undefined);}
});
test('demo_start_advance_bind_auth_run_and_emit_no_opaque_message_or_path_body_run',async()=>{
 const calls:any[]=[];const client=make(async(url,options)=>{calls.push({url,options});return Response.json(String(url).endsWith('/advance')?progressed():state());});
 const current=await client.startRun(await session(),start()),next=await client.advanceRun(await session(),current,advance());
 assert.equal(next.cursor,'4');assert.deepEqual(calls.map(call=>call.url),[endpoint+'/v1/demo/runs',endpoint+'/v1/demo/runs/1/advance']);
 assert.deepEqual(JSON.parse(calls[0].options.body),start());assert.deepEqual(JSON.parse(calls[1].options.body),advance());
 for(const call of calls){assert.equal(call.options.method,'POST');assert.equal(call.options.headers.authorization,'Bearer '+token);assert.ok(!call.options.body.includes(token));assert.ok(!call.options.body.includes('message'));}
 assert.equal(next.intents[0].original_terms.canonical_hex,fixture.original_terms.canonical_hex);
});
test('demo_public_profile_is_exact_and_captures_mutable_caller_pins',async()=>{
 const pins=binding(),client=make(fake(state()),{},pins);pins.genesis=wallet;pins.roles.pauserAuthority=other;
 assert.equal((await client.readRun(selection())).genesis,genesis);
 const publicClient=(api as any).createDemoApi(api.createPublicApiProfile('https://api.flashpoint.example'),binding(),{fetch:fake(catalog()),now});assert.deepEqual(await publicClient.catalog(),catalog());
 for(const bad of [{...binding(),program:wallet},{...binding(),genesis:'bad'},{...binding(),profileDigest:zero},{...binding(),extra:true},{...binding(),roles:{...binding().roles,extra:true}},{...binding(),operatorWallet:other}])assert.throws(()=>make(fake(state()),{},bad),safe);
 for(const bad of ['https://api.flashpoint.example','http://localhost:9911',{mode:'public-behind-edge',endpoint:'https://api.flashpoint.example'}])assert.throws(()=>(api as any).createDemoApi(bad,binding(),{fetch:fake(state()),now}),safe);
});
test('demo_catalog_rejects_invalid_date_duplicate_identity_raw_path_and_labels',async()=>{
 for(const mutate of [(v:any)=>v.items[0].date='2025-12-31',(v:any)=>v.items[0].date='2026-02-29',(v:any)=>v.items[0].date='2026-13-01',(v:any)=>v.items.push(v.items[0]),(v:any)=>v.items[0].manifest='/private/file',(v:any)=>v.items[0].label=' <script> ',(v:any)=>v.items[0].label='A\nB',(v:any)=>v.items[0].source_id=8,(v:any)=>v.items[0].timing='live',(v:any)=>v.items[0].source_digest=zero]){const bad=catalog();mutate(bad);await assert.rejects(make(fake(bad)).catalog(),safe);}
 const leap=catalog();leap.items[0]!.date='2028-02-29';assert.equal((await make(fake(leap)).catalog()).items[0].date,'2028-02-29');
});
test('demo_start_and_public_response_refuse_foreign_run_source_profile_chain_or_secret',async()=>{
 for(const mutate of [(v:any)=>v.run_id='2',(v:any)=>v.match_id='other',(v:any)=>v.source_digest='f'.repeat(64),(v:any)=>v.profile_digest='f'.repeat(64),(v:any)=>v.genesis=wallet,(v:any)=>v.program=wallet,(v:any)=>v.operator_wallet=other,(v:any)=>v.token=token,(v:any)=>v.cursor='1',(v:any)=>v.intents=[intent()],(v:any)=>v.start_ms='1700000000001']){const bad=state();mutate(bad);await assert.rejects(make(fake(bad)).startRun(await session(),start()),safe);}
 for(const mutate of [(v:any)=>v.source_digest=zero,(v:any)=>v.run_id='2',(v:any)=>v.match_id='other']){const bad=state();mutate(bad);await assert.rejects(make(fake(bad)).readRun(selection()),safe);}
});
test('demo_session_and_request_validation_precedes_network_and_redacts_errors',async()=>{
 for(const mutate of [(v:any)=>v.wallet=other,(v:any)=>v.genesis=wallet,(v:any)=>v.program=wallet,(v:any)=>v.expires_at='1700000000',(v:any)=>v.expires_at='1700003601',(v:any)=>v.session_version='0',(v:any)=>v.session_binding=zero,(v:any)=>v.token='A'.repeat(42)+'B',(v:any)=>v.resources.reverse(),(v:any)=>v.secret='hidden']){let calls=0;const bad=await session();mutate(bad);await assert.rejects(make(async()=>{calls++;return Response.json(state());}).startRun(bad,start()),safe);assert.equal(calls,0);}
 for(const mutate of [(v:any)=>v.run_id='0',(v:any)=>v.expected_cursor='1',(v:any)=>v.run_id='01',(v:any)=>v.run_id='18446744073709551616',(v:any)=>v.request_id='bad/id',(v:any)=>v.request_id='A'.repeat(16385),(v:any)=>v.extra=true,(v:any)=>v.consent_version=2]){let calls=0;const bad=start();mutate(bad);await assert.rejects(make(async()=>{calls++;return Response.json(state());}).startRun(await session(),bad),safe);assert.equal(calls,0);}
});
test('demo_same_payload_explicit_retry_preserves_outcome_changed_payload_or_crossrun_is_refused',async()=>{
 let calls=0;const client=make(async()=>{calls++;return Response.json(state());}),s=await session();
 assert.deepEqual(await client.startRun(s,start()),await client.startRun(s,start()));assert.equal(calls,2);
 for(const bad of [{...start(),source_digest:'f'.repeat(64)},{...start(),run_id:'2'}])await assert.rejects(client.startRun(s,bad),safe);assert.equal(calls,2);
 const changed=make(async()=>Response.json(calls++===2?state():{...state(),fixture_id:'92'}));await changed.startRun(s,start());await assert.rejects(changed.startRun(s,start()),safe);
});
test('demo_advance_requires_same_factory_frozen_state_and_expected_cursor',async()=>{
 let calls=0;const client=make(async(url)=>{calls++;return Response.json(String(url).endsWith('/advance')?progressed():state());}),s=await session(),current=await client.startRun(s,start());
 assert.ok(Object.isFrozen(current));assert.ok(Object.isFrozen(current.intents));
 for(const run of [structuredClone(current),await make(fake(state())).readRun(selection()),{...current,fixture_id:'92'}])await assert.rejects(client.advanceRun(s,run,advance()),safe);
 for(const body of [{...advance(),run_id:'2'},{...advance(),expected_cursor:'1'},{...advance(),through_seq:'0'},{...advance(),through_seq:'101'}])await assert.rejects(client.advanceRun(s,current,body),safe);assert.equal(calls,1);
 assert.equal((await client.advanceRun(s,current,advance())).cursor,'4');
});
test('demo_advance_response_refuses_cursor_regression_and_cross_fixture_basis',async()=>{
 for(const mutate of [(v:any)=>v.cursor='3',(v:any)=>v.fixture_id='92',(v:any)=>v.context_slot='41',(v:any)=>v.config_seq='0',(v:any)=>v.start_ms='1',(v:any)=>v.projection_digest=null,(v:any)=>v.intents[0].basis.fixture_id='92',(v:any)=>v.intents[0].basis.seq='3',(v:any)=>v.intents[0].basis.projection_digest=zero,(v:any)=>v.intents[0].basis.context_slot='43',(v:any)=>v.intents[0].admission_config_seq='0']){const bad=progressed();mutate(bad);const client=make(async(url)=>Response.json(String(url).endsWith('/advance')?bad:state())),current=await client.startRun(await session(),start());await assert.rejects(client.advanceRun(await session(),current,advance()),safe);}
});
test('demo_advanced_run_preserves_original_intent_basis_without_rewriting_it',async()=>{
 const original=progressed(),later={...progressed(),cursor:'5',context_slot:'44',projection_digest:'a'.repeat(64)};
 let advances=0;const client=make(async(url)=>Response.json(String(url).endsWith('/advance')?(advances++===0?original:later):state())),s=await session();
 const started=await client.startRun(s,start()),first=await client.advanceRun(s,started,advance());
 const retained=await client.advanceRun(s,first,{request_id:'advance-2',expected_cursor:'4',through_seq:'5',consent_version:1});
 assert.equal(retained.cursor,'5');assert.equal(retained.context_slot,'44');assert.equal(retained.projection_digest,later.projection_digest);
 assert.deepEqual(retained.intents,original.intents);assert.equal(retained.intents[0].basis.seq,'4');assert.equal(retained.intents[0].basis.context_slot,'42');assert.equal(retained.intents[0].basis.projection_digest,projection);
 assert.ok(Object.isFrozen(retained.intents[0].basis));assert.deepEqual((await make(fake(later)).readRun(selection())).intents,original.intents);
});
test('demo_retained_basis_refuses_zero_below_opening_future_and_noncanonical_values',async()=>{
 const later=()=>({...progressed(),cursor:'5',context_slot:'44',projection_digest:'a'.repeat(64)});
 for(const mutate of [(v:any)=>v.basis.seq='0',(v:any)=>v.basis.seq='3',(v:any)=>v.basis.seq='6',(v:any)=>v.basis.seq='04',(v:any)=>v.basis.context_slot='45',(v:any)=>v.basis.context_slot='042',(v:any)=>v.basis.projection_digest=zero,(v:any)=>v.basis.projection_digest='D'.repeat(64),(v:any)=>v.basis.seq='5',(v:any)=>v.admission_config_seq='2']){const bad=later();mutate(bad.intents[0]);await assert.rejects(make(fake(bad)).readRun(selection()),safe);}
 const current=progressed();current.intents[0]!.basis.projection_digest='a'.repeat(64);await assert.rejects(make(fake(current)).readRun(selection()),safe);
});
test('demo_lifecycle_intents_preserve_owner_terms_and_refuse_role_or_identity_substitution',async()=>{
 for(const mutate of [(v:any)=>v.original_terms.canonical_hex='0'.repeat(186),(v:any)=>v.terms_hash=zero,(v:any)=>v.question_key=zero,(v:any)=>v.market_id=zero,(v:any)=>v.intent_id=zero,(v:any)=>v.basis.genesis=wallet,(v:any)=>v.basis.program=wallet,(v:any)=>v.basis.source_id=8,(v:any)=>v.required_wallets=[other],(v:any)=>v.required_wallets=[wallet,wallet],(v:any)=>v.original_terms.opening_seq='5',(v:any)=>v.action={kind:'send',message:'opaque'}]){const bad=progressed();mutate(bad.intents[0]);await assert.rejects(make(fake(bad)).readRun(selection()),safe);}
 const valid=await make(fake(progressed())).readRun(selection());assert.ok(Object.isFrozen(valid.intents[0]));assert.ok(Object.isFrozen(valid.intents[0].original_terms.question));
});
test('demo_all_native_planner_action_arms_and_signer_roles_are_bound',async()=>{
 const expected={...structuredClone(fixture.observed),epoch:'0',event_seq:'5',lifecycle_seq:'4',admission_deadline_slot:'41'};
 const actions=[{kind:'create_then_pause',admission_deadline_slot:'43'},{kind:'pause'},{kind:'fence'},{kind:'extend_then_resume',admission_deadline_slot:'43'},{kind:'resume'},{kind:'resolve',index:1,resolution_ref:'a'.repeat(64)},{kind:'void',reason:'false_premise',resolution_ref:'a'.repeat(64)}];
 for(const action of actions){const value=progressed();value.intents[0]!.action=action;value.intents[0]!.expected=action.kind==='create_then_pause'?null:{...expected,status:action.kind==='pause'?'open':'paused'};assert.equal((await make(fake(value)).readRun(selection())).intents[0].action.kind,action.kind);}
 const roles=binding();roles.roles.creatorAuthority=other;const value=progressed();value.intents[0]!.required_wallets=[wallet,other].sort();assert.equal((await make(fake(value),{},roles).readRun(selection())).intents[0].required_wallets.length,2);
});
test('demo_action_state_counter_deadline_and_resolve_index_controls_refuse',async()=>{
 const expected={...structuredClone(fixture.observed),epoch:'0',event_seq:'5',lifecycle_seq:'4',admission_deadline_slot:'41'};
 for(const [action,observed] of [[{kind:'create_then_pause',admission_deadline_slot:'42'},null],[{kind:'create_then_pause',admission_deadline_slot:'43'},expected],[{kind:'pause'},null],[{kind:'pause'},expected],[{kind:'resume'},{...expected,status:'open'}],[{kind:'fence'},{...expected,epoch:'4294967295'}],[{kind:'fence'},{...expected,lifecycle_seq:'18446744073709551614',event_seq:'18446744073709551615'}],[{kind:'extend_then_resume',admission_deadline_slot:'43'},{...expected,admission_deadline_slot:'42'}],[{kind:'resolve',index:2,resolution_ref:source},expected],[{kind:'void',reason:'unresolvable',resolution_ref:source},expected],[{kind:'resume'},{...expected,outcome_shares_q64:['1']}],[{kind:'resume'},{...expected,paid_refunds_micro_usdc:'1'}]]){const bad=progressed();bad.intents[0]!.action=action;bad.intents[0]!.expected=observed;await assert.rejects(make(fake(bad)).readRun(selection()),safe);}
});
test('demo_transport_refuses_bounds_status_redirect_schema_utf8_and_duplicate_json',async()=>{
 for(const response of [new Response('{}',{status:409,headers:{'content-type':'application/json'}}),new Response('{}',{status:201,headers:{'content-type':'application/json'}}),new Response('{}',{headers:{'content-type':'text/plain'}}),new Response('{}',{headers:{'content-type':'application/json','content-length':'01'}}),new Response('{}',{headers:{'content-type':'application/json','transfer-encoding':'chunked'}}),new Response('{"schema_version":1,"schema_version":1}',{headers:{'content-type':'application/json'}}),new Response(new Uint8Array([255]),{headers:{'content-type':'application/json'}}),new Response('x'.repeat(65537),{headers:{'content-type':'application/json'}})])await assert.rejects(make(async()=>response).catalog(),safe);
 const redirect=Response.json(state());Object.defineProperty(redirect,'redirected',{value:true});await assert.rejects(make(async()=>redirect).readRun(selection()),safe);
 await assert.rejects(make(fake({...state(),schema_version:2})).readRun(selection()),safe);
 await assert.rejects(make(async()=>new Response('x'.repeat(1048577),{headers:{'content-type':'application/json'}})).readRun(selection()),safe);
});
test('demo_deadline_and_abort_never_retry_post_or_return_expired_session',async()=>{
 let calls=0;const client=make(async()=>{calls++;return new Promise(()=>{});},{timeoutMs:10});const begin=Date.now();await assert.rejects(client.startRun(await session(),start()),safe);assert.equal(calls,1);assert.ok(Date.now()-begin<1000);
 const controller=new AbortController();const pending=make(async()=>new Promise(()=>{})).startRun(await session(),start(),{signal:controller.signal});controller.abort(Error(token));await assert.rejects(pending,safe);
 for(const timeoutMs of [0,10001,Infinity])assert.throws(()=>make(fake(state()),{timeoutMs}),safe);
 const s=await session();s.expires_at='1700000001';let time=1700000000000;await assert.rejects(make(async()=>{time+=1000;return Response.json(state());},{now:()=>time}).startRun(s,start()),safe);
});
test('demo_request_session_and_selection_are_captured_before_awaits',async()=>{
 const s=await session(),body=start(),selected=selection();let release:()=>void=()=>{};const wait=new Promise<void>(resolve=>release=resolve);let sent='';
 const client=make(async(_url,options)=>{sent=String(options?.body??'');await wait;return Response.json(state());});const pending=client.startRun(s,body);body.run_id='2';s.genesis=wallet;release();assert.equal((await pending).run_id,'1');assert.equal(JSON.parse(sent).run_id,'1');
 const read=make(async()=>{selected.run_id='2';return Response.json(state());}).readRun(selected);assert.equal((await read).run_id,'1');
});
test('generated_demo_schemas_are_closed_reuse_observed_and_bound_exact_decimals',()=>{
 const schemas=wire as any;assert.ok(schemas.DemoCatalogSchema.safeParse(catalog()).success);assert.ok(schemas.DemoRunStateSchema.safeParse(progressed()).success);assert.ok(schemas.LifecycleObservedSchema.safeParse(fixture.observed).success);
 for(const bad of [{...state(),token},{...state(),run_id:1},{...state(),run_id:'18446744073709551616'},{...state(),context_slot:'01'},{...state(),label:'live'}])assert.equal(schemas.DemoRunStateSchema.safeParse(bad).success,false);
 assert.equal(schemas.DemoAdvanceRequestSchema.safeParse({...advance(),run_id:'1'}).success,false);assert.equal(schemas.DemoLifecycleActionSchema.safeParse({kind:'pause',message:'opaque'}).success,false);
 assert.ok(schemas.MarketsProjectionSchema.safeParse(JSON.parse(readFileSync(new URL('../../tests/fixtures/market-projection.json',import.meta.url),'utf8'))).success);
});

const prepareBody=()=>({consent_version:1,expected_cursor:'4',compute_unit_price_micro_lamports:'0'});
const sourceSelection=()=>({market_id:fixture.market_id,terms_hash:fixture.terms_hash});
const sourceNativeTerms=()=>({market_id:fixture.market_id,question_key:fixture.question_key,terms_hash:fixture.terms_hash,original_terms:structuredClone(fixture.original_terms)});
const canonicalSourceSelection=()=>({...sourceSelection(),native_terms:sourceNativeTerms()});
const sourceObservation=()=>({schema_version:1,mode:'local-rehearsal',label:'reconstruction',run_id:'1',quote_commitment:'confirmed',fixture_id:'91',cursor:'4',context_slot:'42',config_seq:'1',native_unix_ms:'1700000000000',source_anchor_unix_ms:'1700000000000',admission_deadline_slot:'42',market_epoch:'0',profile_digest:profile,source_digest:source,projection_digest:projection,...sourceSelection(),genesis,program,rpc_endpoint:'http://127.0.0.1:8899/',source_id:'7',market_status:'OPEN',source_healthy:true,purchase_source_eligible:true,planner_reason:'ready'});
const publicBuyPreparation=()=>({schema:'fp005.public-user-preparation/v1',id:'a'.repeat(64),kind:'buy',run_id:'1',market_id:fixture.market_id,market_pda:other,wallet,program,genesis,profile_digest:profile,source_digest:source,terms_hash:fixture.terms_hash,market_epoch:'0',config_seq:'1',minimum_context_slot:'42',blockhash:other,last_valid_block_height:'200',intent_id:'e'.repeat(32),version:'legacy',gross_micro:'41',outcome:'0',tolerance_bps:'200',referrer:null});
const publicClaimPreparation=()=>({...publicBuyPreparation(),kind:'claim',gross_micro:null,outcome:null,tolerance_bps:null,referrer:null});
test('buy_quote_bundle_returns_one_closed_authenticated_snapshot_without_anonymous_fallback',async()=>{
 const f=await lifecycleFixture(),envelope={schema_version:1,run:structuredClone(f.runState),source:sourceObservation(),preparation:publicBuyPreparation()};
 const client=f.makeClient((url,options)=>{
  if(String(url).endsWith('/current-source'))return Response.json(sourceObservation());
  assert.equal(url,endpoint+'/v1/demo/runs/1/markets/'+fixture.market_id+'/buy-quote/'+wallet);
  assert.equal(options.method,'GET');assert.equal(options.headers.authorization,'Bearer '+token);
  return Response.json(envelope);
 });
 const result=await client.readBuyQuoteBundle(token,selection(),{...canonicalSourceSelection(),wallet});
 assert.deepEqual(result,envelope);assert.ok(Object.isFrozen(result));assert.ok(Object.isFrozen(result.run));
 assert.equal(f.calls.length,1,'BUY_BUNDLE_ONE_HTTP_REQUEST');
 await assert.rejects(client.readCurrentSource(structuredClone(result.run),canonicalSourceSelection()),safe);
 assert.equal(f.calls.length,1,'BUY_BUNDLE_FOREIGN_HANDLE_NO_FETCH');
 const foreign=f.makeClient(()=>{throw Error('Foreign factory must refuse before fetch');});
 await assert.rejects(foreign.readCurrentSource(result.run,canonicalSourceSelection()),safe);
 assert.equal(f.calls.length,1,'BUY_BUNDLE_FOREIGN_FACTORY_NO_FETCH');
 await client.readCurrentSource(result.run,canonicalSourceSelection());
 assert.equal(f.calls.length,2,'BUY_BUNDLE_RUN_USES_EXISTING_FACTORY_HANDLE');
});
test('buy_quote_bundle_refuses_foreign_run_source_or_preparation_without_fallback',async()=>{
 const f=await lifecycleFixture(),valid=()=>({schema_version:1,run:structuredClone(f.runState),source:sourceObservation(),preparation:publicBuyPreparation()});
 for(const mutate of [
  (v:any)=>v.run.context_slot='43',
  (v:any)=>v.source.cursor='5',
  (v:any)=>v.source.context_slot='41',
  (v:any)=>v.source.terms_hash=source,
  (v:any)=>v.source.projection_digest=source,
  (v:any)=>v.source.rpc_endpoint='http://127.0.0.1:8898/',
  (v:any)=>v.preparation.run_id='2',
  (v:any)=>v.preparation.market_id=source,
  (v:any)=>v.preparation.wallet=other,
  (v:any)=>v.preparation.profile_digest=source,
  (v:any)=>v.preparation.config_seq='0',
  (v:any)=>v.preparation.minimum_context_slot='41',
  (v:any)=>v.preparation.kind='claim',
  (v:any)=>v.preparation.source_digest='f'.repeat(64),
  (v:any)=>v.extra=true,
 ]){
  const bad=valid();mutate(bad);let calls=0;
  const client=f.makeClient(()=>{calls++;return Response.json(bad);});
  await assert.rejects(client.readBuyQuoteBundle(token,selection(),{...canonicalSourceSelection(),wallet}),safe);
  assert.equal(calls,1,'BUY_BUNDLE_NO_ANONYMOUS_FALLBACK');
 }
});
test('buy_quote_bundle_refuses_oversized_valid_json_before_admission',async()=>{
 const f=await lifecycleFixture(),envelope={schema_version:1,run:structuredClone(f.runState),source:sourceObservation(),preparation:publicBuyPreparation()};
 const oversized=JSON.stringify(envelope)+' '.repeat(2*1024*1024);
 assert.doesNotThrow(()=>JSON.parse(oversized));
 const client=f.makeClient(()=>new Response(oversized,{headers:{'content-type':'application/json'}}));
 await assert.rejects(client.readBuyQuoteBundle(token,selection(),{...canonicalSourceSelection(),wallet}),safe);
 assert.equal(f.calls.length,1,'BUY_BUNDLE_OVERSIZED_NO_FALLBACK');
});
test('claim_quote_bundle_returns_one_bearer_run_and_preparation_without_anonymous_fallback',async()=>{
 const f=await lifecycleFixture(),envelope={schema_version:1,run:structuredClone(f.runState),preparation:publicClaimPreparation()};
 const client=f.makeClient((url,options)=>{
  assert.equal(url,endpoint+'/v1/demo/runs/1/markets/'+fixture.market_id+'/claim-quote/'+wallet);
  assert.equal(options.method,'GET');assert.equal(options.headers.authorization,'Bearer '+token);
  return Response.json(envelope);
 });
 const result=await client.readClaimQuoteBundle(token,selection(),{...canonicalSourceSelection(),wallet});
 assert.deepEqual(result,envelope);assert.ok(Object.isFrozen(result.run));assert.ok(Object.isFrozen(result.preparation));
 assert.equal(f.calls.length,1,'CLAIM_BUNDLE_ONE_AUTHENTICATED_GET');
 await assert.rejects(client.readUserPreparation(token,structuredClone(result.run),{...canonicalSourceSelection(),kind:'claim',wallet}),safe);
 assert.equal(f.calls.length,1,'CLAIM_BUNDLE_NO_FOREIGN_RUN_HANDLE');
});
test('claim_quote_bundle_refuses_foreign_siblings_and_oversize_without_fallback',async()=>{
 const f=await lifecycleFixture(),valid=()=>({schema_version:1,run:structuredClone(f.runState),preparation:publicClaimPreparation()});
 for(const mutate of [
  (v:any)=>v.run.context_slot='43',
  (v:any)=>v.run.source_digest='f'.repeat(64),
  (v:any)=>v.preparation.run_id='2',
  (v:any)=>v.preparation.wallet=other,
  (v:any)=>v.preparation.market_id=source,
  (v:any)=>v.preparation.minimum_context_slot='41',
  (v:any)=>v.preparation.kind='buy',
  (v:any)=>v.preparation.gross_micro='1',
  (v:any)=>v.extra=true,
 ]){
  const bad=valid();mutate(bad);let calls=0;
  const client=f.makeClient(()=>{calls++;return Response.json(bad);});
  await assert.rejects(client.readClaimQuoteBundle(token,selection(),{...canonicalSourceSelection(),wallet}),safe);
  assert.equal(calls,1,'CLAIM_BUNDLE_NO_FALLBACK');
 }
 let calls=0;const client=f.makeClient(()=>{calls++;return Response.json(valid());});
 for(const input of [{...sourceSelection(),wallet},{...canonicalSourceSelection(),wallet:'bad'},{...canonicalSourceSelection(),wallet,native_terms:null}]){
  await assert.rejects(client.readClaimQuoteBundle(token,selection(),input as any),safe);
 }
 await assert.rejects(client.readClaimQuoteBundle('bad',selection(),{...canonicalSourceSelection(),wallet}),safe);
 assert.equal(calls,0,'CLAIM_BUNDLE_BAD_SELECTION_PRE_FETCH');
 const oversized=JSON.stringify(valid())+' '.repeat(2*1024*1024);
 await assert.rejects(f.makeClient(()=>new Response(oversized,{headers:{'content-type':'application/json'}})).readClaimQuoteBundle(token,selection(),{...canonicalSourceSelection(),wallet}),safe);
});
test('current_source_ready_reload_uses_verified_native_terms_without_retaining_an_obsolete_intent',async()=>{
 const f=await lifecycleFixture();f.runState.intents=[];f.setCurrent(null);let calls=0;
 const client=f.makeClient((_url,options)=>{calls++;assert.equal(options.method,'GET');assert.equal(options.headers.authorization,undefined);return Response.json(sourceObservation());});
 const run=await client.readRun(selection());assert.deepEqual(run.intents,[]);
 await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);assert.equal(calls,0);
 const observation=await client.readCurrentSource(run,canonicalSourceSelection());
 assert.deepEqual(observation,sourceObservation());assert.equal(calls,1);assert.deepEqual(run.intents,[]);assert.ok(Object.isFrozen(observation));
 assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(observation),safe);
});
test('current_source_native_terms_agree_with_checked_known_intents_and_preserve_legacy_selection',async()=>{
 const f=await lifecycleFixture();let calls=0;const client=f.makeClient(()=>{calls++;return Response.json(sourceObservation());}),run=await client.readRun(selection());
 assert.deepEqual(await client.readCurrentSource(run,canonicalSourceSelection()),sourceObservation());
 assert.deepEqual(await client.readCurrentSource(run,sourceSelection()),sourceObservation());assert.equal(calls,2);
 for(const mutate of [(v:any)=>v.native_terms.original_terms.question.side=1,(v:any)=>v.native_terms.original_terms.opening_seq='3',(v:any)=>v.native_terms.question_key=source,(v:any)=>v.native_terms=null,(v:any)=>v.native_terms=false,(v:any)=>v.native_terms=0,(v:any)=>v.native_terms=undefined]){
  const bad=canonicalSourceSelection();mutate(bad);await assert.rejects(client.readCurrentSource(run,bad),safe);
 }assert.equal(calls,2);
});
test('current_source_ready_reload_refuses_foreign_future_or_malformed_canonical_terms_before_fetch',async()=>{
 const f=await lifecycleFixture();f.runState.intents=[];let calls=0;const client=f.makeClient(()=>{calls++;return Response.json(sourceObservation());}),run=await client.readRun(selection());
 for(const mutate of [(v:any)=>v.native_terms.original_terms.source_id=8,(v:any)=>v.native_terms.original_terms.fixture_id='92',(v:any)=>v.native_terms.original_terms.opening_seq='0',(v:any)=>v.native_terms.original_terms.opening_seq='5',(v:any)=>v.native_terms.original_terms.canonical_hex='00'.repeat(93),(v:any)=>v.native_terms.market_id=source,(v:any)=>v.native_terms.terms_hash=source,(v:any)=>v.native_terms.question_key=source,(v:any)=>v.native_terms.original_terms.question.period=2,(v:any)=>v.native_terms.extra=true,(v:any)=>v.native_terms.original_terms.extra=true,(v:any)=>v.native_terms.original_terms.question.extra=true,(v:any)=>delete v.native_terms.question_key,(v:any)=>v.extra=true,(v:any)=>v.native_terms=undefined,(v:any)=>v.native_terms=null]){
  const bad=canonicalSourceSelection();mutate(bad);await assert.rejects(client.readCurrentSource(run,bad),safe);
 }
 const foreign=await lifecycleFixture();foreign.runState.intents=[];foreign.runState.fixture_id='92';const foreignClient=foreign.makeClient(()=>{calls++;return Response.json(sourceObservation());});
 await assert.rejects(foreignClient.readCurrentSource(await foreignClient.readRun(selection()),canonicalSourceSelection()),safe);
 const beforeOpening=await lifecycleFixture();beforeOpening.runState.intents=[];beforeOpening.runState.cursor='3';const earlyClient=beforeOpening.makeClient(()=>{calls++;return Response.json(sourceObservation());});
 await assert.rejects(earlyClient.readCurrentSource(await earlyClient.readRun(selection()),canonicalSourceSelection()),safe);assert.equal(calls,0);
});
test('current_source_native_terms_capture_refuses_accessors_and_nonliteral_fields_without_reading_them',async()=>{
 const f=await lifecycleFixture();f.runState.intents=[];let calls=0,reads=0;const client=f.makeClient(()=>{calls++;return Response.json(sourceObservation());}),run=await client.readRun(selection());
 for(const accessor of ['selection','terms','original','question','array']){
  const bad=canonicalSourceSelection(),read=()=>{reads++;return 1;};
  if(accessor==='selection')Object.defineProperty(bad,'native_terms',{enumerable:true,get:read});
  else if(accessor==='terms')Object.defineProperty(bad.native_terms,'question_key',{enumerable:true,get:read});
  else if(accessor==='original')Object.defineProperty(bad.native_terms.original_terms,'opening_seq',{enumerable:true,get:read});
  else if(accessor==='question')Object.defineProperty(bad.native_terms.original_terms.question,'side',{enumerable:true,get:read});
  else Object.defineProperty(bad.native_terms.original_terms.outcome_order,'0',{enumerable:true,get:read});
  await assert.rejects(client.readCurrentSource(run,bad),safe);
 }
 for(const mutate of [(v:any)=>Object.defineProperty(v.native_terms,'question_key',{enumerable:false,value:fixture.question_key}),(v:any)=>v.native_terms[Symbol('extra')]=true,(v:any)=>v.native_terms.original_terms.outcome_order.extra=true,(v:any)=>delete v.native_terms.original_terms.outcome_order[0],(v:any)=>v.native_terms=Object.create(v.native_terms),(v:any)=>v.native_terms.original_terms=Object.create(v.native_terms.original_terms),(v:any)=>v.native_terms.original_terms.question=Object.create(v.native_terms.original_terms.question),(v:any)=>v.native_terms=new Proxy(v.native_terms,{})]){
  const bad=canonicalSourceSelection();mutate(bad);await assert.rejects(client.readCurrentSource(run,bad),safe);
 }assert.equal(reads,0);assert.equal(calls,0);
});
test('current_source_ready_reload_captures_canonical_terms_before_hash_await_and_http',async()=>{
 const f=await lifecycleFixture();f.runState.intents=[];const selected=canonicalSourceSelection();let calls=0;
 const client=f.makeClient(url=>{calls++;assert.ok(url.includes('/markets/'+fixture.market_id+'/current-source'));selected.native_terms.original_terms.question.period=2;return Response.json(sourceObservation());}),run=await client.readRun(selection());
 const pending=client.readCurrentSource(run,selected);selected.market_id=source;selected.terms_hash=source;selected.native_terms.question_key=source;selected.native_terms.original_terms.fixture_id='92';selected.native_terms.original_terms.outcome_order.reverse();
 assert.deepEqual(await pending,sourceObservation());assert.equal(calls,1);
});
test('current_source_ready_reload_checks_abort_after_canonical_verification_and_discards_http_completion',async()=>{
 const f=await lifecycleFixture();f.runState.intents=[];let calls=0;const client=f.makeClient(()=>{calls++;return Response.json(sourceObservation());}),run=await client.readRun(selection()),beforeFetch=new AbortController();
 const pending=client.readCurrentSource(run,canonicalSourceSelection(),{signal:beforeFetch.signal}),rejected=assert.rejects(pending,safe);beforeFetch.abort();await rejected;assert.equal(calls,0);
 let enter:()=>void=()=>{},release:()=>void=()=>{};const arrived=new Promise<void>(resolve=>enter=resolve),held=new Promise<void>(resolve=>release=resolve),abort=new AbortController();
 const heldClient=f.makeClient(async()=>{calls++;enter();await held;return Response.json(sourceObservation());}),heldRun=await heldClient.readRun(selection());
 const request=heldClient.readCurrentSource(heldRun,canonicalSourceSelection(),{signal:abort.signal}),discarded=assert.rejects(request,safe);
 assert.equal(await Promise.race([arrived.then(()=>true),discarded.then(()=>false)]),true,'canonical Ready selection must reach the read-only request');
 abort.abort();release();await discarded;assert.equal(calls,1);
});
test('current_source_is_anonymous_configured_frozen_observation_without_prepare_authority',async()=>{
 const f=await lifecycleFixture();f.setCurrent(null);let calls=0;
 const client=f.makeClient((url,options)=>{calls++;assert.equal(url,endpoint+'/v1/demo/runs/1/markets/'+fixture.market_id+'/current-source');assert.equal(options.method,'GET');assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');assert.equal(options.referrerPolicy,'no-referrer');assert.equal(options.headers.authorization,undefined);assert.equal(options.body,undefined);return Response.json(sourceObservation());});
 const run=await client.readRun(selection());assert.equal(typeof client.readCurrentSource,'function');const observation=await client.readCurrentSource(run,sourceSelection());
 assert.deepEqual(observation,sourceObservation());assert.equal(calls,1);assert.ok(Object.isFrozen(observation));assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(observation),safe);
});
test('current_source_safe_false_is_not_promoted_from_health_or_tracking_and_native_deadline_is_inclusive',async()=>{
 const f=await lifecycleFixture();let reply=sourceObservation();const client=f.makeClient(()=>Response.json(reply)),run=await client.readRun(selection());
 for(const delta of [{source_healthy:false,purchase_source_eligible:false,planner_reason:'source_unhealthy'},{market_status:'PAUSED',purchase_source_eligible:false,planner_reason:'awaiting_fence'},{market_status:'RESOLVED',purchase_source_eligible:false,planner_reason:'terminal'},{market_status:'VOID',purchase_source_eligible:false,planner_reason:'terminal'},{context_slot:'43',purchase_source_eligible:false,planner_reason:'stale_trigger'}]){
  reply={...sourceObservation(),...delta};assert.equal((await client.readCurrentSource(run,sourceSelection())).purchase_source_eligible,false);
 }
 reply={...sourceObservation(),context_slot:'43',config_seq:'2',admission_deadline_slot:'43'};assert.equal((await client.readCurrentSource(run,sourceSelection())).purchase_source_eligible,true);
 reply={...sourceObservation(),admission_deadline_slot:'0'};assert.equal((await client.readCurrentSource(run,sourceSelection())).purchase_source_eligible,true);
});
test('current_source_requires_checked_profile_and_same_client_checked_run_before_fetch',async()=>{
 const f=await lifecycleFixture();let calls=0;const noProfile=make(async()=>{calls++;return Response.json(progressed());}),unchecked=await noProfile.readRun(selection());calls=0;
 assert.equal(typeof noProfile.readCurrentSource,'function');await assert.rejects(noProfile.readCurrentSource(unchecked,sourceSelection()),safe);assert.equal(calls,0);
 const client=f.makeClient(()=>{calls++;return Response.json(sourceObservation());}),run=await client.readRun(selection());
 for(const bad of [structuredClone(run),{...run},new Proxy(run,{}),await f.makeClient().readRun(selection())])await assert.rejects(client.readCurrentSource(bad,sourceSelection()),safe);
 assert.equal(calls,0);
});
test('current_source_captures_closed_canonical_selection_and_abort_before_await',async()=>{
 const f=await lifecycleFixture();let calls=0;const client=f.makeClient(()=>{calls++;return Response.json(sourceObservation());}),run=await client.readRun(selection());
 for(const bad of [{...sourceSelection(),market_id:'A'.repeat(64)},{...sourceSelection(),market_id:zero},{...sourceSelection(),market_id:source},{...sourceSelection(),terms_hash:source},{...sourceSelection(),extra:true},{market_id:fixture.market_id},Object.create(sourceSelection())])await assert.rejects(client.readCurrentSource(run,bad),safe);assert.equal(calls,0);
 const selected=sourceSelection(),controller=new AbortController(),request={signal:controller.signal};const captured=f.makeClient(()=>{selected.market_id=source;request.signal=new AbortController().signal;controller.abort(Error(token));return Response.json(sourceObservation());}),capturedRun=await captured.readRun(selection());await assert.rejects(captured.readCurrentSource(capturedRun,selected,request),safe);
 const changed=sourceSelection(),mutating=f.makeClient(()=>{changed.market_id=source;changed.terms_hash=source;return Response.json(sourceObservation());}),mutatingRun=await mutating.readRun(selection());assert.equal((await mutating.readCurrentSource(mutatingRun,changed)).market_id,fixture.market_id);
 const aborted=new AbortController();aborted.abort();await assert.rejects(client.readCurrentSource(run,sourceSelection(),{signal:aborted.signal}),safe);assert.equal(calls,0);
});
test('current_source_cannot_acquire_a_run_with_ambiguous_or_contradictory_market_intents',async()=>{
 const f=await lifecycleFixture();let sourceCalls=0;
 for(const contradictory of [false,true]){
  const run=structuredClone(f.runState),duplicate=structuredClone(run.intents[0]!);duplicate.intent_id=source;if(contradictory)duplicate.terms_hash=source;run.intents.push(duplicate);
  const client=f.makeClient(()=>{sourceCalls++;return Response.json(sourceObservation());},{fetch:async(url:any)=>{if(String(url).endsWith('/runs/1'))return Response.json(run);sourceCalls++;return Response.json(sourceObservation());}});
  await assert.rejects(client.readRun(selection()),safe);
 }assert.equal(sourceCalls,0);
});
test('current_source_refuses_exact_run_host_terms_profile_and_projection_drift',async()=>{
 const f=await lifecycleFixture();let reply:any=sourceObservation();const client=f.makeClient(()=>Response.json(reply)),run=await client.readRun(selection());
 for(const [field,value] of [['run_id','2'],['fixture_id','92'],['cursor','5'],['context_slot','41'],['config_seq','0'],['profile_digest',source],['source_digest',profile],['projection_digest',source],['market_id',source],['terms_hash',source],['genesis',wallet],['program',wallet],['rpc_endpoint','http://127.0.0.1:8898/'],['source_anchor_unix_ms','1700000000001']]){
  reply={...sourceObservation(),[field as string]:value};assert.ok((wire as any).DemoSourceObservationSchema.safeParse(reply).success);await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);
 }
});
test('current_source_refuses_inconsistent_eligibility_and_closed_native_wire_drift',async()=>{
 const f=await lifecycleFixture();let reply:any=sourceObservation();const client=f.makeClient(()=>Response.json(reply)),run=await client.readRun(selection());
 for(const delta of [{source_healthy:false},{planner_reason:'awaiting_fence'},{market_status:'PAUSED'},{market_status:'RESOLVED'},{market_status:'VOID'},{context_slot:'43'}]){reply={...sourceObservation(),...delta};assert.ok((wire as any).DemoSourceObservationSchema.safeParse(reply).success);await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);}
 for(const [field,value] of [['schema_version',2],['mode','devnet'],['label','live'],['source_id','8'],['market_status','open'],['market_status','CLOSED'],['planner_reason','Ready'],['market_epoch','4294967296'],['market_epoch','01'],['market_epoch',0],['native_unix_ms','-1'],['native_unix_ms','18446744073709551616'],['source_anchor_unix_ms','01'],['context_slot','042'],['admission_deadline_slot','-1'],['config_seq',1],['extra',true]]){reply={...sourceObservation(),[field as string]:value};await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);}
});
test('current_source_reuses_bounded_strict_transport_with_safe_errors_timeout_and_no_retry',async()=>{
 const f=await lifecycleFixture();const redirected=Response.json(sourceObservation());Object.defineProperty(redirected,'redirected',{value:true});
 for(const response of [new Response('{}',{status:503,headers:{'content-type':'application/json'}}),new Response('{}',{status:302,headers:{location:'https://other.example'}}),new Response('{}',{headers:{'content-type':'text/plain'}}),new Response('x'.repeat(65537),{headers:{'content-type':'application/json'}}),new Response('{"schema_version":1,"schema_version":1}',{headers:{'content-type':'application/json'}}),redirected]){
  const client=f.makeClient(()=>response),run=await client.readRun(selection());await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);
 }
 let calls=0;const timeout=f.makeClient(()=>{calls++;return new Promise(()=>{});},{timeoutMs:10}),run=await timeout.readRun(selection());const start=Date.now();await assert.rejects(timeout.readCurrentSource(run,sourceSelection()),safe);assert.equal(calls,1);assert.ok(Date.now()-start<1000);
 const error=f.makeClient(()=>{throw Error(token+' secret');}),checked=await error.readRun(selection());await assert.rejects(error.readCurrentSource(checked,sourceSelection()),safe);
});
const originalSelection=()=>({run_id:'1',intent_id:'e'.repeat(64)});
async function lifecycleFixture(mode:'local-rehearsal'|'devnet'='local-rehearsal'){
 const pair=await generateKeyPair(),payer=await getAddressFromPublicKey(pair.publicKey);
 const pins={schemaVersion:1,rpcUrl:mode==='devnet'?api.DEVNET_RPC_URL:'http://127.0.0.1:8899/',expectedGenesisHash:genesis,programAddress:program,configAddress:wallet,mintAddress:other,elfSha256:'a'.repeat(64),elfByteLength:100,abiSha256:'b'.repeat(64),roles:{admin:payer,creatorAuthority:payer,resolverAuthority:payer,pauserAuthority:payer},treasuryDestination:wallet,referralVault:other,upgradeAuthority:mode==='devnet'?payer:null};
 const configured=(api as any)[mode==='devnet'?'admitDevnetProfile':'admitLocalRehearsalProfile'](pins);
 const selectedBinding={...binding(),operatorWallet:payer,roles:pins.roles};
 const original={...intent(),required_wallets:[payer]},runState={...progressed(),operator_wallet:payer,intents:[original]};
 const base=setTransactionMessageLifetimeUsingBlockhash({blockhash:blockhash(other),lastValidBlockHeight:200n},setTransactionMessageFeePayer(payer,createTransactionMessage({version:'legacy'})));
 const message=appendTransactionMessageInstruction({programAddress:address(program),accounts:[],data:new Uint8Array([1,2])},setTransactionMessageComputeUnitPrice(0n,setTransactionMessageComputeUnitLimit(300000,base)));
 const transaction=compileTransaction(message),messageHash=await hashBytes(transaction.messageBytes);
 const preparation={schema_version:1,packet_version:3,mode,endpoint:pins.rpcUrl,run_id:'1',intent_id:original.intent_id,preparation_id:'f'.repeat(64),fixture_id:'91',source_digest:source,profile_digest:profile,genesis,program,operator_wallet:payer,expected_cursor:'4',original_intent:original,admitted_context_slot:'42',blockhash_context_slot:'43',config_seq:'1',blockhash:other,last_valid_block_height:'200',compute_unit_price_micro_lamports:'0',compute_unit_limit:300000,expected_message_sha256:messageHash,required_wallets:[payer]};
 let active:any={...await session(),wallet:payer};
 const calls:any[]=[];
 const makeClient=(respond:(url:string,options:any)=>Promise<Response>|Response=()=>Response.json(preparation),extra:any={},givenProfile:any=configured)=>
  (api as any).createDemoApi(endpoint,selectedBinding,{fetch:async(url:any,options:any)=>{calls.push({url:String(url),options});return String(url).endsWith('/runs/1')?Response.json(runState):respond(String(url),options);},now,currentSession:()=>active,...extra},givenProfile);
 const signed=async(handle:any)=>{
  const captured=(api as any).snapshotDemoLifecycleBinding(handle),current={payer,genesisHash:genesis,reviewFingerprint:'a'.repeat(64),lifecycleProfile:configured,lifecycleBinding:captured};
  const prepared=await api.prepareOperation({...current,transaction,reviewedMessageBytes:transaction.messageBytes,requiredSigners:[payer],programAddress:program,blockhash:other,lastValidBlockHeight:'200'});
  const wire=new Uint8Array(getTransactionEncoder().encode({...transaction,signatures:{[payer]:await signBytes(pair.privateKey,transaction.messageBytes)}}));
  return api.verifySignedOperation(prepared,wire,current);
 };
 const status=(overrides:any={})=>({schema_version:1,label:'reconstruction',preparation:structuredClone(preparation),signature:null,wire_sha256:null,transport:'Planned',attempted:false,accounts_satisfied:false,observation_context_slot:'0',persisted_source_eligible:false,...overrides});
 return {configured,pins,selectedBinding,original,runState,preparation,calls,makeClient,signed,status,current:()=>active,setCurrent:(value:any)=>active=value};
}
const uncertain=(error:unknown)=>error instanceof (api as any).DemoApiError&&(error as any).code==='unknown'&&(error as any).message==='Demo API outcome unknown';

async function durableLifecycleFixture(){
 const f=await lifecycleFixture(),original=f.makeClient(),run=await original.readRun(selection()),handle=await original.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());
 const packet=await f.signed(handle);f.calls.length=0;return {...f,packet,handle};
}
test('lifecycle_persisted_anonymous_tracking_binds_the_crypto_original_without_granting_a_handle',async()=>{
 const f=await durableLifecycleFixture();f.setCurrent(null);
 for(const transport of ['Planned','Signed','Unknown'] as const){
  f.calls.length=0;const signed=transport!=='Planned',native=f.status({transport,signature:signed?f.packet.signature:null,wire_sha256:signed?f.packet.wireSha256:null,attempted:transport==='Unknown'});
  const client=f.makeClient(()=>Response.json(native)),captured=JSON.stringify(f.packet);
  assert.equal(typeof client.readPersistedIntent,'function');const value=await client.readPersistedIntent(JSON.parse(captured));assert.deepEqual(value,native);assert.equal(JSON.stringify(f.packet),captured);
  assert.deepEqual(f.calls.map(c=>c.options.method),['GET']);assert.equal(f.calls[0].options.headers.authorization,undefined);assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(value.preparation),safe);
 }
});
test('lifecycle_persisted_tracking_refuses_schema_valid_native_custody_substitution_in_a_fresh_api',async()=>{
 const f=await durableLifecycleFixture();f.setCurrent(null);
 for(const mutate of [(p:any)=>p.source_digest='a'.repeat(64),(p:any)=>p.expected_cursor='5',(p:any)=>p.profile_digest=source,(p:any)=>p.preparation_id=source,(p:any)=>p.expected_message_sha256=source,(p:any)=>p.blockhash=wallet,(p:any)=>p.last_valid_block_height='201',(p:any)=>p.admitted_context_slot='43',(p:any)=>p.blockhash_context_slot='44',(p:any)=>p.config_seq='2',(p:any)=>p.compute_unit_price_micro_lamports='1',(p:any)=>p.compute_unit_limit++,(p:any)=>p.original_intent.basis.projection_digest=source]){
  const native=f.status();mutate(native.preparation);assert.ok(wire.DemoLifecycleStatusSchema.safeParse(native).success);f.calls.length=0;const client=f.makeClient(()=>Response.json(native));
  assert.equal(typeof client.readPersistedIntent,'function');await assert.rejects(client.readPersistedIntent(f.packet),safe);assert.deepEqual(f.calls.map(c=>c.options.method),['GET']);
 }
 for(const delta of [{signature:'1'.repeat(64),wire_sha256:f.packet.wireSha256,transport:'Signed'},{signature:f.packet.signature,wire_sha256:source,transport:'Signed'}]){
  const native=f.status(delta);assert.ok(wire.DemoLifecycleStatusSchema.safeParse(native).success);f.calls.length=0;await assert.rejects(f.makeClient(()=>Response.json(native)).readPersistedIntent(f.packet),safe);assert.deepEqual(f.calls.map(c=>c.options.method),['GET']);
 }
});
test('lifecycle_persisted_tracking_requires_original_crypto_and_profile_before_get_and_checks_abort_after_await',async()=>{
 const f=await durableLifecycleFixture();f.setCurrent(null);
 for(const mutate of [(p:any)=>p.signature='1'.repeat(64),(p:any)=>p.wireSha256=source,(p:any)=>p.payer=wallet,(p:any)=>p.genesisHash=wallet,(p:any)=>p.programAddress=wallet,(p:any)=>delete p.lifecycleBinding.sourceDigest,(p:any)=>p.lifecycleBinding.configuredProfile.elfSha256=source]){
  f.calls.length=0;const packet=structuredClone(f.packet);mutate(packet);const client=f.makeClient(()=>Response.json(f.status()));assert.equal(typeof client.readPersistedIntent,'function');await assert.rejects(client.readPersistedIntent(packet),safe);assert.equal(f.calls.length,0);
 }
 const abort=new AbortController();let enter:()=>void=()=>{},release:()=>void=()=>{};const arrived=new Promise<void>(r=>enter=r),held=new Promise<void>(r=>release=r),client=f.makeClient(async()=>{enter();await held;return Response.json(f.status());});
 const pending=client.readPersistedIntent(f.packet,{signal:abort.signal}),rejected=assert.rejects(pending,safe);await arrived;abort.abort();release();await rejected;assert.ok(f.calls.every(c=>c.options.method==='GET'));
});
test('lifecycle_full_profile_control_post_fences_current_scope_after_token_digest_while_legacy_controls_remain_valid',async(t)=>{
 for(const operation of ['start','advance']){
  const f=await lifecycleFixture(),s=f.current(),client=f.makeClient(()=>Response.json(operation==='start'?{...f.runState,cursor:'0',projection_digest:null,intents:[]}:{...f.runState,cursor:'5',context_slot:'44',projection_digest:'a'.repeat(64)})),previous=await client.readRun(selection());let enter:()=>void=()=>{},release:()=>void=()=>{};const arrived=new Promise<void>(r=>enter=r),held=new Promise<void>(r=>release=r);
  const digest=crypto.subtle.digest.bind(crypto.subtle),spy=t.mock.method(crypto.subtle,'digest',async(algorithm:AlgorithmIdentifier,data:BufferSource)=>{const bytes=ArrayBuffer.isView(data)?new Uint8Array(data.buffer,data.byteOffset,data.byteLength):new Uint8Array(data);if(new TextDecoder().decode(bytes)===token){enter();await held;}return digest(algorithm,data);});
  const pending=operation==='start'?client.startRun(s,start()):client.advanceRun(s,previous,{request_id:'advance-lifecycle',expected_cursor:'4',through_seq:'5',consent_version:1}),rejected=assert.rejects(pending,safe);await arrived;f.setCurrent(null);release();await rejected;assert.equal(f.calls.filter(c=>c.options.method==='POST').length,0);spy.mock.restore();
 }
 const legacy=make(fake(state()));assert.deepEqual(await legacy.startRun(await session(),start()),state());
});
test('lifecycle_persisted_submit_recovers_planned_signed_unknown_without_prepare_or_lifetime_refresh',async()=>{
 for(const transport of ['Planned','Signed','Unknown'] as const){
  const f=await durableLifecycleFixture(),signed=transport!=='Planned';
  const prior=f.status({transport,signature:signed?f.packet.signature:null,wire_sha256:signed?f.packet.wireSha256:null,attempted:transport==='Unknown',observation_context_slot:'44'});
  const result=f.status({transport:'Unknown',signature:f.packet.signature,wire_sha256:f.packet.wireSha256,attempted:true,observation_context_slot:'45'});
  const client=f.makeClient((url)=>Response.json(url.endsWith('/submit')?result:prior));
  assert.equal(typeof client.submitPersistedIntent,'function');
  const captured=JSON.stringify(f.packet),value=await client.submitPersistedIntent(f.current(),JSON.parse(captured));
  assert.equal(value.transport,'Unknown');assert.equal(value.accounts_satisfied,false);assert.equal(JSON.stringify(f.packet),captured);
  assert.deepEqual(f.calls.map(c=>c.options.method),['GET','POST']);assert.ok(f.calls.every(c=>!c.url.endsWith('/prepare')));
  assert.equal(f.calls[0].options.headers.authorization,undefined);assert.equal(f.calls[1].options.headers.authorization,'Bearer '+token);
  assert.deepEqual(JSON.parse(f.calls[1].options.body),{preparation_id:f.preparation.preparation_id,wire_base64:f.packet.wireBase64});
  assert.equal(value.preparation.blockhash,f.packet.blockhash);assert.equal(value.preparation.last_valid_block_height,f.packet.lastValidBlockHeight);
  assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(value.preparation),safe);
 }
});
test('lifecycle_persisted_unknown_explicit_retry_reuses_durable_wire_after_lost_response',async()=>{
 const f=await durableLifecycleFixture(),prior=f.status({transport:'Signed',signature:f.packet.signature,wire_sha256:f.packet.wireSha256,observation_context_slot:'44'});let posts=0;
 const client=f.makeClient((url)=>{if(url.endsWith('/submit')){posts++;throw Error('lost response');}return Response.json(prior);});
 assert.equal(typeof client.submitPersistedIntent,'function');
 await assert.rejects(client.submitPersistedIntent(f.current(),f.packet),uncertain);assert.equal(posts,1);
 await assert.rejects(client.submitPersistedIntent(f.current(),JSON.parse(JSON.stringify(f.packet))),uncertain);assert.equal(posts,2);
 const bodies=f.calls.filter(c=>c.url.endsWith('/submit')).map(c=>JSON.parse(c.options.body));assert.deepEqual(bodies[0],bodies[1]);
 assert.ok(f.calls.every(c=>!c.url.endsWith('/prepare')));
});
test('lifecycle_persisted_reload_refuses_changed_native_source_cursor_message_profile_or_cu_before_post',async()=>{
 const f=await durableLifecycleFixture();
 for(const mutate of [(p:any)=>p.source_digest='a'.repeat(64),(p:any)=>p.expected_cursor='5',(p:any)=>p.profile_digest=source,(p:any)=>p.preparation_id=source,(p:any)=>p.expected_message_sha256=source,(p:any)=>p.blockhash=wallet,(p:any)=>p.last_valid_block_height='201',(p:any)=>p.admitted_context_slot='43',(p:any)=>p.blockhash_context_slot='44',(p:any)=>p.compute_unit_price_micro_lamports='1',(p:any)=>p.compute_unit_limit++,(p:any)=>p.original_intent.basis.projection_digest=source]){
  const value=f.status();mutate(value.preparation);f.calls.length=0;const client=f.makeClient(()=>Response.json(value));
  assert.equal(typeof client.submitPersistedIntent,'function');await assert.rejects(client.submitPersistedIntent(f.current(),f.packet),safe);
  assert.ok(f.calls.every(c=>c.options.method==='GET'));
 }
 for(const delta of [{signature:'1'.repeat(64),wire_sha256:f.packet.wireSha256,transport:'Signed'},{signature:f.packet.signature,wire_sha256:source,transport:'Signed'},{transport:'Conflict'}]){
  f.calls.length=0;const client=f.makeClient(()=>Response.json(f.status(delta)));await assert.rejects(client.submitPersistedIntent(f.current(),f.packet),safe);assert.ok(f.calls.every(c=>c.options.method==='GET'));
 }
});
test('lifecycle_persisted_submit_requires_crypto_and_current_operator_session_before_get_and_after_get',async()=>{
 const f=await durableLifecycleFixture();
 for(const mutate of [(p:any)=>p.signature='1'.repeat(64),(p:any)=>p.wireSha256=source,(p:any)=>p.payer=wallet,(p:any)=>delete p.lifecycleBinding.sourceDigest,(p:any)=>delete p.lifecycleBinding.expectedCursor,(p:any)=>p.lifecycleBinding.configuredProfile.elfSha256=source]){
  f.calls.length=0;const packet=JSON.parse(JSON.stringify(f.packet));mutate(packet);const client=f.makeClient(()=>Response.json(f.status()));
  assert.equal(typeof client.submitPersistedIntent,'function');await assert.rejects(client.submitPersistedIntent(f.current(),packet),safe);assert.equal(f.calls.length,0);
 }
 for(const delta of [null,{...f.current(),expires_at:'1700000000'},{...f.current(),wallet}]){
  f.calls.length=0;const client=f.makeClient(()=>Response.json(f.status()));const supplied=f.current();f.setCurrent(delta);
  await assert.rejects(client.submitPersistedIntent(supplied,f.packet),safe);assert.equal(f.calls.length,0);f.setCurrent(supplied);
 }
 let release:()=>void=()=>{},enter:()=>void=()=>{};const held=new Promise<void>(r=>release=r),entered=new Promise<void>(r=>enter=r);
 const client=f.makeClient(async()=>{enter();await held;return Response.json(f.status());}),supplied=f.current(),pending=client.submitPersistedIntent(supplied,f.packet);
 await entered;f.setCurrent(null);release();await assert.rejects(pending,safe);assert.equal(f.calls.filter(c=>c.options.method==='POST').length,0);
});
test('lifecycle_persisted_submit_missing_tracking_refuses_and_post_unknown_never_refreshes_preparation',async()=>{
 const f=await durableLifecycleFixture();let client=f.makeClient(()=>new Response('',{status:404}));assert.equal(typeof client.submitPersistedIntent,'function');
 await assert.rejects(client.submitPersistedIntent(f.current(),f.packet),safe);assert.equal(f.calls.length,1);
 f.calls.length=0;client=f.makeClient((url)=>Response.json(url.endsWith('/submit')?f.status():f.status()));
 await assert.rejects(client.submitPersistedIntent(f.current(),f.packet),uncertain);assert.deepEqual(f.calls.map(c=>c.options.method),['GET','POST']);
});

test('lifecycle_prepare_checks_native_pins_and_grants_only_the_original_frozen_handle',async()=>{
 const f=await lifecycleFixture(),client=f.makeClient(),run=await client.readRun(selection());
 const handle=await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());
 assert.deepEqual(handle,f.preparation);assert.ok(Object.isFrozen(handle.original_intent.original_terms.question));
 const captured=(api as any).snapshotDemoLifecycleBinding(handle);
 const native=(api as any).snapshotDemoLifecyclePreparation(handle);assert.equal(native.compute_unit_limit,300000);assert.deepEqual(native,handle);assert.ok(Object.isFrozen(native.original_intent.basis));
 assert.equal(captured.blockhashContextSlot,'43');assert.equal(captured.lastValidBlockHeight,'200');assert.deepEqual(captured.configuredProfile,f.pins);
 assert.equal(captured.originalIntent.basis.seq,'4');
 for(const copied of [f.preparation,{...handle},structuredClone(handle),JSON.parse(JSON.stringify(handle))]){assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(copied),safe);assert.throws(()=>(api as any).snapshotDemoLifecyclePreparation(copied),safe);}
 const sent=f.calls.at(-1);assert.equal(sent.url,endpoint+'/v1/demo/runs/1/intents/'+f.original.intent_id+'/prepare');assert.deepEqual(JSON.parse(sent.options.body),prepareBody());assert.equal(sent.options.headers.authorization,'Bearer '+token);
});
test('lifecycle_preparation_refuses_closed_shape_pin_terms_role_cursor_cu_and_lifetime_substitution',async()=>{
 const f=await lifecycleFixture();
 const mutations=[(v:any)=>v.secret=token,(v:any)=>v.packet_version=2,(v:any)=>v.mode='devnet',(v:any)=>v.endpoint=api.DEVNET_RPC_URL,(v:any)=>v.profile_digest=source,(v:any)=>v.source_digest=profile,(v:any)=>v.run_id='2',(v:any)=>v.intent_id=source,(v:any)=>v.fixture_id='92',(v:any)=>v.genesis=wallet,(v:any)=>v.program=wallet,(v:any)=>v.operator_wallet=wallet,(v:any)=>v.expected_cursor='5',(v:any)=>v.compute_unit_price_micro_lamports='1',(v:any)=>delete v.compute_unit_limit,(v:any)=>v.compute_unit_limit=0,(v:any)=>v.compute_unit_limit=4294967296,(v:any)=>v.compute_unit_limit=1.5,(v:any)=>v.blockhash_context_slot='41',(v:any)=>v.admitted_context_slot='41',(v:any)=>v.config_seq='0',(v:any)=>v.blockhash='invalid',(v:any)=>v.last_valid_block_height='0200',(v:any)=>v.expected_message_sha256=zero,(v:any)=>v.required_wallets=[wallet],(v:any)=>v.original_intent.required_wallets=[wallet],(v:any)=>v.original_intent.basis.seq='5',(v:any)=>v.original_intent.original_terms.canonical_hex=zero,(v:any)=>v.original_intent.terms_hash=source,(v:any)=>v.original_intent.expected=fixture.observed,(v:any)=>v.preparation_id=zero];
 for(const mutate of mutations){const bad=structuredClone(f.preparation);mutate(bad);const client=f.makeClient(()=>Response.json(bad)),run=await client.readRun(selection());await assert.rejects(client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody()),bad.compute_unit_limit===1.5?uncertain:safe);}
});
test('lifecycle_prepare_requires_private_full_profile_current_auth_and_same_api_run',async()=>{
 const f=await lifecycleFixture();
 for(const given of [undefined,{...f.configured},structuredClone(f.configured),new Proxy(f.configured,{})]){
  if(given===undefined){const client=(api as any).createDemoApi(endpoint,f.selectedBinding,{fetch:fake(f.runState),now,currentSession:f.current});await assert.rejects(client.prepareIntent(f.current(),await client.readRun(selection()),f.original.intent_id,prepareBody()),safe);}
  else assert.throws(()=>f.makeClient(undefined,{},given),safe);
 }
 const noAuth=f.makeClient(undefined,{currentSession:undefined}),run=await noAuth.readRun(selection());await assert.rejects(noAuth.prepareIntent(f.current(),run,f.original.intent_id,prepareBody()),safe);
 const client=f.makeClient(),checked=await client.readRun(selection());
 for(const badRun of [structuredClone(checked),await f.makeClient().readRun(selection())])await assert.rejects(client.prepareIntent(f.current(),badRun,f.original.intent_id,prepareBody()),safe);
 for(const bad of [{...prepareBody(),expected_cursor:'3'},{...prepareBody(),expected_cursor:'04'},{...prepareBody(),consent_version:2},{...prepareBody(),compute_unit_price_micro_lamports:'18446744073709551616'},{...prepareBody(),extra:true}])await assert.rejects(client.prepareIntent(f.current(),checked,f.original.intent_id,bad),safe);
 for(const id of ['E'.repeat(64),'0'.repeat(64),source,'../escape'])await assert.rejects(client.prepareIntent(f.current(),checked,id,prepareBody()),safe);
 const incompatible={...f.selectedBinding,roles:{...f.selectedBinding.roles,pauserAuthority:wallet}};assert.throws(()=>(api as any).createDemoApi(endpoint,incompatible,{fetch:fake(f.runState),now,currentSession:f.current},f.configured),safe);
});
test('lifecycle_same_original_retry_never_refreshes_lifetime_or_changes_prepare_payload',async()=>{
 const f=await lifecycleFixture();let count=0;
 const client=f.makeClient(()=>Response.json(count++<2?f.preparation:{...f.preparation,last_valid_block_height:'201',blockhash_context_slot:'44'})),run=await client.readRun(selection());
 const first=await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());
 assert.deepEqual(await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody()),first);
 const before=f.calls.length;await assert.rejects(client.prepareIntent(f.current(),run,f.original.intent_id,{...prepareBody(),compute_unit_price_micro_lamports:'1'}),safe);assert.equal(f.calls.length,before);
 await assert.rejects(client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody()),safe);
});
test('lifecycle_snapshot_precedes_await_and_auth_generation_logout_expiry_fence_return',async()=>{
 const f=await lifecycleFixture();let release:()=>void=()=>{},entered:()=>void=()=>{};
 const arrival=new Promise<void>(resolve=>entered=resolve),wait=new Promise<void>(resolve=>release=resolve);
 const client=f.makeClient(async()=>{entered();await wait;return Response.json(f.preparation);}),run=await client.readRun(selection()),body=prepareBody(),s=f.current();
 const pending=client.prepareIntent(s,run,f.original.intent_id,body);body.compute_unit_price_micro_lamports='9';await arrival;assert.equal(JSON.parse(f.calls.at(-1).options.body).compute_unit_price_micro_lamports,'0');
 f.setCurrent({...s,session_version:'2'});release();await assert.rejects(pending,safe);
 for(const change of [(x:any)=>({...x,token:'B'.repeat(43)}),(x:any)=>({...x,session_binding:source}),(x:any)=>({...x,genesis:wallet}),(x:any)=>({...x,wallet}),()=>null]){
  f.setCurrent(s);const changed=f.makeClient(()=>{f.setCurrent(change(s));return Response.json(f.preparation);}),checked=await changed.readRun(selection());await assert.rejects(changed.prepareIntent(s,checked,f.original.intent_id,prepareBody()),safe);
 }
 let time=now();f.setCurrent({...s,expires_at:'1700000001'});const expired=f.makeClient(()=>{time+=1000;return Response.json(f.preparation);},{now:()=>time}),checked=await expired.readRun(selection());await assert.rejects(expired.prepareIntent(f.current(),checked,f.original.intent_id,prepareBody()),safe);
});
test('lifecycle_submit_verifies_original_signed_packet_before_the_only_canonical_wire_post',async()=>{
 const f=await lifecycleFixture();let packet:any;
 const client=f.makeClient(url=>Response.json(url.endsWith('/prepare')?f.preparation:f.status({signature:packet.signature,wire_sha256:packet.wireSha256,transport:'Unknown',attempted:true}))),run=await client.readRun(selection()),handle=await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());packet=await f.signed(handle);
 const result=await client.submitIntent(f.current(),handle,packet);assert.equal(result.transport,'Unknown');assert.equal(result.accounts_satisfied,false);
 const sent=f.calls.at(-1);assert.equal(sent.url,endpoint+'/v1/demo/runs/1/intents/'+f.original.intent_id+'/submit');assert.deepEqual(JSON.parse(sent.options.body),{preparation_id:f.preparation.preparation_id,wire_base64:packet.wireBase64});
 const before=f.calls.length;
 for(const badHandle of [{...handle},structuredClone(handle),await (async()=>{const otherClient=f.makeClient(),otherRun=await otherClient.readRun(selection());return otherClient.prepareIntent(f.current(),otherRun,f.original.intent_id,prepareBody());})()])await assert.rejects(client.submitIntent(f.current(),badHandle,packet),safe);
 for(const badPacket of [{...packet,packetVersion:2},{...packet,payer:wallet},{...packet,messageSha256:source},{...packet,wireBase64:packet.wireBase64.slice(0,-4)+'AAAA'},{...packet,lifecycleBinding:{...packet.lifecycleBinding,preparationId:source}},{...packet,lifecycleBinding:{...packet.lifecycleBinding,configuredProfile:{...packet.lifecycleBinding.configuredProfile,elfSha256:source}}}])await assert.rejects(client.submitIntent(f.current(),handle,badPacket),safe);
 assert.equal(f.calls.length,before+2);
});
test('lifecycle_lost_submit_response_is_unknown_no_auto_retry_and_original_status_survives_logout',async()=>{
 const f=await lifecycleFixture();let packet:any,submits=0;
 const client=f.makeClient(url=>{if(url.endsWith('/prepare'))return Response.json(f.preparation);if(url.endsWith('/submit')){submits++;throw Error(token);}return Response.json(f.status({signature:packet.signature,wire_sha256:packet.wireSha256,transport:'Unknown',attempted:true,observation_context_slot:'44'}));}),run=await client.readRun(selection()),handle=await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());packet=await f.signed(handle);
 await assert.rejects(client.submitIntent(f.current(),handle,packet),uncertain);assert.equal(submits,1);
 f.setCurrent(null);const status=await client.readIntent(originalSelection());assert.equal(status.transport,'Unknown');assert.equal(status.persisted_source_eligible,false);assert.deepEqual(status.preparation,handle);
 assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(status.preparation),safe);const sent=f.calls.at(-1);assert.equal(sent.options.method,'GET');assert.equal(sent.options.headers.authorization,undefined);
 await assert.rejects(client.submitIntent(await session(),handle,packet),safe);assert.equal(submits,1);
});
test('lifecycle_submit_captures_signed_packet_and_fences_changed_current_session_across_crypto_await',async()=>{
 const f=await lifecycleFixture();let packet:any;
 const client=f.makeClient(url=>Response.json(url.endsWith('/prepare')?f.preparation:f.status({signature:packet.signature,wire_sha256:packet.wireSha256,transport:'Signed'}))),run=await client.readRun(selection()),handle=await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());packet=await f.signed(handle);
 const raw=structuredClone(packet),pending=client.submitIntent(f.current(),handle,raw);raw.wireBase64='AAAA';raw.lifecycleBinding.preparationId=source;assert.equal((await pending).signature,packet.signature);
 const before=f.calls.length,s=f.current(),changed=client.submitIntent(s,handle,packet);f.setCurrent({...s,session_version:'2'});await assert.rejects(changed,safe);assert.equal(f.calls.length,before);
});
test('lifecycle_submit_rejects_invalid_cryptographic_signature_and_retry_review_replacement',async()=>{
 const f=await lifecycleFixture();let packet:any;
 const client=f.makeClient(url=>Response.json(url.endsWith('/prepare')?f.preparation:f.status({signature:packet.signature,wire_sha256:packet.wireSha256,transport:'Unknown',attempted:true}))),run=await client.readRun(selection()),handle=await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());packet=await f.signed(handle);
 const bytes=api.decodeBase64(packet.wireBase64);bytes[4]=bytes[4]!^1;const mutated=getTransactionDecoder().decode(bytes),signature=getBase58Decoder().decode(mutated.signatures[address(packet.payer)]!);
 const before=f.calls.length;await assert.rejects(client.submitIntent(f.current(),handle,{...packet,wireBase64:api.encodeBase64(bytes),wireSha256:await hashBytes(bytes),signature}),safe);assert.equal(f.calls.length,before);
 await client.submitIntent(f.current(),handle,packet);await client.submitIntent(f.current(),handle,structuredClone(packet));const sent=f.calls.length;
 await assert.rejects(client.submitIntent(f.current(),handle,{...packet,reviewFingerprint:source}),safe);assert.equal(f.calls.length,sent);
});
test('lifecycle_tracking_preserves_original_packet_and_separates_transport_accounts_and_source',async()=>{
 const f=await lifecycleFixture();
 for(const transport of ['Planned','Signed','Unknown','ObservedPending','FinalizedSuccess','FinalizedError','ExpiredUnresolved','Conflict']){
  const signed=transport!=='Planned',value=f.status({transport,signature:signed?'1'.repeat(64):null,wire_sha256:signed?source:null,attempted:['Unknown','ObservedPending','FinalizedSuccess','FinalizedError'].includes(transport),accounts_satisfied:transport==='FinalizedError',observation_context_slot:'44'});
  const client=f.makeClient(()=>Response.json(value));f.setCurrent(null);const result=await client.readIntent(originalSelection());assert.equal(result.transport,transport);assert.equal(result.accounts_satisfied,transport==='FinalizedError');assert.equal(result.persisted_source_eligible,false);assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(result.preparation),safe);
 }
 for(const mutate of [(v:any)=>v.token=token,(v:any)=>v.transport='finalized-success',(v:any)=>v.signature='bad',(v:any)=>v.wire_sha256=source,(v:any)=>v.attempted=true,(v:any)=>v.preparation.original_intent.terms_hash=source,(v:any)=>v.preparation.run_id='2',(v:any)=>v.preparation.expected_message_sha256=zero,(v:any)=>v.observation_context_slot='044']){const bad=f.status();mutate(bad);await assert.rejects(f.makeClient(()=>Response.json(bad)).readIntent(originalSelection()),safe);}
});
test('lifecycle_original_status_detects_message_lifetime_or_observation_replacement',async()=>{
 const f=await lifecycleFixture();let reply:any=f.preparation;
 const client=f.makeClient(()=>Response.json(reply)),run=await client.readRun(selection()),handle=await client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody());
 reply=f.status({observation_context_slot:'44'});await client.readIntent(originalSelection());
 for(const delta of [{last_valid_block_height:'201'},{blockhash_context_slot:'44'},{expected_message_sha256:source},{preparation_id:source},{expected_cursor:'5'}]){reply=f.status({preparation:{...handle,...delta},observation_context_slot:'44'});await assert.rejects(client.readIntent(originalSelection()),safe);}
 reply=f.status({observation_context_slot:'43'});await assert.rejects(client.readIntent(originalSelection()),safe);
});
test('lifecycle_wire_schemas_are_closed_exact_and_reuse_the_existing_native_intent',async()=>{
 const f=await lifecycleFixture(),schemas=wire as any;
 assert.ok(schemas.DemoPrepareIntentRequestSchema.safeParse(prepareBody()).success);assert.ok(schemas.DemoLifecyclePreparationSchema.safeParse(f.preparation).success);assert.ok(schemas.DemoLifecycleStatusSchema.safeParse(f.status()).success);
 for(const bad of [{...f.preparation,packet_version:2},{...f.preparation,message_base64:'AAAA'},{...f.preparation,original_intent:{...f.original,extra:true}},{...f.preparation,last_valid_block_height:'18446744073709551616'}])assert.equal(schemas.DemoLifecyclePreparationSchema.safeParse(bad).success,false);
 for(const bad of [{preparation_id:source,wire_base64:'AB=='},{preparation_id:source,wire_base64:'A'.repeat(1644)},{preparation_id:source,wire_base64:'A'.repeat(1648)},{preparation_id:source,wire_base64:'AAAA',token}]){
  assert.equal(schemas.DemoSubmitIntentRequestSchema.safeParse(bad).success,false);
 }
 assert.equal(schemas.DemoSubmitIntentRequestSchema.safeParse({preparation_id:source,wire_base64:api.encodeBase64(new Uint8Array(1232))}).success,true);
});
test('lifecycle_transport_bounds_strict_json_and_deadline_refuse_without_automatic_send_retry',async()=>{
 const f=await lifecycleFixture();
 for(const response of [new Response('{}',{status:409,headers:{'content-type':'application/json'}}),new Response('{"schema_version":1,"schema_version":1}',{headers:{'content-type':'application/json'}}),new Response('x'.repeat(1048577),{headers:{'content-type':'application/json'}})]){
  const client=f.makeClient(()=>response),run=await client.readRun(selection());await assert.rejects(client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody()),uncertain);
 }
 let calls=0;const timeout=f.makeClient(()=>{calls++;return new Promise(()=>{});},{timeoutMs:10}),run=await timeout.readRun(selection());await assert.rejects(timeout.prepareIntent(f.current(),run,f.original.intent_id,prepareBody()),uncertain);assert.equal(calls,1);
});

test('local_lifecycle_default_transport_waits_past_ten_seconds_without_retry',async(context)=>{
 const f=await lifecycleFixture();
 context.mock.timers.enable({apis:['setTimeout','Date']});
 try{
  let entered!:()=>void,reply!:(response:Response)=>void;
  const requested=new Promise<void>(resolve=>{entered=resolve;});
  const client=f.makeClient(()=>new Promise<Response>(resolve=>{reply=resolve;entered();}));
  const run=await client.readRun(selection());
  const result=client.prepareIntent(f.current(),run,f.original.intent_id,prepareBody()).then((value:unknown)=>({value}),(error:unknown)=>({error}));
  await requested;context.mock.timers.tick(10_001);reply(Response.json(f.preparation));
  const outcome=await result;assert.ok('value' in outcome,'local request aborted before its finite transport budget');
  assert.equal((api as any).snapshotDemoLifecyclePreparation(outcome.value).preparation_id,f.preparation.preparation_id);
  assert.equal(f.calls.filter(call=>call.url.endsWith('/prepare')).length,1);
  let enteredAgain!:()=>void;
  const requestedAgain=new Promise<void>(resolve=>{enteredAgain=resolve;});
  const stalled=f.makeClient(()=>{enteredAgain();return new Promise<Response>(()=>{});});
  const stalledRun=await stalled.readRun(selection());
  const refused=stalled.prepareIntent(f.current(),stalledRun,f.original.intent_id,prepareBody()).then(()=>null,(error:unknown)=>error);
  await requestedAgain;context.mock.timers.tick(60_001);
  assert.ok(uncertain(await refused),'local transport must stop at its finite deadline');
  assert.equal(f.calls.filter(call=>call.url.endsWith('/prepare')).length,2);
 }finally{context.mock.timers.reset();}
});

test('extended_lifecycle_http_budget_is_finite_and_local_profile_only',async()=>{
 const local=await lifecycleFixture(),devnet=await lifecycleFixture('devnet');
 assert.doesNotThrow(()=>local.makeClient(undefined,{timeoutMs:60_000}));
 for(const timeoutMs of [0,60_001,Infinity])assert.throws(()=>local.makeClient(undefined,{timeoutMs}),safe);
 for(const timeoutMs of [10_001,60_000])assert.throws(()=>devnet.makeClient(undefined,{timeoutMs}),safe);
});


test('generated_problem_is_closed_safe_and_preserves_legacy_auth_schema',()=>{
 for(const [status,title] of [[400,'Bad Request'],[404,'Not Found'],[503,'Service Unavailable']] as const){
  const body={type:'about:blank',title,status};assert.deepEqual(wire.ProblemSchema.parse(body),body);
 }
 const body={type:'about:blank',title:'Service Unavailable',status:503};
 for(const bad of [{...body,detail:token},{...body,token},{...body,gross:'100'},{...body,current_source:true},{...body,type:'https://untrusted.example/problem'},{...body,title:token},{...body,status:'503'},{...body,status:true},{...body,status:399},{...body,status:504},{type:'about:blank',status:503}])assert.equal(wire.ProblemSchema.safeParse(bad).success,false);
 assert.ok(wire.AuthErrorResponseSchema.safeParse({error:'auth_unavailable'}).success);
 assert.equal(wire.AuthErrorResponseSchema.safeParse(body).success,false);
 assert.equal(wire.AuthErrorResponseSchema.safeParse({error:'demo_unavailable'}).success,false);
});
test('public_demo_problem_503_remains_safe_refusal_without_retry_or_success_dto',async()=>{
 const problem={type:'about:blank',title:'Service Unavailable',status:503};
 let calls=0;const rejected:typeof fetch=async()=>{calls++;return Response.json(problem,{status:503,headers:{'content-type':'application/problem+json'}});};
 await assert.rejects(make(rejected).catalog(),safe);
 await assert.rejects(make(rejected).readRun(selection()),safe);
 const retained=await lifecycleFixture();
 await assert.rejects(retained.makeClient(rejected).readIntent(originalSelection()),safe);
 assert.equal(calls,3);
 const f=await lifecycleFixture();f.setCurrent(null);let sourceCalls=0;
 const client=f.makeClient(()=>{sourceCalls++;return Response.json(problem,{status:503,headers:{'content-type':'application/problem+json'}});});
 const run=await client.readRun(selection());await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);assert.equal(sourceCalls,1);
});

test('user_preparation_get_refuses_absent_authentication_and_http_failure_without_fallback',async()=>{
 const f=await lifecycleFixture();let calls=0;const client=f.makeClient(()=>{calls++;return new Response('{}',{status:503});}),run=await client.readRun(selection());
 const target={...canonicalSourceSelection(),kind:'buy' as const,wallet};
 await assert.rejects(client.readUserPreparation('',run,target),safe);assert.equal(calls,0);
 await assert.rejects(client.readUserPreparation('A'.repeat(43),run,target),safe);assert.equal(calls,1);
});

test('current_source_devnet_exact_sealed_profile_reaches_fetch_with_same_checked_run',async()=>{
 const f=await lifecycleFixture('devnet');let calls=0;
 const observed={...sourceObservation(),mode:'devnet',rpc_endpoint:f.pins.rpcUrl};
 const client=f.makeClient(()=>{calls++;return Response.json(observed);}),run=await client.readRun(selection());
 const value=await client.readCurrentSource(run,sourceSelection());
 assert.equal(calls,1);assert.equal(value.mode,'devnet');assert.equal(value.rpc_endpoint,f.pins.rpcUrl);
 assert.deepEqual(value,observed);assert.ok(Object.isFrozen(value));
 assert.throws(()=>(api as any).snapshotDemoLifecycleBinding(value),safe);
 assert.throws(()=>(api as any).snapshotDemoLifecyclePreparation(value),safe);
});
test('current_source_devnet_cloned_profile_and_foreign_run_refuse_before_fetch',async()=>{
 const f=await lifecycleFixture('devnet');let calls=0;
 const respond=()=>{calls++;return Response.json({...sourceObservation(),mode:'devnet',rpc_endpoint:f.pins.rpcUrl});};
 for(const configured of [structuredClone(f.configured),{...f.configured},new Proxy(f.configured,{})]){
  assert.throws(()=>f.makeClient(respond,{},configured),safe);
 }
 const client=f.makeClient(respond),run=await client.readRun(selection());
 for(const bad of [structuredClone(run),{...run},new Proxy(run,{}),await f.makeClient().readRun(selection())]){
  await assert.rejects(client.readCurrentSource(bad,sourceSelection()),safe);
 }assert.equal(calls,0);
});
test('current_source_observed_mode_must_equal_the_original_sealed_profile',async()=>{
 for(const mode of ['local-rehearsal','devnet'] as const){
  const f=await lifecycleFixture(mode);let calls=0;
  const reply={...sourceObservation(),mode:mode==='devnet'?'local-rehearsal':'devnet',rpc_endpoint:f.pins.rpcUrl};
  assert.ok((wire as any).DemoSourceObservationSchema.safeParse(reply).success);
  const client=f.makeClient(()=>{calls++;return Response.json(reply);}),run=await client.readRun(selection());
  await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);assert.equal(calls,1);
 }
});
test('current_source_devnet_preserves_exact_host_native_terms_floor_and_source_pins',async()=>{
 const f=await lifecycleFixture('devnet');let calls=0,reply:any={...sourceObservation(),mode:'devnet',rpc_endpoint:f.pins.rpcUrl};
 const client=f.makeClient(()=>{calls++;return Response.json(reply);}),run=await client.readRun(selection());
 for(const delta of [{profile_digest:source},{source_digest:profile},{projection_digest:source},{terms_hash:source},
  {market_id:source},{genesis:wallet},{program:wallet},{rpc_endpoint:'https://api.mainnet-beta.solana.com'},
  {context_slot:'41'},{config_seq:'0'},{cursor:'5'},{fixture_id:'92'},{source_anchor_unix_ms:'1700000000001'}]){
  reply={...sourceObservation(),mode:'devnet',rpc_endpoint:f.pins.rpcUrl,...delta};
  assert.ok((wire as any).DemoSourceObservationSchema.safeParse(reply).success);
  await assert.rejects(client.readCurrentSource(run,sourceSelection()),safe);
 }
 assert.equal(calls,13);
});
test('current_source_devnet_false_remains_data_and_transport_caps_are_shared',async()=>{
 const f=await lifecycleFixture('devnet');let calls=0;
 const observed={...sourceObservation(),mode:'devnet',rpc_endpoint:f.pins.rpcUrl,purchase_source_eligible:false,
  source_healthy:false,planner_reason:'source_unhealthy'};
 const client=f.makeClient(()=>{calls++;return Response.json(observed);}),run=await client.readRun(selection());
 assert.equal((await client.readCurrentSource(run,sourceSelection())).purchase_source_eligible,false);
 assert.equal(calls,1);
 for(const response of [new Response('x'.repeat(65537),{headers:{'content-type':'application/json'}}),
  new Response('{}',{status:503,headers:{'content-type':'application/json'}}),
  new Response('{}',{status:302,headers:{location:'https://other.example'}})]){
  let count=0;const bounded=f.makeClient(()=>{count++;return response;}),checked=await bounded.readRun(selection());
  await assert.rejects(bounded.readCurrentSource(checked,sourceSelection()),safe);assert.equal(count,1);
 }
});
