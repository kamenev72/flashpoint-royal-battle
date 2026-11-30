import * as financialApi from '../src/read-api.js';
import * as financialWire from '../src/generated/api/index.js';
import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {readMarkets, verifyChainTerms, verifyNativeTerms, verifySyntheticTerms,type NativeTermsInput} from '../src/read-api.js';
import type {MarketProjection} from '../src/generated/api/index.js';
import {address} from '@solana/kit';
import {marketAccount} from '../src/accounts.js';
const fixture = () => JSON.parse(readFileSync(new URL('../../tests/fixtures/market-projection.json',import.meta.url),'utf8'));
const synthetic = () => JSON.parse(readFileSync(new URL('../../tests/fixtures/synthetic-terms.json',import.meta.url),'utf8'));
const nativeInput = (row:MarketProjection):NativeTermsInput => ({market_id:row.market_id,question_key:row.question_key,terms_hash:row.terms_hash,original_terms:row.original_terms});
test('canonical_question_key_reuses_native_six_bytes_for_all_supported_predicates',async()=>{
 const questionKey=(financialApi as any).canonicalQuestionKey;assert.equal(typeof questionKey,'function');
 for(const period of [1,2])for(const [predicate,side] of [[0,1],[0,2],[1,0]]){
  const question={version:1,side,period,predicate,cutoff:0};const expected=createHash('sha256').update('flashpoint:qkey:v1').update(Uint8Array.from([1,0,side!,period,predicate!,0])).digest('hex');
  assert.equal(await questionKey(question),expected);
 }
 for(const row of fixture().markets)assert.equal(await questionKey(row.original_terms.question),row.question_key);
});
test('canonical_question_key_is_closed_and_rejects_unsupported_semantics_before_hashing',async()=>{
 const questionKey=(financialApi as any).canonicalQuestionKey;assert.equal(typeof questionKey,'function');
 const good={version:1,side:1,period:1,predicate:0,cutoff:0};
 for(const bad of [{...good,version:2},{...good,side:0},{...good,side:3},{...good,side:'1'},{...good,period:0},{...good,period:3},{...good,predicate:1},{...good,predicate:2},{...good,cutoff:1},{...good,extra:true},Object.create(good),{...good,side:1.5}])await assert.rejects(questionKey(bad));
 for(const key of Object.keys(good)){const bad:any={...good};delete bad[key];await assert.rejects(questionKey(bad));}
});
test('read_transport_is_literal_loopback_credential_free_and_no_redirect', async()=>{
 let calls=0;
 for(const url of ['https://example.com','http://localhost:9911','http://127.0.0.2:9911','http://127.0.0.1:9911/x','http://user@127.0.0.1:9911','http://127.0.0.1:9911?x=1','http://127.0.0.1:9911#x','http://127.0.0.1:65536']) await assert.rejects(readMarkets(url,{fetch:async()=>{calls++;throw Error('called');}}));
 assert.equal(calls,0);
 await assert.rejects(readMarkets('http://127.0.0.1:9911',{fetch:async(url,init)=>{assert.equal(url,'http://127.0.0.1:9911/markets');assert.equal(init?.credentials,'omit');assert.equal(init?.redirect,'error');assert.equal(init?.referrerPolicy,'no-referrer');assert.equal(init?.headers,undefined);return new Response('{}',{headers:{'Content-Type':'application/json'}});}}));
});
test('landed_projection_matches_generated_wire', async()=>{
 const raw=fixture();
 const value=await readMarkets('http://127.0.0.1:9911',{fetch:async()=>Response.json(raw)});
 assert.equal(value.context_slot,'18446744073709551615');
 assert.equal(value.markets[0]!.observed?.outcome_shares_q64[0],'340282366920938463463374607431768211455');
 for(const mutate of [(v:any)=>v.extra=1,(v:any)=>v.read_only=false,(v:any)=>v.cache=false,(v:any)=>v.markets.push(structuredClone(v.markets[0])),(v:any)=>v.markets[0].original_terms.source_id=8,(v:any)=>v.markets[0].original_terms.fixture_id='92',(v:any)=>v.markets[0].price_q64='0',(v:any)=>v.markets[0].observed.outcome_shares_q64.pop(),(v:any)=>v.markets[0].observed.outcome_shares_q64[0]='340282366920938463463374607431768211456',(v:any)=>v.markets[0].pending_outcome={kind:'winner',index:99,reference_seq:'4'}]) {
  const bad=structuredClone(raw);mutate(bad);await assert.rejects(readMarkets('http://127.0.0.1:9911',{fetch:async()=>Response.json(bad)}));
 }
 for(const row of value.markets) assert.ok((await verifyNativeTerms(row)).outcomes.length>=2);
});
test('native_terms_reject_hash_identity_version_and_canonical_mutation', async()=>{
 const row=fixture().markets[0];
 for(const mutate of [(v:any)=>v.terms_hash='00'.repeat(32),(v:any)=>v.market_id='00'.repeat(32),(v:any)=>v.original_terms.template_version=2,(v:any)=>v.original_terms.outcome_order.reverse(),(v:any)=>v.original_terms.canonical_hex='00'.repeat(93)]) {const bad=structuredClone(row);mutate(bad);await assert.rejects(verifyNativeTerms(bad));}
});
test('english_native_captions_preserve_verified_canonical_bytes_hash_identity_and_order',async()=>{
 const rows:MarketProjection[]=fixture().markets;
 const identities=[
  ['a0bdd7eec89ad5d515f592fdb1edcbed26025677d25f4534817865005e06ae94','b8925fff5e3c98a5b69825cb8502b42143e9b64420658f124d4d97296a9662fd'],
  ['0af885eaffb3e480faf341c4ed23b40d2877811b31efee9a8baed0751f592dc5','cbc6981935bdc836ba437783fff0b3fd3be641c5836be39aae033822e9456a53'],
 ];
 for(const [index,row] of rows.entries()){
  const before=JSON.stringify(row),terms=await verifyNativeTerms(row),binary=row.original_terms.question.predicate===0;
  assert.equal(terms.question,binary?'Will Participant 2 equalize before the end of the current half?':'Who will score the next goal before the end of the current half?');
  assert.equal(terms.period,'Half 1');
  assert.equal(terms.rules,binary?'At least one confirmed tie after opening in the current half. Cancellations or a false premise follow VOID rules.':'The next confirmed goal in the current half; no goal is a separate outcome. Cancellations or a false premise follow VOID rules.');
  assert.deepEqual(terms.outcomes,binary?[{index:0,label:'Yes'},{index:1,label:'No'}]:[{index:0,label:'Participant 1'},{index:1,label:'Participant 2'},{index:2,label:'No goal'}]);
  assert.deepEqual([terms.marketId,terms.termsHash],identities[index]);
  assert.equal(row.original_terms.canonical_hex.length,186);assert.equal(JSON.stringify(row),before);
  assert.deepEqual(terms,await verifyNativeTerms(nativeInput(row),{mode:'direct'}));
 }
});
test('direct_native_terms_match_full_rest_for_all_rust_fixtures_and_are_deep_frozen', async()=>{
 const rows:MarketProjection[]=fixture().markets;
 assert.deepEqual(rows.map(row=>row.original_terms.question.predicate).sort(),[0,1]);
 for(const row of rows){
  const terms=await verifyNativeTerms(nativeInput(row),{mode:'direct'});
  assert.deepEqual(terms,await verifyNativeTerms(row));
  assert.deepEqual(terms.outcomes.map(outcome=>outcome.label),row.original_terms.question.predicate===0?['Yes','No']:['Participant 1','Participant 2','No goal']);
  assert.deepEqual(terms.score,[1,0]);assert.equal(terms.period,'Half 1');assert.equal(terms.evidence,'tracking-only');
  assert.equal(terms.marketId,row.market_id);assert.equal(terms.termsHash,row.terms_hash);
  assert.ok(Object.isFrozen(terms));assert.ok(Object.isFrozen(terms.outcomes));assert.ok(terms.outcomes.every(Object.isFrozen));assert.ok(Object.isFrozen(terms.score));
  assert.throws(()=>Object.assign(terms,{termsHash:'00'.repeat(32)}),TypeError);
  assert.throws(()=>Object.assign(terms.outcomes[0]!,{label:'forged'}),TypeError);
  assert.throws(()=>Object.assign(terms.score!,{0:99}),TypeError);
  row.original_terms.observed_birth_score[0]=99;
  assert.deepEqual(terms.score,[1,0]);
 }
});
test('direct_native_terms_reject_full_dto_extra_nested_and_missing_fields',async()=>{
 for(const row of fixture().markets){
  await assert.rejects(verifyNativeTerms(row,{mode:'direct'}));
  for(const [key,value] of [['extra',true],['desired_status',row.desired_status],['pending_outcome',row.pending_outcome],['observed',row.observed],['price_q64',null]] as const) await assert.rejects(verifyNativeTerms({...nativeInput(row),[key]:value},{mode:'direct'}));
  for(const key of ['market_id','question_key','terms_hash','original_terms']){const bad:any=structuredClone(nativeInput(row));delete bad[key];await assert.rejects(verifyNativeTerms(bad,{mode:'direct'}));}
  for(const mutate of [(v:any)=>v.original_terms.extra=1,(v:any)=>v.original_terms.question.extra=1]){const bad:any=structuredClone(nativeInput(row));mutate(bad);await assert.rejects(verifyNativeTerms(bad,{mode:'direct'}));}
 }
});
test('native_terms_both_modes_reject_forged_identity_semantics_versions_and_integer_bounds',async()=>{
 const mutations:[string,(row:any)=>void][]=[
  ['terms hash',v=>v.terms_hash='00'.repeat(32)],['market identity',v=>v.market_id='00'.repeat(32)],['question identity',v=>v.question_key='00'.repeat(32)],
  ['canonical bytes',v=>v.original_terms.canonical_hex='00'.repeat(93)],['noncanonical hex',v=>v.original_terms.canonical_hex=v.original_terms.canonical_hex.toUpperCase()],['birth reference',v=>v.original_terms.birth_ref='00'.repeat(32)],
  ...['schema_version','rule_version','local_finality_policy_version','template_version'].map(key=>[key,(v:any)=>v.original_terms[key]=2] as [string,(row:any)=>void]),
  ['question version',v=>v.original_terms.question.version=2],['cutoff',v=>v.original_terms.question.cutoff=1],['question side',v=>v.original_terms.question.side=v.original_terms.question.predicate===0?0:1],
  ['template mismatch',v=>v.original_terms.template_id=v.original_terms.template_id===1?2:1],['K mismatch',v=>v.original_terms.k=v.original_terms.k===2?3:2],['outcome order',v=>v.original_terms.outcome_order.reverse()],
  ['source overflow',v=>v.original_terms.source_id=256],['source negative',v=>v.original_terms.source_id=-1],['source fraction',v=>v.original_terms.source_id=7.5],
  ['fixture overflow',v=>v.original_terms.fixture_id='18446744073709551616'],['fixture number',v=>v.original_terms.fixture_id=91],['opening leading zero',v=>v.original_terms.opening_seq='04'],
  ['opening clock overflow',v=>v.original_terms.opening_clock_ms='18446744073709551616'],['action negative',v=>v.original_terms.original_action_id='-1'],['action exponent',v=>v.original_terms.original_action_id='1e2'],
  ['score overflow',v=>v.original_terms.observed_birth_score[0]=4294967296],['score fraction',v=>v.original_terms.observed_birth_score[0]=1.5],['period overflow',v=>v.original_terms.question.period=3],['predicate overflow',v=>v.original_terms.question.predicate=2]
 ];
 for(const row of fixture().markets)for(const [name,mutate] of mutations){
  const bad=structuredClone(row);mutate(bad);
  await assert.rejects(verifyNativeTerms(bad),name+' full REST');
  await assert.rejects(verifyNativeTerms(nativeInput(bad),{mode:'direct'}),name+' direct');
 }
});
test('default_native_terms_still_requires_a_strict_complete_rest_projection',async()=>{
 for(const row of fixture().markets){
  await verifyNativeTerms(row);
  const direct:any=nativeInput(row);await assert.rejects(verifyNativeTerms(direct));
  for(const mutate of [(v:any)=>v.extra=1,(v:any)=>delete v.observed,(v:any)=>v.desired_status='resolved',(v:any)=>v.pending_outcome={kind:'unknown'},(v:any)=>v.price_q64='0']){const bad=structuredClone(row);mutate(bad);await assert.rejects(verifyNativeTerms(bad));}
 }
});
test('synthetic_k8_is_bound_to_rust_account_pda_hash_and_order',async()=>{
 const vector=synthetic(); const account={address:address(vector.address),owner:address(vector.program),data:Uint8Array.from(Buffer.from(vector.account_hex,'hex'))};
 const market=marketAccount(account,account.address,account.owner);
 const terms=await verifySyntheticTerms(vector.canonical_json,account,account.address,account.owner);
 assert.equal(market.k,8);assert.equal(terms.evidence,'simulated');assert.deepEqual(terms.outcomes.map(x=>x.index),[0,1,2,3,4,5,6,7]);
 for(const bad of [vector.canonical_json+' ',vector.canonical_json.replace('Outcome 1','Outcome X'),vector.canonical_json.replace('1000','1001')]) await assert.rejects(verifySyntheticTerms(bad,account,account.address,account.owner));
 await assert.rejects(verifySyntheticTerms(vector.canonical_json,{...account,owner:address('11111111111111111111111111111111')},account.address,account.owner));
 await assert.rejects(verifySyntheticTerms(vector.canonical_json,{...account,address:address('11111111111111111111111111111111')},account.address,account.owner));
});
test('chain_terms_still_requires_current_owner_pda_hash_identity_and_k',async()=>{
 const vector=synthetic();const account={address:address(vector.address),owner:address(vector.program),data:Uint8Array.from(Buffer.from(vector.account_hex,'hex'))};
 const terms=await verifySyntheticTerms(vector.canonical_json,account,account.address,account.owner);
 assert.equal((await verifyChainTerms(account,vector.program,terms)).k,8);
 await assert.rejects(verifyChainTerms({...account,owner:address('11111111111111111111111111111111')},vector.program,terms));
 await assert.rejects(verifyChainTerms({...account,address:address('11111111111111111111111111111111')},vector.program,terms));
 await assert.rejects(verifyChainTerms(account,'11111111111111111111111111111111',terms));
 for(const changed of [{...terms,termsHash:'00'.repeat(32)},{...terms,marketId:'00'.repeat(32)},{...terms,outcomes:terms.outcomes.slice(1)}]) await assert.rejects(verifyChainTerms(account,vector.program,changed));
});

