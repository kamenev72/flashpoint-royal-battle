import test from 'node:test';
import assert from 'node:assert/strict';
import * as api from '../src/read-api.js';
import * as social from '../src/social-api.js';
import * as wire from '../src/generated/api/index.js';
import {address,getProgramDerivedAddress} from '@solana/kit';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS} from '../src/generated/programs/index.js';

const endpoint='http://127.0.0.1:9911',marketId='a'.repeat(64);
const wallet='11111111111111111111111111111111',now=()=>1_800_000_000_000;
const invoke=(name:string,...args:unknown[])=> (api as unknown as Record<string,(...values:unknown[])=>Promise<any>>)[name]!(...args);
const profile=()=>({schema_version:2,wallet,display_name:null,version:'0',x_link:null});

test('analytics-wire public metadata is closed schema2 independent of chain disclosure',()=>{
 const schema=(wire as unknown as Record<string,{parse:(value:unknown)=>unknown}>).SocialPublicProfileSchema!;
 assert.deepEqual(schema.parse(profile()),profile());
 for(const extra of [{reveal_open_positions:false},{open_positions:[]},{schema_version:1}])assert.throws(()=>schema.parse({...profile(),...extra}));
});

test('analytics-wire rejects closed query context before transport',async()=>{
 let calls=0;const fetch=async()=>{calls++;throw Error('Unexpected transport');};
 for(const options of [
  {view:'history',period:'7d'}, {view:'activity',outcome:0}, {view:'positions',metric:'profit'},
  {view:'results',metric:'roi'}, {view:'holders',limit:101}, {view:'history',sourceId:'1'},
  {view:'history',cursor:{value:'b'.repeat(64)}}, {view:'history',extra:true},
 ])await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{...options,fetch,now}));
 for(const options of [
  {view:'positions',period:'7d'}, {view:'activity',period:'7d'},
  {view:'summary',period:'match'}, {view:'summary',period:'all-time',fixtureId:'1'},
  {view:'positions',outcome:0}, {view:'history',limit:0},
 ])await assert.rejects(invoke('readWalletAnalytics',endpoint,wallet,{...options,fetch,now}));
 const accessor={view:'history',fetch,now};Object.defineProperty(accessor,'limit',{get(){throw Error('Accessor executed');},enumerable:true});
 await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,accessor),{message:'Unknown analytics option'});
 assert.equal(calls,0);
});

test('analytics-wire rejects nonloopback endpoint and malformed identities before fetch',async()=>{
 let calls=0;const fetch=async()=>{calls++;throw Error('Unexpected transport');};
 for(const url of ['https://example.com','http://localhost:9911','http://127.0.0.1:9911/markets'])await assert.rejects(invoke('readMarketAnalytics',url,marketId,{view:'history',fetch,now}));
 for(const id of ['bad',marketId.toUpperCase(),'0'.repeat(63)])await assert.rejects(invoke('readMarketAnalytics',endpoint,id,{view:'history',fetch,now}));
 await assert.rejects(invoke('readWalletAnalytics',endpoint,'invalid',{view:'summary',fetch,now}));
 assert.equal(calls,0);
});

