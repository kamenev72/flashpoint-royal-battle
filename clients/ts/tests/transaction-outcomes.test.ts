import test from 'node:test';
import assert from 'node:assert/strict';
import {getAddressDecoder,getAddressEncoder,getBase58Decoder,getProgramDerivedAddress} from '@solana/kit';
import * as api from '../src/read-api.js';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS as program} from '../src/generated/programs/index.js';

const endpoint='http://127.0.0.1:9913',clock=()=>1_800_000_000_000;
const key=(n:number)=>getAddressDecoder().decode(new Uint8Array(32).fill(n));
const buyer=key(3),sponsor=key(1),beneficiary=key(4),marketId='ab'.repeat(32);
const invoke=(name:string,...args:unknown[])=>{const fn=(api as unknown as Record<string,(...args:unknown[])=>Promise<any>>)[name];assert.equal(typeof fn,'function',name);return fn!(...args);};
let sequence=100;
async function fixture(version=2):Promise<any>{
 return {schema_version:version,...(version===2?{model_version:2}:{}),snapshot_id:(sequence++).toString(16).padStart(64,'0'),expires_at:'1800000300',
  binding:{genesis:key(2),program,wallet:buyer,market:null,market_id:null,terms_hash:null,outcome_ids:[]},
  view:'activity',period:'all-time',metric:null,outcome:null,as_of:'20',as_of_unix:'1800000000',commitment:'finalized',availability:'available',
  coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'20',census_slot:'20',intervals:[{from:'0',to:'20'}],unknown_reasons:[]},rows:[],total_rows:'0',next_cursor:null};
}
async function attempt(slot='21'):Promise<any>{
 const [market]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('market'),new Uint8Array(32).fill(0xab)]});
 const [position]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('position'),getAddressEncoder().encode(market),getAddressEncoder().encode(buyer)]});
 const receipt={signature:getBase58Decoder().decode(new Uint8Array(64).fill(7)),slot,block_ordinal:'2',block_hash:key(6),block_time:null,finality:'confirmed',fee_payer:sponsor,network_fee_lamports:'5000',network_fee_unknown_reason:null};
 const buy={outer_index:'2',market,market_id:marketId,buyer,position,outcome_id:'0',reached:'after_failure'};
 return {kind:'failed_attempt',availability:'available',unknown_reasons:[],receipt,requested_buys:[buy],error:{reason:'instruction_failure',instruction_index:1,custom_code:null}};
}
function fetchPage(p:any):typeof fetch{return async()=>Response.json(p);}
const walletRead=(p:any,extra:any={})=>invoke('readWalletAnalyticsV2',endpoint,buyer,{view:p.view,fetch:fetchPage(p),now:clock,...extra});