const wallet = '11111111111111111111111111111111';
const otherWallet = 'So11111111111111111111111111111111111111112';
const u128Max = '340282366920938463463374607431768211455';
const u64Max = '18446744073709551615';
const now = () => 1_700_000_000_000;
const financial = (kind = 'history') => ({
 version:'1',snapshot_id:'a'.repeat(64),period:'7d',metric:'profit',as_of:u64Max,
 as_of_unix:'1700000000',commitment:'finalized',availability:'available',
 coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:u64Max,census_slot:u64Max,intervals:[{from:'0',to:u64Max}],unknown_reasons:[]},
 units:{amount:'usdc_atomic',roi:'ratio',terminal_time:'unix_seconds_utc'},
 rows:[{kind,wallet,market:kind==='history'?otherWallet:null,source_id:kind==='history'?'7':null,fixture_id:kind==='history'?u64Max:null,status:kind==='history'?'resolved':null,terminal_time:kind==='history'?'1699999999':null,
 availability:'available',unknown_reasons:[],gross:u128Max,profit:'-340282366920938463463374607431768211454',roi:{numerator:'-340282366920938463463374607431768211454',denominator:u128Max},resolved_count:'1',void_refunded_volume:'0',buy_count:u64Max,winnings:'1',cashback:'0',entitlement:'1',paid:'0',claimable:'1',refund:'0',referral:null}],
 total_rows:'1',excluded_wallets:'0',next_cursor:null as string|null,expires_at:'1700000300',
});
const invoke = (name:string,...args:any[]) => (financialApi as any)[name](...args);
const financialKinds = ['history','portfolio','leaderboard'] as const;
type FinancialTestKind = typeof financialKinds[number];
const readFinancialKind = (kind:FinancialTestKind,options:any) => kind==='portfolio'
 ? invoke('readPortfolio','http://127.0.0.1:9911',wallet,options)
 : invoke(kind==='history'?'readHistory':'readLeaderboard','http://127.0.0.1:9911',options);