const Q64=1n<<64n;
async function page(view='history',root='market'):Promise<any>{
 const [market]=await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from({length:32},()=>0xaa)]});
 return {schema_version:1,snapshot_id:(root==='wallet'?'d':'a').repeat(64),expires_at:'1800000300',binding:{genesis:wallet,program:FLASHPOINT_MARKET_PROGRAM_ADDRESS,wallet:root==='wallet'?wallet:null,market:root==='market'?market:null,market_id:root==='market'?marketId:null,terms_hash:root==='market'?'b'.repeat(64):null,outcome_ids:root==='market'?['0','1']:[]},view,period:'all-time',metric:view==='results'?'multiple':null,outcome:view==='holders'?'0':null,as_of:'20',as_of_unix:'1800000000',commitment:'finalized',availability:'available',coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'20',census_slot:'20',intervals:[{from:'0',to:'20'}],unknown_reasons:[]},rows:[],total_rows:'0',next_cursor:null};
}
function history(p:any,slot='10',outcome='0'):any{return {kind:'history',market:p.binding.market,market_id:marketId,terms_hash:p.binding.terms_hash,outcome_id:outcome,causal_id:{slot,block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:'MarketCreated',block_time:null,stored_p_q64:(Q64*2n).toString(),authority:null,gross_micro:null,shares_q64:null,availability:'available',unknown_reasons:[]};}
function position(p:any):any {
 const outcomes=[0,1].map(index=>({outcome_id:String(index),shares_q64:index===0?Q64.toString():'0',entry_gross_micro:index===0?'500000':'0',average_entry:index===0?{gross_micro:'500000',shares_q64:Q64.toString()}:null,current_price_q64:Q64.toString(),price_as_of_slot:'20',price_as_of_unix:null,indicative_curve_value_micro:index===0?'1000000':'0',reference_change_num:index===0?'500000':null,reference_change_den_micro:index===0?'500000':null,availability:'available',unknown_reasons:[]}));
 return {kind:'position',wallet,market:p.binding.market,market_id:marketId,terms_hash:p.binding.terms_hash,source_id:'7',fixture_id:'1',status:'open',availability:'available',unknown_reasons:[],gross_micro:'500000',buy_count:'1',outcomes,indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:'1000000',reference_change_num:'500000',reference_change_den_micro:'500000',terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
}

test('analytics-wire accepts source price above one and exact indicative scale',async()=>{
 const raw=await page();raw.rows=[history(raw)];raw.total_rows='1';
 const value=await invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async(_url:any,init:any)=>{assert.equal(init.credentials,'omit');assert.equal(init.redirect,'error');assert.equal(init.referrerPolicy,'no-referrer');return Response.json(raw);},now});
 assert.equal(value.page.rows[0].stored_p_q64,(Q64*2n).toString());assert.equal(value.next,null);
 const p=await page('holders');p.rows=[position(p)];p.total_rows='1';
 const v=await invoke('readMarketAnalytics',endpoint,marketId,{view:'holders',outcome:0,fetch:async()=>Response.json(p),now});
 assert.equal(v.page.rows[0].outcomes[0].indicative_curve_value_micro,'1000000');
 for(const mutate of [(r:any)=>r.outcomes[0].indicative_curve_value_micro='1000000000000',(r:any)=>r.outcomes[0].reference_change_num='-0',(r:any)=>r.outcomes[0].average_entry.gross_micro='1',(r:any)=>r.gross_micro='500001',(r:any)=>r.indicative_curve_value_micro='1000001',(r:any)=>r.entitlement_micro='2',(r:any)=>r.outcomes[0].price_as_of_slot='21']){
  const bad=structuredClone(p);mutate(bad.rows[0]);await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'holders',outcome:0,fetch:async()=>Response.json(bad),now}));
 }
});

test('analytics-wire rejects closed-context violations and duplicate JSON keys',async()=>{
 const raw=await page();raw.rows=[history(raw)];raw.total_rows='1';
 for(const mutate of [(p:any)=>p.extra=true,(p:any)=>p.binding.program=wallet,(p:any)=>p.binding.market_id='b'.repeat(64),(p:any)=>p.binding.terms_hash='c'.repeat(64),(p:any)=>p.commitment='confirmed',(p:any)=>p.rows[0].causal_id.slot='21',(p:any)=>p.rows[0].stored_p_q64=(1n<<128n).toString(),(p:any)=>p.rows[0].causal_id.inner_ordinal='65536',(p:any)=>p.coverage.as_of='19',(p:any)=>p.coverage.origin_admitted=false,(p:any)=>p.coverage.census_slot=null,(p:any)=>p.coverage.census_slot='19',(p:any)=>p.coverage.source='accounting_projection',(p:any)=>p.rows.push(structuredClone(p.rows[0])),(p:any)=>p.rows[0].market=wallet]){
  const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async()=>Response.json(bad),now}));
 }
 const duplicate=JSON.stringify(raw).replace('"schema_version":1','"schema_version":1,"schema_version":1');
 await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async()=>new Response(duplicate,{headers:{'content-type':'application/json'}}),now}));
 for(const response of [new Response('{}',{headers:{'content-type':'text/plain'}}),new Response('{}',{status:302,headers:{'content-type':'application/json'}}),new Response('{}',{headers:{'content-type':'application/json','content-length':'9999999'}})])await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async()=>response,now}));
});