test('outcomes v2 confirmed requested Buy beyond financial fence preserves sponsor and nonexecuted reach',async()=>{
 const p=await fixture();p.rows=[await attempt()];p.total_rows='1';
 const result=await walletRead(p);assert.equal(result.page.rows[0].receipt.fee_payer,sponsor);assert.equal(result.page.rows[0].requested_buys[0].buyer,buyer);assert.equal(result.page.rows[0].requested_buys[0].reached,'after_failure');assert.equal('gross_micro' in result.page.rows[0],false);
 for(const mutate of [(r:any)=>r.requested_buys[0].buyer=sponsor,(r:any)=>r.requested_buys[0].position=sponsor,(r:any)=>r.requested_buys[0].reached='at_failure',(r:any)=>r.error.custom_code=4,(r:any)=>r.receipt.signature='1'.repeat(65),(r:any)=>r.receipt.block_hash='1'.repeat(33)]){
  const bad=structuredClone(p);mutate(bad.rows[0]);await assert.rejects(walletRead(bad));
 }
 const foreign=structuredClone(p),buy=foreign.rows[0].requested_buys[0];buy.buyer=sponsor;
 buy.position=(await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('position'),getAddressEncoder().encode(buy.market),getAddressEncoder().encode(sponsor)]}))[0];
 await assert.rejects(walletRead(foreign));
});
test('outcomes fee zero max and unknown are distinct and malformed pairs refuse',async()=>{
 const p=await fixture();p.rows=[await attempt()];p.total_rows='1';await walletRead(p);
 for(const [fee,reason] of [['0',null],['18446744073709551615',null],[null,'missing'],[null,'null'],[null,'invalid_representation']]){
  const row=structuredClone(p);row.rows[0].receipt.network_fee_lamports=fee;row.rows[0].receipt.network_fee_unknown_reason=reason;await walletRead(row);
 }
 for(const [fee,reason] of [[null,null],['0','missing'],['18446744073709551616',null],['-1',null]]){
  const row=structuredClone(p);row.rows[0].receipt.network_fee_lamports=fee;row.rows[0].receipt.network_fee_unknown_reason=reason;await assert.rejects(walletRead(row));
 }
});
test('outcomes incomplete needs verified association and unavailable reason',async()=>{
 const p=await fixture(),row=await attempt();p.rows=[{kind:'incomplete_evidence',receipt:row.receipt,requested_buys:row.requested_buys,requested_openings:[],reason:'insufficient_finality',availability:'unavailable',unknown_reasons:['insufficient_finality']}];p.rows[0].requested_buys[0].reached='successful';p.total_rows='1';await walletRead(p);
 for(const mutate of [(r:any)=>r.availability='available',(r:any)=>r.unknown_reasons=[],(r:any)=>r.requested_buys=[],(r:any)=>r.reason='invented',(r:any)=>r.requested_buys[0].buyer=beneficiary]){
  const bad=structuredClone(p);mutate(bad.rows[0]);await assert.rejects(walletRead(bad));
 }
});
test('outcomes opening keeps requestor beneficiary and sponsor separate',async()=>{
 const p=await fixture(),old=await attempt('19'),buy=old.requested_buys[0];
 const [subject]=await getProgramDerivedAddress({programAddress:program,seeds:[new TextEncoder().encode('position'),getAddressEncoder().encode(buy.market),getAddressEncoder().encode(beneficiary)]});
 p.rows=[{kind:'successful_effects',availability:'available',unknown_reasons:[],payload:{kind:'eventless_opening',receipt:{...old.receipt,finality:'finalized'},opening:{outer_index:'0',opening_type:'position',requestor:buyer,beneficiary,subject,market:buy.market,market_id:marketId}}}];p.total_rows='1';
 const value=await walletRead(p);assert.equal(value.page.rows[0].payload.opening.beneficiary,beneficiary);
 for(const mutate of [(r:any)=>r.payload.opening.requestor=beneficiary,(r:any)=>r.payload.opening.subject=buyer,(r:any)=>r.payload.receipt.finality='confirmed',(r:any)=>r.payload.receipt.slot='21']){
  const bad=structuredClone(p);mutate(bad.rows[0]);await assert.rejects(walletRead(bad));
 }
});
test('outcomes version root and cursor refuse before network while v2 view preserves TTL',async()=>{
 const a=await fixture(1),association=(await attempt()).requested_buys[0];
 a.rows=[{kind:'activity',market:association.market,market_id:marketId,terms_hash:'bc'.repeat(32),causal_id:{slot:'19',block_ordinal:'1',outer_index:'0',inner_ordinal:'0'},event_kind:'Settled',block_time:null,authority:buyer,outcome_id:null,gross_micro:null,shares_q64:null,stored_p_q64:null,availability:'available',unknown_reasons:[]}];a.total_rows='2';a.next_cursor='cd'.repeat(32);
 const one=await invoke('readWalletAnalytics',endpoint,buyer,{view:'activity',limit:1,fetch:fetchPage(a),now:clock});assert.ok(one.next);
 const b=await fixture();b.rows=[await attempt()];b.total_rows='2';b.next_cursor='ca'.repeat(32);
 const two=await walletRead(b,{limit:1});assert.ok(two.next);let calls=0;const fetch=async()=>{calls++;throw Error('Unexpected transport');};
 for(const [name,selection] of [['readWalletAnalyticsV2',{snapshot:one.page.snapshot_id}],['readWalletAnalyticsV2',{cursor:one.next,limit:1}],['readWalletAnalytics',{snapshot:two.page.snapshot_id}],['readWalletAnalytics',{cursor:two.next,limit:1}],['readWalletAnalyticsV2',{view:'summary',cursor:two.next,limit:1}]] as const){
  await assert.rejects(invoke(name,endpoint,buyer,{view:'activity',...selection,fetch,now:clock}));
 }assert.equal(calls,0);
 const summary=structuredClone(b);summary.view='summary';summary.rows=[{kind:'summary',wallet:buyer,availability:'available',unknown_reasons:[],gross_micro:'0',profit_micro:'0',roi:null,resolved_count:'0',void_refunded_volume_micro:'0'}];summary.total_rows='1';summary.next_cursor=null;
 const result=await walletRead(summary,{snapshot:b.snapshot_id});assert.equal(result.page.snapshot_id,b.snapshot_id);assert.equal(result.page.expires_at,b.expires_at);
 const bad=structuredClone(summary);bad.expires_at='1800000301';await assert.rejects(walletRead(bad,{snapshot:b.snapshot_id}));
 // Lifetime coverage is root metadata, even when a new view has no financial rows.
 for(const initiallyComplete of [true,false]){
  const root=await fixture();root.availability=initiallyComplete?'available':'unavailable';
  root.coverage.complete=initiallyComplete;root.coverage.origin_admitted=initiallyComplete;
  root.coverage.unknown_reasons=initiallyComplete?[]:['unknown_origin'];
  await walletRead(root);
  const changed=structuredClone(root);changed.availability=initiallyComplete?'unavailable':'available';
  changed.coverage.complete=!initiallyComplete;changed.coverage.origin_admitted=!initiallyComplete;
  changed.coverage.unknown_reasons=initiallyComplete?['unknown_origin']:[];
  await assert.rejects(walletRead(changed,{snapshot:root.snapshot_id}));
  const repeated=await walletRead(root,{snapshot:root.snapshot_id});
  assert.equal(repeated.page.expires_at,root.expires_at);
 }

});
test('outcomes duplicate receipt refuses and display edits cannot rewrite cursor proof',async()=>{
 const p=await fixture(),r=await attempt();p.rows=[r];p.total_rows='2';p.next_cursor='cb'.repeat(32);
 const first=await walletRead(p,{limit:1});assert.ok(first.next);first.page.rows[0].receipt.slot='1';
 const next=structuredClone(p);next.rows[0].receipt.slot='20';next.rows[0].receipt.signature=getBase58Decoder().decode(new Uint8Array(64).fill(8));next.next_cursor=null;
 assert.equal((await walletRead(next,{limit:1,cursor:first.next})).next,null);
 const duplicated=structuredClone(p);duplicated.rows=[r,structuredClone(r)];duplicated.next_cursor=null;await assert.rejects(walletRead(duplicated));
});
test('outcomes integrity is closed 503 and never empty success',async()=>{
 const p=await fixture();await walletRead(p);const problem={type:'about:blank',title:'Service Unavailable',status:503,code:'integrity_incident'};
 await assert.rejects(walletRead(p,{fetch:async()=>new Response(JSON.stringify(problem),{status:503,headers:{'content-type':'application/problem+json'}})}),(error:any)=>error.name==='AnalyticsApiError'&&error.code==='integrity_incident'&&error.status===503);
 const bad={...problem,raw_error:'secret diagnostic'};
 await assert.rejects(walletRead(p,{fetch:async()=>new Response(JSON.stringify(bad),{status:503,headers:{'content-type':'application/problem+json'}})}),(error:any)=>error.code!=='integrity_incident');
});