function financialResponse(raw:unknown,bodyComplete:()=>void):Response {
 const bytes=new TextEncoder().encode(JSON.stringify(raw));let first=true;
 return new Response(new ReadableStream<Uint8Array>({async pull(controller){
  await Promise.resolve();
  if(first){first=false;controller.enqueue(bytes.subarray(0,1));}
  else{bodyComplete();controller.enqueue(bytes.subarray(1));controller.close();}
 }},{highWaterMark:0}),{headers:{'Content-Type':'application/json'}});
}
function timedFinancialRead(kind:FinancialTestKind,raw:unknown,phase:'fetch'|'body',receipt:number,options:any={}) {
 let sampled=now(),fetchCalls=0,bodyComplete=false;const samples:number[]=[];
 const result=readFinancialKind(kind,{...options,now:()=>{
  samples.push(sampled);if(samples.length>1)assert.equal(bodyComplete,true,'receipt clock follows the complete body');return sampled;
 },fetch:async()=>{
  fetchCalls++;await Promise.resolve();if(phase==='fetch')sampled=receipt;
  return financialResponse(raw,()=>{bodyComplete=true;if(phase==='body')sampled=receipt;});
 }});
 return {result,samples,fetchCalls:()=>fetchCalls};
}
for(const kind of financialKinds){
 for(const phase of ['fetch','body'] as const)test(`financial_${kind}_accepts_native_ttl_after_${phase}_second_rollover`,async()=>{
  const raw=financial(kind);raw.expires_at='1700000301';
  const control=timedFinancialRead(kind,raw,phase,now()+1000);
  const value=await control.result;assert.equal(value.page.expires_at,raw.expires_at);
  assert.deepEqual(control.samples,[now(),now()+1000]);assert.equal(control.fetchCalls(),1);
 });
 test(`financial_${kind}_enforces_receipt_expiry_bounds_after_fetch_and_body`,async()=>{
  const same=timedFinancialRead(kind,financial(kind),'body',now());await same.result;
  assert.deepEqual(same.samples,[now(),now()]);
  for(const phase of ['fetch','body'] as const)for(const ttl of [-1,0,301,300]){
   const raw=financial(kind);raw.expires_at=String(1_700_000_001+ttl);
   const control=timedFinancialRead(kind,raw,phase,now()+1000);
   if(ttl===300)await control.result;
   else await assert.rejects(control.result,{message:'Financial snapshot expiry refused'},`${phase} receipt TTL ${ttl}`);
   assert.deepEqual(control.samples,[now(),now()+1000]);assert.equal(control.fetchCalls(),1);
  }
 });
 const invalidClocks=[NaN,Infinity,-Infinity,-1,0.5,Number.MAX_SAFE_INTEGER+1];
 test(`financial_${kind}_rejects_invalid_request_clock_before_fetch`,async()=>{
  for(const value of invalidClocks){
   let fetchCalls=0;
   await assert.rejects(readFinancialKind(kind,{now:()=>value,fetch:async()=>{fetchCalls++;return Response.json(financial(kind));}}),{message:'Invalid read clock'});
   assert.equal(fetchCalls,0);
  }
 });
 test(`financial_${kind}_rejects_invalid_receipt_clock_after_complete_body`,async()=>{
  for(const value of invalidClocks){
   const control=timedFinancialRead(kind,financial(kind),'body',value);
   await assert.rejects(control.result,{message:'Invalid read clock'});
   assert.deepEqual(control.samples,[now(),value]);assert.equal(control.fetchCalls(),1);
  }
 });
 test(`financial_${kind}_validates_schema_coverage_and_rows_before_receipt_clock`,async()=>{
  for(const mutate of [(v:any)=>v.extra=true,(v:any)=>v.coverage.as_of='1',(v:any)=>v.rows[0].kind=kind==='history'?'portfolio':'history']){
   const raw=financial(kind);mutate(raw);const control=timedFinancialRead(kind,raw,'body',NaN);
   await assert.rejects(control.result,error=>error instanceof Error&&error.message!=='Invalid read clock');
   assert.deepEqual(control.samples,[now()]);assert.equal(control.fetchCalls(),1);
  }
 });
}
for(const kind of ['history','leaderboard'] as const)test(`financial_${kind}_cursor_expiry_and_immutable_metadata_survive_await`,async()=>{
 const first=financial(kind);first.total_rows='2';first.next_cursor='b'.repeat(64);
 const a=await readFinancialKind(kind,{limit:1,now,fetch:async()=>Response.json(first)});assert.ok(a.next);
 const second=financial(kind);second.total_rows='2';second.rows[0]!.wallet=otherWallet;
 for(const phase of ['fetch','body'] as const){
  const expired=timedFinancialRead(kind,second,phase,now()+300_000,{limit:1,cursor:a.next});
  await assert.rejects(expired.result,{message:'Financial snapshot expiry refused'});
  assert.deepEqual(expired.samples,[now(),now()+300_000]);assert.equal(expired.fetchCalls(),1);
  const changed=structuredClone(second);changed.expires_at='1700000299';
  const metadata=timedFinancialRead(kind,changed,phase,now()+1000,{limit:1,cursor:a.next});
  await assert.rejects(metadata.result,{message:'Financial snapshot changed during pagination'});
  assert.deepEqual(metadata.samples,[now(),now()+1000]);assert.equal(metadata.fetchCalls(),1);
 }
 const unchanged=timedFinancialRead(kind,second,'body',now()+1000,{limit:1,cursor:a.next});
 const b=await unchanged.result;assert.equal(b.next,null);assert.equal(b.page.expires_at,a.page.expires_at);
});
test('generated_read_client_rejects_malformed_wire',async()=>{
 const good=financial();
 const value=await invoke('readHistory','http://127.0.0.1:9911',{fetch:async()=>Response.json(good),now});
 assert.equal(value.page.rows[0].gross,u128Max);assert.equal(value.page.as_of,u64Max);
 assert.equal(value.page.rows[0].profit,'-340282366920938463463374607431768211454');
 for(const mutate of [
  (v:any)=>v.rows[0].gross=9007199254740993,
  (v:any)=>v.rows[0].gross='340282366920938463463374607431768211456',
  (v:any)=>v.rows[0].profit='-0',
  (v:any)=>v.rows[0].buy_count='01',
  (v:any)=>v.as_of='18446744073709551616',
  (v:any)=>v.as_of_unix='9223372036854775808',
  (v:any)=>v.rows[0].roi.denominator='0',
  (v:any)=>v.rows[0].roi.numerator='1',
  (v:any)=>v.rows[0].roi=null,
  (v:any)=>v.rows[0].wallet='1',
  (v:any)=>v.next_cursor='bad',
  (v:any)=>v.units.amount='usdc',
  (v:any)=>v.rows[0].private_profile={display_name:'private'},
 ]){const bad=structuredClone(good);mutate(bad);await assert.rejects(invoke('readHistory','http://127.0.0.1:9911',{fetch:async()=>Response.json(bad),now}));}
 const schema=(financialWire as any).FinancialPageSchema;
 assert.ok(schema.safeParse(good).success);
 const bad=structuredClone(good);(bad.rows[0] as any).gross=1;assert.equal(schema.safeParse(bad).success,false);
 const upperTime=structuredClone(good);upperTime.as_of_unix='9223372036854775808';assert.equal(schema.safeParse(upperTime).success,false);
});
test('financial_unavailable_rows_never_expose_partial_amounts',async()=>{
 const raw:any=financial('portfolio');raw.availability='unavailable';raw.coverage.complete=false;raw.coverage.unknown_reasons=['coverage'];
 raw.rows[0].availability='unavailable';raw.rows[0].unknown_reasons=['coverage'];
 const numeric=['gross','profit','roi','resolved_count','void_refunded_volume','buy_count','winnings','cashback','entitlement','paid','claimable','refund','referral'];
 for(const key of numeric)raw.rows[0][key]=null;
 const value=await invoke('readPortfolio','http://127.0.0.1:9911',wallet,{fetch:async()=>Response.json(raw),now});
 assert.equal(value.page.rows[0].gross,null);
 for(const key of numeric){const bad=structuredClone(raw);bad.rows[0][key]=key==='roi'?{numerator:'0',denominator:'1'}:key==='referral'?{accrued:'0',unswept:'0',swept:'0',claimable:'0',paid:'0',claimed_total:'0'}:'0';await assert.rejects(invoke('readPortfolio','http://127.0.0.1:9911',wallet,{fetch:async()=>Response.json(bad),now}));}
});
test('financial_query_context_is_canonical_before_fetch',async()=>{
 let calls=0;const fake=async()=>{calls++;return Response.json(financial());};
 for(const options of [{period:'week'},{limit:0},{limit:101},{limit:1.5},{period:'match',sourceId:'01',fixtureId:'1'},{period:'match',sourceId:'256',fixtureId:'1'},{period:'match',sourceId:'7',fixtureId:'18446744073709551616'},{period:'match',sourceId:'7'},{period:'7d',sourceId:'7',fixtureId:'1'},{metric:'roi'},{wallet},{extra:1},{cursor:'a'.repeat(64)}]) await assert.rejects(invoke('readHistory','http://127.0.0.1:9911',{...options,fetch:fake,now}));
 for(const value of ['1',wallet+'1','0'.repeat(32)])await assert.rejects(invoke('readPortfolio','http://127.0.0.1:9911',value,{fetch:fake,now}));
 for(const endpoint of ['http://localhost:9911','https://127.0.0.1:9911','http://127.0.0.2:9911'])await assert.rejects(invoke('readHistory',endpoint,{fetch:fake,now}));
 assert.equal(calls,0);
 const raw=financial('portfolio');raw.period='match:255:18446744073709551615';
 const result=await invoke('readPortfolio','http://127.0.0.1:9911',wallet,{period:'match',sourceId:'255',fixtureId:u64Max,limit:100,now,fetch:async(url:any,init:any)=>{
  assert.equal(url,`http://127.0.0.1:9911/v1/wallets/${wallet}/portfolio?period=match&source_id=255&fixture_id=${u64Max}&limit=100`);assert.equal(init.credentials,'omit');assert.equal(init.redirect,'error');assert.equal(init.referrerPolicy,'no-referrer');return Response.json(raw);
 }});assert.equal(result.page.period,raw.period);
});
test('financial_cursor_pins_snapshot_filter_wallet_metric_and_expiry',async()=>{
 const first=financial();first.total_rows='2';first.next_cursor='b'.repeat(64);
 const a=await invoke('readHistory','http://127.0.0.1:9911',{limit:1,now,fetch:async()=>Response.json(first)});
 assert.ok(a.next);let calls=0;const fake=async()=>{calls++;throw Error('Unexpected fetch');};
 for(const options of [{limit:2},{period:'all-time'},{now:()=>1_700_000_300_000}])await assert.rejects(invoke('readHistory','http://127.0.0.1:9911',{limit:1,now,...options,cursor:a.next,fetch:fake}));
 await assert.rejects(invoke('readPortfolio','http://127.0.0.1:9911',wallet,{limit:1,now,cursor:a.next,fetch:fake}));
 await assert.rejects(invoke('readHistory','http://127.0.0.1:9912',{limit:1,now,cursor:a.next,fetch:fake}));assert.equal(calls,0);
 const second=financial();second.total_rows='2';second.rows[0]!.wallet=otherWallet;
 for(const mutate of [(v:any)=>v.snapshot_id='c'.repeat(64),(v:any)=>v.as_of='1',(v:any)=>v.period='all-time',(v:any)=>v.expires_at='1700000301',(v:any)=>v.coverage.census_slot='1']){const bad=structuredClone(second);mutate(bad);await assert.rejects(invoke('readHistory','http://127.0.0.1:9911',{limit:1,now,cursor:a.next,fetch:async()=>Response.json(bad)}));}
 await assert.rejects(invoke('readHistory','http://127.0.0.1:9911',{limit:1,now,cursor:a.next,fetch:async()=>Response.json({...second,rows:first.rows})}));
 const b=await invoke('readHistory','http://127.0.0.1:9911',{limit:1,now,cursor:a.next,fetch:async(url:any)=>{assert.match(url,/cursor=b{64}$/);return Response.json(second);}});assert.equal(b.page.snapshot_id,a.page.snapshot_id);assert.equal(b.next,null);
});
test('financial_leaderboard_excludes_unknown_and_checks_exact_order',async()=>{
 const raw:any=financial('leaderboard');raw.rows[0].market=null;
 raw.rows[0].gross='10';raw.rows[0].profit='1';raw.rows[0].roi={numerator:'1',denominator:'10'};
 const value=await invoke('readLeaderboard','http://127.0.0.1:9911',{fetch:async()=>Response.json(raw),now});assert.equal(value.page.rows[0].wallet,wallet);
 for(const mutate of [(v:any)=>v.rows[0].availability='unavailable',(v:any)=>v.rows[0].kind='history',(v:any)=>v.metric='roi']){const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('readLeaderboard','http://127.0.0.1:9911',{fetch:async()=>Response.json(bad),now}));}
 const roiRaw=structuredClone(raw);roiRaw.metric='roi';roiRaw.rows.push({...structuredClone(raw.rows[0]),wallet:otherWallet,profit:'0',roi:{numerator:'0',denominator:'10'}});
 const ordered=await invoke('readLeaderboard','http://127.0.0.1:9911',{metric:'roi',fetch:async()=>Response.json({...roiRaw,total_rows:'2'}),now});assert.equal(ordered.page.rows.length,2);
 roiRaw.rows.reverse();await assert.rejects(invoke('readLeaderboard','http://127.0.0.1:9911',{metric:'roi',fetch:async()=>Response.json({...roiRaw,total_rows:'2'}),now}));
 const exact:any=financial('leaderboard');exact.metric='roi';exact.total_rows='2';exact.rows=[{...structuredClone(exact.rows[0]),wallet:otherWallet,profit:u128Max,roi:{numerator:u128Max,denominator:u128Max}},{...structuredClone(exact.rows[0]),wallet,profit:'340282366920938463463374607431768211454',roi:{numerator:'340282366920938463463374607431768211454',denominator:u128Max}}];
 const precise=await invoke('readLeaderboard','http://127.0.0.1:9911',{metric:'roi',fetch:async()=>Response.json(exact),now});assert.equal(precise.page.rows[0].wallet,otherWallet);
 exact.rows.reverse();await assert.rejects(invoke('readLeaderboard','http://127.0.0.1:9911',{metric:'roi',fetch:async()=>Response.json(exact),now}));
});
test('financial_public_history_is_terminal_and_portfolio_wallet_is_bound',async()=>{
 const raw=financial();
 for(const mutate of [(v:any)=>v.rows[0].status='open',(v:any)=>v.rows[0].market=null,(v:any)=>v.rows[0].fixture_id=null,(v:any)=>v.rows[0].source_id='256',(v:any)=>v.rows[0].terminal_time='9223372036854775808']){const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('readHistory','http://127.0.0.1:9911',{fetch:async()=>Response.json(bad),now}));}
 const bad=financial('portfolio');bad.rows[0]!.wallet=otherWallet;await assert.rejects(invoke('readPortfolio','http://127.0.0.1:9911',wallet,{fetch:async()=>Response.json(bad),now}));
});
test('financial_transport_is_bounded_and_rejects_non_json_or_redirect',async()=>{
 for(const response of [new Response('{}',{status:302,headers:{Location:'https://example.com'}}),new Response('{}',{headers:{'Content-Type':'text/plain'}}),new Response('x'.repeat(16*1024*1024+1),{headers:{'Content-Type':'application/json'}}),new Response(Uint8Array.of(255),{headers:{'Content-Type':'application/json'}})])await assert.rejects(invoke('readHistory','http://127.0.0.1:9911',{fetch:async()=>response,now}));
});
test('financial_coverage_and_signed_time_contract_are_preserved',async()=>{
 const raw:any=financial('portfolio');raw.availability='unavailable';raw.coverage.complete=false;raw.coverage.unknown_reasons=['Rpc'];raw.rows[0].availability='unavailable';raw.rows[0].unknown_reasons=['Rpc'];
 for(const key of ['gross','profit','roi','resolved_count','void_refunded_volume','buy_count','winnings','cashback','entitlement','paid','claimable','refund','referral'])raw.rows[0][key]=null;
 const result=await invoke('readPortfolio','http://127.0.0.1:9911',wallet,{fetch:async()=>Response.json(raw),now});assert.deepEqual(result.page.coverage.unknown_reasons,['Rpc']);
 for(const mutate of [(v:any)=>v.availability='available',(v:any)=>v.coverage.complete=true,(v:any)=>v.coverage.as_of='1',(v:any)=>v.coverage.intervals=[{from:'2',to:'1'}]]){const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('readPortfolio','http://127.0.0.1:9911',wallet,{fetch:async()=>Response.json(bad),now}));}
 const signed=financial();signed.period='all-time';signed.as_of_unix='-9223372036854775808';signed.rows[0]!.terminal_time='-9223372036854775808';const value=await invoke('readHistory','http://127.0.0.1:9911',{period:'all-time',fetch:async()=>Response.json(signed),now});assert.equal(value.page.as_of_unix,signed.as_of_unix);
});