test('analytics-wire continuation pins full context, snapshot and receipt expiry',async()=>{
 const first=await page();first.rows=[history(first)];first.total_rows='2';first.next_cursor='c'.repeat(64);
 const a=await invoke('readMarketAnalytics',endpoint,marketId,{view:'history',limit:1,fetch:async()=>Response.json(first),now});assert.ok(a.next);
 const second=structuredClone(first);second.rows=[history(first,'11')];second.next_cursor=null;
 for(const mutate of [(p:any)=>p.snapshot_id='d'.repeat(64),(p:any)=>p.as_of='21',(p:any)=>p.expires_at='1800000301',(p:any)=>p.rows=[history(first)],(p:any)=>p.total_rows='3']){
  const bad=structuredClone(second);mutate(bad);await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'history',limit:1,cursor:a.next,fetch:async()=>Response.json(bad),now}));
 }
 let calls=0;for(const options of [{view:'activity'},{view:'history',outcome:1},{view:'history',limit:2},{view:'history',snapshot:'e'.repeat(64)}])await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{limit:1,...options,cursor:a.next,fetch:async()=>{calls++;return Response.json(second);},now}));assert.equal(calls,0);
 // A consumer's display mutation must not rewrite the private continuation proof.
 a.page.rows[0].causal_id.slot='19';
 const b=await invoke('readMarketAnalytics',endpoint,marketId,{view:'history',limit:1,cursor:a.next,fetch:async(url:any)=>{assert.match(url,/snapshot=a{64}/);assert.match(url,/cursor=c{64}/);return Response.json(second);},now});assert.equal(b.next,null);
 const stale=await page();let receipt=1_800_000_000_000;
 await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async()=>{receipt+=300_000;return Response.json(stale);},now:()=>receipt}));
});