test('outcomes receipt evidence survives unavailable financial coverage without available money',async()=>{
 const p=await fixture(),old=await attempt();p.availability='unavailable';p.coverage.complete=false;p.coverage.origin_admitted=false;p.coverage.unknown_reasons=['unknown_origin'];
 p.rows=[{kind:'incomplete_evidence',receipt:old.receipt,requested_buys:old.requested_buys,requested_openings:[],reason:'insufficient_finality',availability:'unavailable',unknown_reasons:['insufficient_finality','unknown_origin']}];p.rows[0].requested_buys[0].reached='successful';p.total_rows='1';
 const value=await walletRead(p);assert.equal(value.page.availability,'unavailable');assert.equal(value.page.rows[0].receipt.slot,'21');assert.equal('gross_micro' in value.page.rows[0],false);
 const unclosed=structuredClone(p);unclosed.rows[0].receipt.finality='finalized';unclosed.rows[0].reason='unclosed_prefix';unclosed.rows[0].unknown_reasons=['unclosed_prefix','unknown_origin'];await walletRead(unclosed);
 for(const valid of [p,unclosed]){
  for(const reached of ['before_failure','at_failure','after_failure','unknown']){
   const bad=structuredClone(valid);bad.rows[0].requested_buys[0].reached=reached;
   await assert.rejects(walletRead(bad));
  }
 }
 const unknown=structuredClone(p);unknown.rows[0].reason='unknown_observation';
 unknown.rows[0].unknown_reasons=['unknown_observation','unknown_origin'];
 unknown.rows[0].requested_buys[0].reached='unknown';await walletRead(unknown);
 for(const reached of ['successful','before_failure','at_failure','after_failure']){
  const bad=structuredClone(unknown);bad.rows[0].requested_buys[0].reached=reached;
  await assert.rejects(walletRead(bad));
 }

 const available=structuredClone(p);available.rows[0].availability='available';available.rows[0].unknown_reasons=[];await assert.rejects(walletRead(available));
});
test('outcomes successful nested financial event keeps original causal and money guards',async()=>{
 const p=await fixture(),old=await attempt('19'),buy=old.requested_buys[0],receipt={...old.receipt,finality:'finalized'};
 const event={kind:'activity',market:buy.market,market_id:marketId,terms_hash:'bc'.repeat(32),causal_id:{slot:'19',block_ordinal:receipt.block_ordinal,outer_index:'2',inner_ordinal:'0'},event_kind:'Bought',block_time:null,authority:buyer,outcome_id:'0',gross_micro:'1000000',shares_q64:(1n<<64n).toString(),stored_p_q64:(2n<<64n).toString(),availability:'available',unknown_reasons:[]};
 p.rows=[{kind:'successful_effects',availability:'available',unknown_reasons:[],payload:{kind:'event',event,receipt}}];p.total_rows='1';assert.equal((await walletRead(p)).page.rows[0].payload.event.gross_micro,'1000000');
 for(const mutate of [(r:any)=>{r.payload.receipt.slot='21';r.payload.event.causal_id.slot='21';},(r:any)=>r.payload.event.authority=sponsor,(r:any)=>r.payload.event.gross_micro='0',(r:any)=>r.payload.event.causal_id.block_ordinal='3',(r:any)=>r.availability='unavailable']){
  const bad=structuredClone(p);mutate(bad.rows[0]);await assert.rejects(walletRead(bad));
 }
});