const publicEndpoint='https://api.flashpoint.example';
function publicProfile(endpoint=publicEndpoint){
 const constructor=(financialApi as any).createPublicApiProfile;
 assert.equal(typeof constructor,'function','The configured public API constructor must exist');
 return constructor(endpoint);
}
test('public_api_profile_is_explicit_canonical_frozen_transport_configuration',()=>{
 const profile=publicProfile();
 assert.deepEqual(profile,{mode:'public-behind-edge',endpoint:publicEndpoint});
 assert.ok(Object.isFrozen(profile));
 assert.throws(()=>Object.assign(profile,{endpoint:'https://other.example'}),TypeError);
 assert.throws(()=>Object.defineProperty(profile,'principal',{value:wallet}),TypeError);
 for(const endpoint of ['http://api.flashpoint.example','https://localhost','https://api.localhost','https://127.0.0.1:9911','https://API.flashpoint.example','https://api.flashpoint.example:443','https://api.flashpoint.example:65536','https://user@api.flashpoint.example','https://api.flashpoint.example/','https://api.flashpoint.example/v1','https://api.flashpoint.example?origin=other','https://api.flashpoint.example#x','https://-api.flashpoint.example'])assert.throws(()=>publicProfile(endpoint));
 assert.equal(publicProfile('https://api.flashpoint.example:8443').endpoint,'https://api.flashpoint.example:8443');
});
test('public_market_profile_uses_configured_origin_without_credentials_or_redirects',async()=>{
 const profile=publicProfile(),raw=fixture();let calls=0;
 const result=await readMarkets(profile,{fetch:async(url,init)=>{
  calls++;assert.equal(url,publicEndpoint+'/markets');assert.equal(init?.method,'GET');
  assert.equal(init?.credentials,'omit');assert.equal(init?.redirect,'error');assert.equal(init?.referrerPolicy,'no-referrer');
  assert.equal(init?.headers,undefined);assert.ok(init?.signal instanceof AbortSignal);return Response.json(raw);
 }});
 assert.equal(calls,1);assert.equal(result.context_slot,raw.context_slot);
 const bad=structuredClone(raw);bad.read_only=false;
 await assert.rejects(readMarkets(profile,{fetch:async()=>Response.json(bad)}));
});
test('read_consumers_refuse_plain_https_forged_cloned_and_proxied_profiles_before_fetch',async()=>{
 const admitted=publicProfile();let calls=0;const fetcher=async()=>{calls++;throw Error('Unexpected fetch');};
 const accessor=Object.freeze(Object.defineProperty({mode:'public-behind-edge'},'endpoint',{get(){throw Error('A forged accessor must never run');}}));
 for(const profile of [publicEndpoint,{mode:'public-behind-edge',endpoint:publicEndpoint},Object.freeze({...admitted}),structuredClone(admitted),Object.create(admitted),new Proxy(admitted,{}),accessor,null,undefined]){
  await assert.rejects(readMarkets(profile as any,{fetch:fetcher}));
  await assert.rejects(invoke('readHistory',profile,{fetch:fetcher,now}));
  await assert.rejects(invoke('readPortfolio',profile,wallet,{fetch:fetcher,now}));
  await assert.rejects(invoke('readLeaderboard',profile,{fetch:fetcher,now}));
 }
 assert.equal(calls,0);
});
test('public_financial_consumers_keep_endpoint_query_and_exact_amount_contracts',async()=>{
 const profile=publicProfile();
 for(const kind of ['history','portfolio','leaderboard']){
  const raw=financial(kind),path=kind==='portfolio'?'/v1/wallets/'+wallet+'/portfolio':'/v1/'+kind;
  const options={now,fetch:async(url:any,init:any)=>{
   assert.equal(url,publicEndpoint+path+'?period=7d&limit=25'+(kind==='leaderboard'?'&metric=profit':''));
   assert.equal(init.credentials,'omit');assert.equal(init.redirect,'error');assert.equal(init.referrerPolicy,'no-referrer');assert.ok(init.signal instanceof AbortSignal);
   return Response.json(raw);
  }};
  const result=kind==='portfolio'?await invoke('readPortfolio',profile,wallet,options):await invoke(kind==='history'?'readHistory':'readLeaderboard',profile,options);
  assert.equal(result.page.rows[0].gross,u128Max);assert.equal(result.page.rows[0].profit,raw.rows[0]!.profit);
 }
 const bad=financial('portfolio');bad.rows[0]!.wallet=otherWallet;
 await assert.rejects(invoke('readPortfolio',profile,wallet,{fetch:async()=>Response.json(bad),now}));
 const incomplete=financial();incomplete.coverage.complete=false;
 await assert.rejects(invoke('readHistory',profile,{fetch:async()=>Response.json(incomplete),now}));
});
test('public_financial_cursor_binds_exact_profile_identity_endpoint_and_snapshot',async()=>{
 const profile=publicProfile(),first=financial();first.total_rows='2';first.next_cursor='b'.repeat(64);
 const result=await invoke('readHistory',profile,{limit:1,now,fetch:async()=>Response.json(first)});
 assert.ok(result.next);let calls=0;const forbiddenFetch=async()=>{calls++;throw Error('Unexpected fetch');};
 for(const rebound of [publicProfile('https://other.flashpoint.example'),publicProfile(),Object.freeze({...profile}),new Proxy(profile,{}),publicEndpoint,'http://127.0.0.1:9911'])await assert.rejects(invoke('readHistory',rebound,{limit:1,now,cursor:result.next,fetch:forbiddenFetch}));
 assert.equal(calls,0);
 const second=financial();second.total_rows='2';second.rows[0]!.wallet=otherWallet;
 await assert.rejects(invoke('readHistory',profile,{limit:1,now,cursor:result.next,fetch:async()=>Response.json({...second,snapshot_id:'c'.repeat(64)})}));
 const continuation=await invoke('readHistory',profile,{limit:1,now,cursor:result.next,fetch:async(url:any)=>{
  assert.equal(url,publicEndpoint+'/v1/history?period=7d&limit=1&cursor='+'b'.repeat(64));return Response.json(second);
 }});
 assert.equal(continuation.next,null);assert.equal(continuation.page.snapshot_id,result.page.snapshot_id);
});


test('public_market_and_financial_problem_503_remain_safe_unavailable_without_retry',async()=>{
 const profile=publicProfile(),problem={type:'about:blank',title:'Service Unavailable',status:503};let calls=0;
 const rejected:typeof fetch=async()=>{calls++;return Response.json(problem,{status:503,headers:{'content-type':'application/problem+json'}});};
 await assert.rejects(readMarkets(profile,{fetch:rejected}),error=>error instanceof Error&&error.message==='Market service unavailable');
 for(const [name,args] of [['readHistory',[]],['readPortfolio',[wallet]],['readLeaderboard',[]]] as const)
  await assert.rejects(invoke(name,profile,...args,{fetch:rejected,now}),error=>error instanceof Error&&error.message==='Financial service unavailable');
 assert.equal(calls,4);
});