test('analytics-wire wallet filtering is checked before public page acceptance',async()=>{
 const raw=await page('summary','wallet');raw.total_rows='1';raw.rows=[{kind:'summary',wallet,availability:'available',unknown_reasons:[],gross_micro:'0',profit_micro:'0',roi:null,resolved_count:'0',void_refunded_volume_micro:'0'}];
 const value=await invoke('readWalletAnalytics',endpoint,wallet,{view:'summary',fetch:async()=>Response.json(raw),now});assert.equal(value.page.rows[0].wallet,wallet);
 const wrong=structuredClone(raw);wrong.rows[0].wallet=address('ComputeBudget111111111111111111111111111111');
 await assert.rejects(invoke('readWalletAnalytics',endpoint,wallet,{view:'summary',fetch:async()=>Response.json(wrong),now}));
 const activity=await page('activity','wallet');activity.rows=[{...history(await page()),kind:'activity',authority:address('ComputeBudget111111111111111111111111111111'),event_kind:'Bought',gross_micro:'1',shares_q64:Q64.toString()}];activity.total_rows='1';
 await assert.rejects(invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',fetch:async()=>Response.json(activity),now}));
});

test('analytics-wire abort cancels a stalled source without publishing a page',async()=>{
 const controller=new AbortController();let canceled=false;
 const result=invoke('readMarketAnalytics',endpoint,marketId,{view:'history',signal:controller.signal,now,fetch:async()=>new Response(new ReadableStream({start(){queueMicrotask(()=>controller.abort());},cancel(){canceled=true;}}),{headers:{'content-type':'application/json'}})});
 await assert.rejects(result);assert.equal(canceled,true);
});

function result(p:any,gross:string,entitlement:string,owner=wallet):any {
 const row=position(p);row.kind='result';row.wallet=owner;row.status='resolved';row.gross_micro=gross;
 row.outcomes[0].entry_gross_micro=gross;row.outcomes[0].average_entry.gross_micro=gross;
 for(const outcome of row.outcomes){outcome.current_price_q64=null;outcome.indicative_curve_value_micro=null;outcome.reference_change_num=null;outcome.reference_change_den_micro=null;outcome.availability='unavailable';outcome.unknown_reasons=['terminal_lifecycle'];}
 row.indicative_availability='unavailable';row.indicative_unknown_reasons=['terminal_lifecycle'];row.indicative_curve_value_micro=null;row.reference_change_num=null;row.reference_change_den_micro=null;
 row.terminal_time='1800000000';row.winnings_micro=entitlement;row.cashback_micro='0';row.entitlement_micro=entitlement;row.profit_micro=(BigInt(entitlement)-BigInt(gross)).toString();row.roi={numerator:row.profit_micro,denominator:gross};row.result_multiple={numerator:entitlement,denominator:gross};row.refund_micro='0';row.paid_micro='0';row.claimable_micro=entitlement;return row;
}

test('analytics-wire multiple threshold and exact rank preserve profit and VOID semantics',async()=>{
 const raw=await page('results');raw.total_rows='1';raw.rows=[result(raw,'10000000','20000000')];
 await invoke('readMarketAnalytics',endpoint,marketId,{view:'results',metric:'multiple',fetch:async()=>Response.json(raw),now});
 const low=structuredClone(raw);low.rows=[result(low,'9999999','20000000')];
 await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'results',metric:'multiple',fetch:async()=>Response.json(low),now}));
 low.metric='profit';await invoke('readMarketAnalytics',endpoint,marketId,{view:'results',metric:'profit',fetch:async()=>Response.json(low),now});
 const ordered=structuredClone(raw);ordered.total_rows='2';ordered.rows=[result(ordered,'20000000','40000001',address('ComputeBudget111111111111111111111111111111')),result(ordered,'10000000','20000000')];
 await invoke('readMarketAnalytics',endpoint,marketId,{view:'results',metric:'multiple',fetch:async()=>Response.json(ordered),now});
 ordered.rows.reverse();await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'results',metric:'multiple',fetch:async()=>Response.json(ordered),now}));
 const refund=structuredClone(low);refund.rows[0].status='void';refund.rows[0].profit_micro='0';refund.rows[0].roi=null;refund.rows[0].result_multiple=null;refund.rows[0].refund_micro=refund.rows[0].gross_micro;refund.rows[0].entitlement_micro=refund.rows[0].gross_micro;refund.rows[0].claimable_micro=refund.rows[0].gross_micro;
 await invoke('readMarketAnalytics',endpoint,marketId,{view:'results',metric:'profit',fetch:async()=>Response.json(refund),now});
 refund.metric='multiple';await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'results',metric:'multiple',fetch:async()=>Response.json(refund),now}));
});

test('analytics-wire unavailable proof is explicit and wallet views share one root fence',async()=>{
 const raw=await page();raw.availability='unavailable';raw.coverage.complete=false;raw.coverage.origin_admitted=false;raw.coverage.unknown_reasons=['missing_conservation'];raw.rows=[history(raw)];raw.total_rows='1';raw.rows[0].availability='unavailable';raw.rows[0].unknown_reasons=['missing_conservation'];raw.rows[0].stored_p_q64=null;
 await invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async()=>Response.json(raw),now});
 raw.rows[0].stored_p_q64=Q64.toString();await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async()=>Response.json(raw),now}));
 const summary=await page('summary','wallet');summary.total_rows='1';summary.rows=[{kind:'summary',wallet,availability:'available',unknown_reasons:[],gross_micro:'0',profit_micro:'0',roi:null,resolved_count:'0',void_refunded_volume_micro:'0'}];
 const pinned=await invoke('readWalletAnalytics',endpoint,wallet,{view:'summary',period:'all-time',fetch:async()=>Response.json(summary),now});
 const positions=await page('positions','wallet');
 await invoke('readWalletAnalytics',endpoint,wallet,{view:'positions',period:'all-time',snapshot:pinned.page.snapshot_id,fetch:async(url:any)=>{assert.match(url,/snapshot=d{64}/);return Response.json(positions);},now});
 const historyPage=await page('history','wallet');historyPage.period='7d';await invoke('readWalletAnalytics',endpoint,wallet,{view:'history',period:'7d',snapshot:pinned.page.snapshot_id,fetch:async()=>Response.json(historyPage),now});
 positions.as_of='21';await assert.rejects(invoke('readWalletAnalytics',endpoint,wallet,{view:'positions',snapshot:pinned.page.snapshot_id,fetch:async()=>Response.json(positions),now}));
});

function unavailablePage(raw:any,globalProof=true):void {
 raw.availability='unavailable';raw.coverage.complete=false;raw.coverage.unknown_reasons=['missing_market_basis'];
 if(!globalProof){raw.coverage.origin_admitted=false;raw.coverage.census_slot=null;raw.coverage.intervals=[];raw.coverage.unknown_reasons=['missing_conservation'];}
}
function activity(p:any,event='Bought',slot='10'):any {
 return {...history(p,slot),kind:'activity',event_kind:event,authority:wallet,outcome_id:event==='Bought'?'0':null,gross_micro:event==='Bought'?'500000':null,shares_q64:event==='Bought'?Q64.toString():null,stored_p_q64:event==='Bought'?Q64.toString():null};
}
function redactActivity(row:any):void {
 row.availability='unavailable';row.unknown_reasons=['missing_conservation'];
 row.authority=null;row.gross_micro=null;row.shares_q64=null;row.stored_p_q64=null;
}
function redactPosition(row:any):void {
 row.availability='unavailable';row.unknown_reasons=['missing_market_basis'];row.gross_micro=null;row.buy_count=null;
 row.indicative_availability='unavailable';row.indicative_unknown_reasons=['missing_market_basis'];row.indicative_curve_value_micro=null;row.reference_change_num=null;row.reference_change_den_micro=null;
 for(const outcome of row.outcomes){outcome.availability='unavailable';outcome.unknown_reasons=['missing_market_basis'];outcome.shares_q64=null;outcome.entry_gross_micro=null;outcome.average_entry=null;outcome.current_price_q64=null;outcome.price_as_of_slot=null;outcome.price_as_of_unix=null;outcome.indicative_curve_value_micro=null;outcome.reference_change_num=null;outcome.reference_change_den_micro=null;}
}
function zeroPosition(p:any):any {
 const row=position(p);row.wallet=address('ComputeBudget111111111111111111111111111111');row.gross_micro='0';row.buy_count='0';row.indicative_curve_value_micro='0';row.reference_change_num=null;row.reference_change_den_micro=null;
 for(const outcome of row.outcomes){outcome.shares_q64='0';outcome.entry_gross_micro='0';outcome.average_entry=null;outcome.indicative_curve_value_micro='0';outcome.reference_change_num=null;outcome.reference_change_den_micro=null;}
 return row;
}

test('analytics-wire wallet activity admits redacted unavailable rows under its bound wallet root',async()=>{
 const raw=await page('activity','wallet');unavailablePage(raw,false);
 const market=await page();raw.rows=[activity(market,'Bought','11'),activity(market,'Settled','10')];raw.rows.forEach(redactActivity);raw.total_rows='2';
 const value=await invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',fetch:async()=>Response.json(raw),now});
 assert.equal(value.page.binding.wallet,wallet);assert.deepEqual(value.page.rows.map((row:any)=>row.event_kind),['Bought','Settled']);
 for(const row of value.page.rows){assert.equal(row.availability,'unavailable');assert.equal(row.authority,null);assert.equal(row.gross_micro,null);assert.equal(row.shares_q64,null);assert.equal(row.stored_p_q64,null);}
 const firstPage=structuredClone(raw);firstPage.rows=[raw.rows[0]];firstPage.next_cursor='e'.repeat(64);
 const first=await invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',limit:1,fetch:async()=>Response.json(firstPage),now});assert.ok(first.next);
 const second=structuredClone(raw);second.rows=[raw.rows[1]];
 const continued=await invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',limit:1,cursor:first.next,fetch:async()=>Response.json(second),now});assert.equal(continued.page.rows[0].event_kind,'Settled');
 const reversed=structuredClone(second);reversed.rows[0].causal_id.slot='12';
 await assert.rejects(invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',limit:1,cursor:first.next,fetch:async()=>Response.json(reversed),now}));
});

test('analytics-wire wallet activity refuses unredacted unavailable rows and foreign roots',async()=>{
 const raw=await page('activity','wallet');unavailablePage(raw,false);raw.rows=[activity(await page())];redactActivity(raw.rows[0]);raw.total_rows='1';
 for(const mutate of [
  (p:any)=>p.rows[0].authority=wallet,(p:any)=>p.rows[0].authority=address('ComputeBudget111111111111111111111111111111'),
  (p:any)=>p.rows[0].gross_micro='1',(p:any)=>p.rows[0].shares_q64=Q64.toString(),(p:any)=>p.rows[0].stored_p_q64=Q64.toString(),
  (p:any)=>p.rows[0].event_kind='Paused',(p:any)=>p.rows[0].unknown_reasons=[],(p:any)=>p.binding.wallet=address('ComputeBudget111111111111111111111111111111'),
  (p:any)=>p.commitment='confirmed',(p:any)=>p.rows[0].causal_id.slot='21',
 ]){const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',fetch:async()=>Response.json(bad),now}));}
});

test('analytics-wire available wallet buys require their wallet and exact fill amounts',async()=>{
 const raw=await page('activity','wallet');raw.rows=[activity(await page())];raw.total_rows='1';
 await invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',fetch:async()=>Response.json(raw),now});
 for(const mutate of [(p:any)=>p.rows[0].authority=address('ComputeBudget111111111111111111111111111111'),(p:any)=>p.rows[0].authority=null,(p:any)=>{p.rows[0].gross_micro=null;p.rows[0].shares_q64=null;}]){
  const bad=structuredClone(raw);mutate(bad);await assert.rejects(invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',fetch:async()=>Response.json(bad),now}));
 }
 const settled=structuredClone(raw);settled.rows=[activity(await page(),'Settled')];
 await invoke('readWalletAnalytics',endpoint,wallet,{view:'activity',fetch:async()=>Response.json(settled),now});
});

test('analytics-wire available source price rows refuse missing and zero stored price',async()=>{
 for(const view of ['history','activity']){
  const raw=await page(view);raw.rows=[view==='history'?history(raw):activity(raw)];raw.total_rows='1';
  if(view==='history'){const bought=activity(raw);bought.kind='history';bought.causal_id.slot='11';raw.rows.push(bought);raw.total_rows='2';}
  await invoke('readMarketAnalytics',endpoint,marketId,{view,fetch:async()=>Response.json(raw),now});
  for(let index=0;index<raw.rows.length;index++)for(const price of [null,'0']){
   const bad=structuredClone(raw);bad.rows[index].stored_p_q64=price;
   await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{view,fetch:async()=>Response.json(bad),now}));
  }
 }
 const lifecycle=await page('activity');lifecycle.rows=[activity(lifecycle,'Paused','12'),activity(lifecycle,'Resolved','11'),activity(lifecycle,'Settled','10')];lifecycle.total_rows='3';
 await invoke('readMarketAnalytics',endpoint,marketId,{view:'activity',fetch:async()=>Response.json(lifecycle),now});
});

for(const rowKind of ['history','activity','position','result','summary'])test(`analytics-wire available ${rowKind} rows require global conservation even on an unavailable page`,async()=>{
 const view=rowKind==='position'?'positions':rowKind==='result'?'results':rowKind,root=rowKind==='summary'?'wallet':'market';
 const raw=await page(view,root);unavailablePage(raw);raw.total_rows='1';
 raw.rows=[rowKind==='history'?history(raw):rowKind==='activity'?activity(raw):rowKind==='position'?position(raw):rowKind==='result'?result(raw,'10000000','20000000'):{kind:'summary',wallet,availability:'available',unknown_reasons:[],gross_micro:'0',profit_micro:'0',roi:null,resolved_count:'0',void_refunded_volume_micro:'0'}];
 const read=(value:any)=>invoke(root==='wallet'?'readWalletAnalytics':'readMarketAnalytics',endpoint,root==='wallet'?wallet:marketId,{view,fetch:async()=>Response.json(value),now});
 await read(raw);
 for(const mutate of [
  (p:any)=>p.coverage.origin_admitted=false,(p:any)=>p.coverage.census_slot=null,(p:any)=>p.coverage.census_slot='19',(p:any)=>p.coverage.intervals=[],
  (p:any)=>p.coverage.intervals=[{from:'0',to:'10'},{from:'11',to:'20'}],(p:any)=>p.coverage.intervals=[{from:'1',to:'20'}],
  (p:any)=>p.coverage.intervals=[{from:'0',to:'19'}],(p:any)=>p.coverage.source='accounting_projection',
  (p:any)=>p.binding.genesis=null,(p:any)=>p.binding.program=null,
 ]){const bad=structuredClone(raw);mutate(bad);await assert.rejects(read(bad));}
});

test('analytics-wire partial history keeps verified money beside a redacted row with global proof',async()=>{
 const raw=await page();unavailablePage(raw);raw.total_rows='2';raw.rows=[history(raw,'10'),history(raw,'11')];
 raw.rows[1].availability='unavailable';raw.rows[1].unknown_reasons=['missing_market_basis'];raw.rows[1].stored_p_q64=null;
 const value=await invoke('readMarketAnalytics',endpoint,marketId,{view:'history',fetch:async()=>Response.json(raw),now});
 assert.equal(value.page.availability,'unavailable');assert.equal(value.page.rows[0].stored_p_q64,(Q64*2n).toString());assert.equal(value.page.rows[1].stored_p_q64,null);
});

for(const view of ['holders','positions'])test(`analytics-wire ${view} continuation ranks known zero before unknown and rejects reversed order`,async()=>{
 const raw=await page(view);unavailablePage(raw);raw.total_rows='2';raw.next_cursor='c'.repeat(64);
 const known=zeroPosition(raw),unknown=position(raw);redactPosition(unknown);raw.rows=[known];
 const options={view,...(view==='holders'?{outcome:0}:{}),limit:1,now};
 const first=await invoke('readMarketAnalytics',endpoint,marketId,{...options,fetch:async()=>Response.json(raw)});assert.ok(first.next);
 const second=structuredClone(raw);second.rows=[unknown];second.next_cursor=null;
 const value=await invoke('readMarketAnalytics',endpoint,marketId,{...options,cursor:first.next,fetch:async()=>Response.json(second)});assert.equal(value.page.rows[0].wallet,wallet);
 const reversed=structuredClone(raw);reversed.rows=[unknown,known];reversed.next_cursor=null;
 await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{...options,limit:2,fetch:async()=>Response.json(reversed)}));
 const otherUnknown=structuredClone(unknown);otherUnknown.wallet=known.wallet;
 const onlyUnknown=structuredClone(raw);onlyUnknown.rows=[unknown,otherUnknown];onlyUnknown.next_cursor=null;
 await invoke('readMarketAnalytics',endpoint,marketId,{...options,limit:2,fetch:async()=>Response.json(onlyUnknown)});
 onlyUnknown.rows.reverse();await assert.rejects(invoke('readMarketAnalytics',endpoint,marketId,{...options,limit:2,fetch:async()=>Response.json(onlyUnknown)}));
});

test('local rehearsal reads wait for the single owned keeper; public edges keep 10 s',()=>{
 assert.equal(api.readTimeoutMs(endpoint),45_000);
 assert.equal(api.readTimeoutMs(api.createPublicApiProfile('https://api.flashpoint.example')),10_000);
});

test('analytics and profile reads abort at readTimeoutMs: 45 s on localhost, 10 s at a public edge',async t=>{
 t.mock.timers.enable({apis:['setTimeout']});
 const settle=()=>new Promise<void>(resolve=>setImmediate(resolve));
 const hang=async(_url:unknown,init?:RequestInit)=>new Promise<Response>((_resolve,reject)=>
  init?.signal?.addEventListener('abort',()=>reject(Error('aborted')),{once:true}));
 const edge=api.createPublicApiProfile('https://api.flashpoint.example');
 const reads=(target:api.ApiEndpoint)=>[
  ()=>invoke('readWalletAnalytics',target,wallet,{view:'history',limit:1,now,fetch:hang}),
  ()=>social.readPublicProfile(target,wallet,{fetch:hang}),
 ];
 for(const [target,bound] of [[endpoint,45_000],[edge,10_000]] as const)for(const read of reads(target)){
  let settled=false;const result=read();void result.then(()=>{settled=true;},()=>{settled=true;});
  await settle();t.mock.timers.tick(bound-1);await settle();assert.equal(settled,false);
  t.mock.timers.tick(1);await assert.rejects(result);
 }
});
