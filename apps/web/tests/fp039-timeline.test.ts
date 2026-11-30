import {beforeAll,describe,expect,it,vi} from 'vitest';
import {webcrypto} from 'node:crypto';
import {createTimelineState,EngineError,MAX_ENTRIES,MODEL_COPY,TICKS,tickSecond,type BuyRequest,type TimelineState} from '../e2e/fixtures/fp039-timeline';
import {deriveProtocolPlan,FP039_MATCH,type MatchScript} from '../e2e/fixtures/fp039-match-script';
const CALLS=3485;// operator 2026-10-25: first goal at 12′, quiet-minute trickle (2081 protocol + 610 lead-ft + 794 mw-ft)
import {FP039_FLOWS,generateFlow} from '../e2e/fixtures/fp039-order-flow';
import {P0_Q64,Q64} from '../e2e/fixtures/fp039-curve';
let base:TimelineState;
beforeAll(async()=>{vi.stubGlobal('crypto',webcrypto);base=await createTimelineState();});
const req=(overrides:Partial<BuyRequest>={}):BuyRequest=>({market:'eq-arg-h1',outcome:0,grossMicro:25000000n,stop:32,...overrides});
const lone:MatchScript={...FP039_MATCH,events:[{kind:'kickoff',minute:0},{kind:'goal',minute:10,side:2,actionId:10,review:null},{kind:'half_time',minute:45},{kind:'second_half',minute:46},{kind:'full_time',minute:90}]};
// operator 2026-10-14 round 2: final pre-answer ledgers over the rewritten MODEL flows (no longer the Rust golden flow); kernel unchanged.
const pins=[
 ['ng-h1',40,138670000000n,[803234493440858767967n,470059309465433844263n,736635654569617380418n],[32747224188355097162320n,99030739005058144693573n,19036664771406826039005n],622],
 ['eq-arg-h1',40,129899000000n,[493432723527113987028n,116475747197833794855n],[89513705521959894995952n,205121771252755184069897n],470],
 ['lead-ft',72,161259000000n,[694777810775904763405n,1032924772959965027548n,250656284344404405840n],[46749453710005314038538n,52963059149741905208975n,63904813120320892885518n],610],
 ['ng-h2',93,146853000000n,[253283361682400276962n,610942861299549060136n,752155354370504601132n],[197294785166746741543134n,35090831755891152704580n,30004188689965770428841n],569],
 ['eq-eng-h2',93,135877000000n,[1126073161402925148500n,157967578890815613852n],[41059985047962842822014n,163893997152428764655972n],420],
] as const;
describe('persistent MODEL timeline',()=>{
 it.each(pins)('reproduces the pinned pre-answer ledger for %s',(key,stop,r,p,s,count)=>{
  const m=base.market(key,stop);expect(m.reserveR).toBe(r);expect(m.outcomes.map(o=>o.p)).toEqual(p);expect(m.outcomes.map(o=>o.s)).toEqual(s);expect(m.buyCount).toBe(BigInt(count));
 });
 // operator 2026-10-14: main match-winner market for the demo
 // operator 2026-10-14 round 2: lead-ft added
 it('builds 99 stops, 6 markets and exactly 3485 base kernel calls',()=>{expect(base.stops).toHaveLength(99);expect(base.markets.map(m=>m.key)).toEqual(['mw-ft','eq-arg-h1','ng-h1','lead-ft','eq-eng-h2','ng-h2']);expect(base.diagnostics.quoteCalls).toBe(CALLS);});
 it('native_creation_event_is_distinct_from_pause_resume_lifecycle',()=>{
  // Native create.rs starts event_seq at 1; pause/resume each increment it.
  for(const plan of base.markets){const born=base.market(plan.key,plan.birthStop);
   expect(born.buyCount).toBe(0n);expect(born.lifecycleSeq).toBe(2);
   expect(born.eventSeq).toBe(3);expect(born.lifecycleEventSeq).toBe(3);
   for(const stop of base.stops){const market=base.market(plan.key,stop.index);
    expect(market.eventSeq).toBe(market.status==='unborn'?0:1+market.lifecycleSeq+Number(market.buyCount));
   }
  }
 });
 it('holds conservation and curve bounds at every market/stop',()=>{
  for(const v of base.markets){let prev=base.market(v.key,0);for(const stop of base.stops){const m=base.market(v.key,stop.index);
   expect(m.reserveR).toBe(m.outcomes.reduce((n,o)=>n+o.r,0n));expect(m.totalGross).toBe(m.reserveR+m.feeLocked);
   m.outcomes.forEach((o,i)=>{expect(o.p>=P0_Q64).toBe(true);expect(o.p>=prev.outcomes[i].p).toBe(true);if(o.s>0n)expect(o.p*o.s*1000000n<=m.reserveR<<128n).toBe(true);});
   if(m.status!=='unborn')expect(m.eventSeq).toBe(1+m.lifecycleSeq+Number(m.buyCount));expect(Object.isFrozen(m)).toBe(true);prev=m;
  }}
 });
 // operator 2026-10-14 round 2: MODEL product decision — early settlement on the deciding goal (keeper settles at period end, follow-up P4):
 // h1 markets pause answer_known and resolve at 38′ post (41); h2 markets pause for VAR at 94 and resolve at the 89′ confirmation (96).
 it('keeps exact lifecycle snapshots and event counters between transitions',()=>{
  for(const v of base.markets.filter(v=>!v.product)){const h1=v.period===1,birth=h1?14:73,pause=h1?41:94,settle=h1?41:96;
   expect([v.settleStop,v.settleMinute]).toEqual([settle,h1?38:89]);
   for(const stop of base.stops){const m=base.market(v.key,stop.index);
    expect(m.status).toBe(stop.index<birth?'unborn':stop.index<pause?'open':stop.index<settle?'paused':'resolved');
    expect(m.result===null).toBe(stop.index<settle);
    expect(m.lifecycleSeq).toBe(stop.index<birth?0:stop.index<pause?2:stop.index<settle?3:4);
    if(stop.index>=birth){expect(m.epoch).toBe(1);const transition=stop.index>=settle?settle:stop.index>=pause?pause:birth;const snapshot=base.market(v.key,transition);
     expect(m.lifecycleSupplyQ64).toBe(snapshot.lifecycleSupplyQ64);expect(m.lifecycleEventSeq).toBe(snapshot.lifecycleEventSeq);
     expect(m.lifecycleEventSeq).toBe(snapshot.eventSeq);}
   }
   expect(base.market(v.key,birth).lifecycleSupplyQ64).toEqual(Array.from({length:v.k},()=>0n));
   expect(base.market(v.key,pause).lifecycleSupplyQ64).toEqual(base.market(v.key,pause-1).outcomes.map(o=>o.s));
   if(!h1){expect(base.market(v.key,95).pauseReason).toBe('var_review');expect(base.market(v.key,96).status).toBe('resolved');expect(base.market(v.key,96).lifecycleSupplyQ64).toEqual(base.market(v.key,94).lifecycleSupplyQ64);}
  }
 });
 it('has exactly ten discrete content states, independent of entries',()=>{
  const changes=base.stops.filter((s,i)=>i&&base.discreteKey(i)!==base.discreteKey(i-1)).map(s=>s.index);expect(changes).toEqual([1,14,41,49,50,73,94,96,98]);
  const changed=base.withEntry(req()).state;for(const s of base.stops)expect(changed.discreteKey(s.index)).toBe(base.discreteKey(s.index));
 });
 it('integer seconds are equivalent to stop membership for full-life history',()=>{
  for(const v of base.markets){const history=base.history(v.key);expect(Object.isFrozen(history)).toBe(true);expect(base.history(v.key)).toBe(history);
   for(const s of base.stops){const cutoff=s.minute*60-(s.sub==='pre'?1:0),visible=base.visibleHistory(v.key,s.index);
    expect(visible).toEqual(history.filter(h=>h.second<=cutoff));expect(visible).toHaveLength(base.market(v.key,s.index).historyLength);
    expect(visible).toBe(base.visibleHistory(v.key,s.index));expect(Object.isFrozen(visible)).toBe(true);
    visible.forEach(h=>{expect(h.stop<=s.index).toBe(true);expect(Number.isInteger(h.second)).toBe(true);});
   }
   for(const h of history){if(h.kind==='created')expect(h.second).toBe(v.birthMinute*60-(base.stops[v.birthStop].sub==='pre'?1:0));else expect(h.second>=(h.minute-1)*60+1&&h.second<=h.minute*60-1).toBe(true);expect('x' in h).toBe(false);}
   expect(base.priceDomain(v.key)).toEqual({minQ64:P0_Q64,maxQ64:history.reduce((p,h)=>h.pAfterQ64>p?h.pAfterQ64:p,P0_Q64)});
  }
 });
 it('preview exactly equals a committed immutable fill',()=>{
  const p=base.previewBuy(req()),{state,entry}=base.withEntry(req());expect(p.binding).toEqual({revision:0,stop:32,tick:0});expect(p.prevShares).toBe(0n);
  for(const k of ['shares','fee','net','postP','postR','postS'] as const)expect(p[k]).toBe(entry.fill[k]);
  expect(p.averagePriceMicroPerShare).toBe(25000000n*Q64/p.shares);expect(state.position('eq-arg-h1',32)!.legs[0].payoutIfWinsNow).toBe(28860701n);// operator 2026-10-25: first goal at 12′, quiet-minute trickleexpect(base.entries).toEqual([]);
 });
 it('pins entry fill and all five payout values plus winning settlement',()=>{
  // operator 2026-10-14 round 2: rewritten flows; the market settles at the 38′ goal (stop 41), not at half-time.
  const {state,entry}=base.withEntry(req());expect(entry.fill).toMatchObject({shares:32898113391264386318n,branch:2,fee:500000n,net:24500000n,preP:253225742952253409528n,postP:253606945077537057757n,postR:23985500000n,postS:27340904563222661982982n});
  expect([32,33,35,37,40].map(s=>state.position('eq-arg-h1',s)!.legs[0].payoutIfWinsNow)).toEqual([28860701n,29805327n,31411989n,46012003n,47729855n]);
  expect(state.position('eq-arg-h1',32)!.legs[0].multipleBps).toBe(11544n);
  expect(state.position('eq-arg-h1',40)!.settlement).toBe(null);
  expect(state.position('eq-arg-h1',41)!.settlement).toMatchObject({kind:'won',winnings:47729855n,cashback:0n,total:47729855n,multipleBps:19091n,label:'MODEL payout'});
  expect(state.market('eq-arg-h1',41).result).toEqual({kind:'resolved',winner:0,rFinal:129923500000n,sWinner:89550618023701427103247n});
 });
 it('suffix replay keeps prefix and every other-market object',async()=>{
  const {state,entry}=base.withEntry(req({market:'ng-h2',stop:77}));expect(entry.fill.shares).toBe(171025805753817054344n);expect(state.position('ng-h2',98)!.settlement!.total).toBe(127619825n);// operator 2026-10-14 round 2
  for(const v of base.markets)for(const s of base.stops){if(v.key!=='ng-h2'||s.index<77)expect(state.market(v.key,s.index)).toBe(base.market(v.key,s.index));else expect(state.market(v.key,s.index)).not.toBe(base.market(v.key,s.index));}
  const fresh=(await createTimelineState()).withEntry(req({market:'ng-h2',stop:77})).state;
  // version is a unique object stamp, so independent allocations differ.
  for(const s of base.stops){const {version:_a,...actual}=state.market('ng-h2',s.index),{version:_b,...expected}=fresh.market('ng-h2',s.index);expect(actual).toEqual(expected);}
  const later=generateFlow('ng-h2',3,FP039_FLOWS['ng-h2']).filter(b=>base.stopAt(b.minute,'pre')>77).length;
  expect(state.diagnostics.quoteCalls-base.diagnostics.quoteCalls).toBe(1+later);
 });
 it('earlier insertion refills later entries while preserving ids, gross and sequence',()=>{
  const a=base.withEntry(req({stop:37,id:'journal-1'}));const b=a.state.withEntry(req({id:'journal-2'}));
  expect(b.state.entries.map(e=>[e.id,e.seq,e.stop,e.grossMicro])).toEqual([['journal-1',1,37,25000000n],['journal-2',2,32,25000000n]]);
  expect(b.state.entries[0].fill.shares).not.toBe(a.entry.fill.shares);expect(b.state.revision).toBe(2);expect(a.state.entries[0]).toBe(a.entry);
  const ordered=base.withEntry(req({id:'journal-2'})).state.withEntry(req({stop:37,id:'journal-1'})).state;
  for(const s of base.stops)expect(b.state.market('eq-arg-h1',s.index).outcomes).toEqual(ordered.market('eq-arg-h1',s.index).outcomes);
 });
 it('birth-stop bootstrap precedes seeds and settles the pinned claim',()=>{
  const {state,entry}=base.withEntry(req({stop:14}));expect(entry.fill).toMatchObject({branch:0,shares:903890459611768029184n,preP:P0_Q64,postP:P0_Q64});expect(state.position('eq-arg-h1',41)!.settlement!.total).toBe(937844350n);// operator 2026-10-25: birth at 12′ post (stop 14)
  expect(base.sides('eq-arg-h1',14).every(s=>s.cold&&s.capQ64===null&&s.multipleBps===null)).toBe(true);
 });
 it('ghosts and entries use exact canonical TimeAt and seconds',()=>{
  const {state,entry}=base.withEntry(req());expect(state.position(entry.market,31)).toMatchObject({ghostEntries:['e1'],visibleEntries:[],legs:[]});expect(state.position(entry.market,32)!.visibleEntries).toEqual(['e1']);
  expect(state.moments.find(m=>m.kind==='entry')!.at).toBe(base.stops[32]);
  expect(state.history(entry.market).find(h=>h.entryId==='e1')!.second).toBe(1800);
  const pre=base.withEntry(req({stop:40})).state;expect(pre.history(entry.market).find(h=>h.entryId==='e1')!.second).toBe(2279);
 });
 it('reset restores cached base objects, increases revision and never reuses sequence',()=>{
  const a=base.withEntry(req()).state.withEntry(req({stop:37})).state,reset=a.withoutEntries();expect(reset.revision).toBe(3);expect(reset.entries).toEqual([]);expect(reset.moments).toBe(base.moments);
  for(const v of base.markets)for(const s of base.stops)expect(reset.market(v.key,s.index)).toBe(base.market(v.key,s.index));
  expect(reset.withEntry(req()).entry.id).toBe('e3');expect(reset.withoutEntries().revision).toBe(4);
 });
 it('lost referred position receives only cashback',()=>{
  for(const referred of [false,true]){const {state,entry}=base.withEntry(req({market:'ng-h1',outcome:0,referred}));expect(entry.fill.shares).toBe(18674044479469845096n);/* operator 2026-10-14 round 2 */expect(state.position('ng-h1',41)!.settlement).toMatchObject({kind:'lost',winnings:0n,total:referred?125000n:0n,cashback:referred?125000n:0n});}
 });
 it('unfunded winner voids and refunds gross without cashback',async()=>{
  const s=await createTimelineState({script:lone,flows:{'ng-h1':{firstMinute:11,opening:[200,200,0],rows:[[100,100,0],[100,100,0]]},'eq-eng-h1':{firstMinute:11,opening:[100,100],rows:[[50,50]]}}});
  const t=s.withEntry(req({market:'ng-h1',stop:s.stopAt(12),referred:true})).state;
  expect(t.market('ng-h1',t.stopAt(45)).result).toEqual({kind:'void',reason:'winner_no_shares'});expect(t.market('ng-h1',t.stopAt(45)).statusCode).toBe(3);
  expect(t.position('ng-h1',t.stopAt(45))).toMatchObject({status:'refunded',settlement:{kind:'refund',refund:25000000n,total:25000000n,cashback:0n}});
 });
 const rejects:readonly [string,Partial<BuyRequest>,string][]=[
  ['unborn',{market:'ng-h1',stop:12},'market_not_open'],/* operator 2026-10-14 round 2: eq-arg-h1 resolves at 41; mw-ft is paused for VAR at 94 */['paused',{market:'mw-ft',stop:94},'market_not_open'],['resolved',{stop:41},'market_not_open'],['outcome',{outcome:2},'invalid_outcome'],['negative outcome',{outcome:-1},'invalid_outcome'],['fraction outcome',{outcome:1.5},'invalid_outcome'],
  ['small',{grossMicro:999999n},'invalid_amount'],['large',{grossMicro:10000000001n},'invalid_amount'],['negative',{grossMicro:-1n},'invalid_amount'],['number',{grossMicro:25 as unknown as bigint},'invalid_amount'],
  ['stop99',{stop:99},'invalid_stop'],['negative stop',{stop:-1},'invalid_stop'],['fraction stop',{stop:32.5},'invalid_stop'],['unsafe stop',{stop:Number.MAX_SAFE_INTEGER+1},'invalid_stop'],
  ['market',{market:'ng-h3'},'unknown_market'],['old revision',{expectedRevision:1},'stale_revision'],['fraction revision',{expectedRevision:0.5},'stale_revision'],
  ['empty id',{id:''},'invalid_id'],['null id',{id:null as unknown as string},'invalid_id'],['long id',{id:'x'.repeat(65)},'invalid_id'],['bad id',{id:'a/b'},'invalid_id'],['bad referred',{referred:'yes' as unknown as boolean},'invalid_amount'],
 ];
 it.each(rejects)('atomically refuses %s',(_label,overrides,kind)=>{
  for(const action of [()=>base.previewBuy(req(overrides)),()=>base.withEntry(req(overrides))]){try{action();expect.fail('must reject');}catch(e){expect(e).toBeInstanceOf(EngineError);expect((e as EngineError).kind).toBe(kind);}}
  expect(base.revision).toBe(0);expect(base.entries).toEqual([]);expect(base.diagnostics.quoteCalls).toBe(CALLS);
 });
 it('accepts both bounds, validates unique ids, and refuses the 33rd entry',()=>{
  expect(base.withEntry(req({grossMicro:1000000n})).entry.grossMicro).toBe(1000000n);expect(base.withEntry(req({grossMicro:10000000000n})).entry.grossMicro).toBe(10000000000n);
  let s=base.withEntry(req({id:'a'.repeat(64)})).state;expect(()=>s.withEntry(req({id:'a'.repeat(64)}))).toThrow(EngineError);
  for(let i=1;i<MAX_ENTRIES;i++)s=s.withEntry(req()).state;expect(s.entries).toHaveLength(32);expect(()=>s.withEntry(req())).toThrowError(expect.objectContaining({kind:'entries_limit'}));
 });
 it('rejects unknown flow key and malformed maxEntries without replay',async()=>{await expect(createTimelineState({flows:{unknown:{firstMinute:29,opening:[5,5],rows:[[5,5]]}}})).rejects.toThrow();for(const maxEntries of [0,33,1.5,NaN])await expect(createTimelineState({maxEntries})).rejects.toThrow(EngineError);});
 it('side views are frozen/cached and cap multiple is at least 1x',()=>{
  expect(base.sides('eq-arg-h1',32)[0]).toMatchObject({priceQ64:253225742952253409528n,capQ64:298575650652922234655n,multipleBps:11790n,atCap:false});expect(base.sides('eq-arg-h1',32)[1].multipleBps).toBe(10047n);// operator 2026-10-14 round 2
  for(const v of base.markets)for(const s of base.stops){const sides=base.sides(v.key,s.index);expect(sides).toBe(base.sides(v.key,s.index));sides.forEach(v=>{if(v.multipleBps!==null)expect(v.multipleBps>=10000n).toBe(true);});}
 });
 it('canonical 20 moments use engine Stop identities and never expose winners',()=>{
  // operator 2026-10-14: main match-winner market for the demo
  // operator 2026-10-14 round 2: early settlement at the deciding goals (41, 73, 96) and the lead-ft birth at 41.
  expect(base.moments.map(m=>[m.kind,m.stop])).toEqual([['birth',0],['kickoff',1],['goal',14],['birth',14],['birth',14],['goal',41],['pause',41],['settle',41],['birth',41],['pause',41],['settle',41],['half_time',49],['goal',73],['pause',73],['settle',73],['birth',73],['birth',73],['goal',94],['var',94],['pause',94],['pause',94],['pause',94],['resume',96],['settle',96],['settle',96],['full_time',98],['pause',98],['settle',98]]);
  for(const m of base.moments){expect(m.at).toBe(base.stops[m.stop]);expect(Object.isFrozen(m)).toBe(true);expect('winner' in m).toBe(false);expect('winning_outcome' in m).toBe(false);}
  expect(base.moments.filter(m=>m.kind==='birth').map(m=>m.market)).toEqual(['mw-ft','eq-arg-h1','ng-h1','lead-ft','eq-eng-h2','ng-h2']);
 });
 it('a reviewed goal moment counts that goal while match score stays confirmed-only',()=>{
  const goal=base.moments.find(m=>m.kind==='goal'&&m.stop===94)!;
  expect(goal).toMatchObject({score:[2,2],underReview:true,valid:true,review:{until:base.stops[96]}});
  expect(base.match(94).score).toEqual([1,2]);
 });
 it('synthetic later native resume has its own moment',async()=>{
  const script:MatchScript={...FP039_MATCH,events:[{kind:'kickoff',minute:0},{kind:'goal',minute:10,side:1,actionId:10,review:null},{kind:'goal',minute:20,side:1,actionId:20,review:{until:21}},{kind:'half_time',minute:45},{kind:'second_half',minute:46},{kind:'full_time',minute:90}]};
  const s=await createTimelineState({script,flows:{}});expect(s.moments.filter(m=>m.kind==='resume')).toMatchObject([{market:'eq-arg-h1',stop:s.stopAt(21)}]);
 });
 it('born/fallback/existing follow catalogue ranks and ids roundtrip',()=>{
  // operator 2026-10-14: main match-winner market for the demo
  // operator 2026-10-14 round 2: lead-ft born at 41
  for(const s of base.stops){expect(base.born(s.index)).toEqual(s.index===0?['mw-ft']:s.index===14?['eq-arg-h1','ng-h1']:s.index===41?['lead-ft']:s.index===73?['eq-eng-h2','ng-h2']:[]);expect(base.fallbackMarket(s.index)).toBe(s.index<14?'mw-ft':s.index<41?'eq-arg-h1':s.index<73?'lead-ft':'eq-eng-h2');}
  expect(base.existing(80)).toHaveLength(6);for(const m of base.markets)expect(base.keyOf(m.marketId)).toBe(m.key);expect(base.keyOf('unknown')).toBe(null);
 });
 it('payoutDelta5 excludes new legs, preserves signed exact growth and rejects inputs',()=>{
  const s=base.withEntry(req()).state;
  expect(s.payoutDelta5('eq-arg-h1',base.stopAt(34),0)).toBe(null);
  const at=base.stopAt(35),prior=base.stopAt(30);expect(s.payoutDelta5('eq-arg-h1',at,0)).toBe(s.position('eq-arg-h1',at)!.legs[0].payoutIfWinsNow!-s.position('eq-arg-h1',prior)!.legs[0].payoutIfWinsNow!);
  expect(s.withEntry(req({stop:at})).state.payoutDelta5('eq-arg-h1',at,0)).toBe(null);
  expect(base.payoutDelta5('eq-arg-h1',at,0)).toBe(null);expect(()=>s.payoutDelta5('eq-arg-h1',at,-1)).toThrow(EngineError);
 });
 it('payoutDelta5 preserves negative change from later same-side MODEL buys',async()=>{
  const b=await createTimelineState({script:lone,flows:{'ng-h1':{firstMinute:11,opening:[0,0,0],rows:[[0,100,0],[0,0,0],[0,0,0],[0,0,0],[10000,0,0]]}}});
  const s=b.withEntry(req({market:'ng-h1',stop:b.stopAt(10)})).state,now=b.stopAt(16),prior=b.stopAt(11);
  const delta=s.payoutDelta5('ng-h1',now,0)!;
  expect(delta).toBe(s.position('ng-h1',now)!.legs[0].payoutIfWinsNow!-s.position('ng-h1',prior)!.legs[0].payoutIfWinsNow!);expect(delta<0n).toBe(true);
 });
 it('read APIs reject invalid stop and unknown market',()=>{for(const i of [-1,32.5,99,NaN]){expect(()=>base.match(i)).toThrow(EngineError);expect(()=>base.market('ng-h1',i)).toThrow(EngineError);}expect(()=>base.history('unknown')).toThrow(EngineError);expect(()=>base.stopAt(28,'bad' as 'pre')).toThrow(EngineError);});
 it('all views state MODEL evidence without live balance or quote copy',()=>{
  const s=base.withEntry(req()).state;for(const i of [0,30,32,41,49,77,94,98]){expect(s.match(i).evidence).toBe('model');for(const m of s.markets){expect(s.market(m.key,i).evidence).toBe('model');s.sides(m.key,i).forEach(v=>expect(v.evidence).toBe('model'));s.visibleHistory(m.key,i).forEach(v=>expect(v.evidence).toBe('model'));}}
  expect(s.entries[0].tag).toBe('what-if');expect(s.position('eq-arg-h1',32)!.evidence).toBe('model');expect(MODEL_COPY.banner).toBe('MODEL PREVIEW · scripted match and order flow');for(const text of Object.values(MODEL_COPY))expect(text).not.toMatch(/\b(live|quotes?|balance)\b/i);
 });

 // Operator 2026-10-25: «значения обновляются с шагом в 1 минуту матча … в ускоренной версии точно всё должно быть куда
 // более плавным». Sub-minute ticks reveal the next stop's scripted buys by second; tick 0 is the stop itself.
 describe('sub-minute ticks',()=>{
  it('a stop ticks only when the next stop has no lifecycle transition',()=>{
   expect(TICKS).toBe(8);
   for(const s of base.stops){const next=base.stops[s.index+1],transition=next!==undefined&&[0,14,41,73,94,96,98].includes(next.index);expect(base.ticks(s.index),`stop ${s.index}`).toBe(next===undefined||transition||next.minute!==s.minute+1?1:TICKS);}
   expect(base.ticks(base.stopAt(30))).toBe(TICKS);expect(base.ticks(base.stopAt(12,'pre'))).toBe(1);expect(base.ticks(base.stopAt(38,'pre'))).toBe(1);
  });
  it('ticks reveal exactly the buys up to their second, stay conserved and end at the next stop',()=>{
   for(const v of base.markets){const history=base.history(v.key);
    for(const s of base.stops){if(base.ticks(s.index)===1)continue;let prev=base.market(v.key,s.index);
     for(let t=0;t<TICKS;t++){const m=base.market(v.key,s.index,t),visible=base.visibleHistory(v.key,s.index,t);
      expect(visible).toEqual(history.filter(h=>h.second<=tickSecond(s,t)));expect(visible).toHaveLength(m.historyLength);
      expect(m.reserveR).toBe(m.outcomes.reduce((n,o)=>n+o.r,0n));expect(m.totalGross).toBe(m.reserveR+m.feeLocked);expect(m.status).toBe(base.market(v.key,s.index).status);
      expect(m.historyLength>=prev.historyLength).toBe(true);m.outcomes.forEach((o,i)=>expect(o.p>=prev.outcomes[i].p).toBe(true));prev=m;}
     const next=base.market(v.key,s.index+1);expect(prev.historyLength<=next.historyLength).toBe(true);
    }
   }
   // A busy flash minute moves within the minute: several distinct tick states at 30′ for eq-arg-h1.
   const at=base.stopAt(30),distinct=new Set(Array.from({length:TICKS},(_,t)=>base.market('eq-arg-h1',at,t).historyLength));expect(distinct.size).toBeGreaterThanOrEqual(4);
  });
  it('a sub-minute buy fills at the tick it was quoted on, inside the next stop',()=>{
   const request=req({tick:4}),preview=base.previewBuy(request),{state,entry}=base.withEntry(request);
   expect(preview.binding).toEqual({revision:0,stop:32,tick:4});expect(preview.preP).toBe(base.sides('eq-arg-h1',32,4)[0].priceQ64);expect(preview.preP).not.toBe(base.sides('eq-arg-h1',32)[0].priceQ64);
   for(const k of ['shares','fee','net','postP','postR','postS'] as const)expect(preview[k]).toBe(entry.fill[k]);
   expect(entry).toMatchObject({stop:32,tick:4});expect(state.history('eq-arg-h1').find(h=>h.entryId===entry.id)).toMatchObject({stop:33,second:tickSecond(base.stops[32],4)});
   expect(state.position('eq-arg-h1',32,3)).toMatchObject({visibleEntries:[],ghostEntries:[entry.id]});expect(state.position('eq-arg-h1',32,4)!.visibleEntries).toEqual([entry.id]);expect(state.position('eq-arg-h1',33)!.visibleEntries).toEqual([entry.id]);
   // Earlier stops and ticks are untouched; the rest of the minute replays after the entry.
   for(let t=0;t<4;t++){const x=state.market('eq-arg-h1',32,t),y=base.market('eq-arg-h1',32,t);expect([x.outcomes,x.historyLength,x.buyCount]).toEqual([y.outcomes,y.historyLength,y.buyCount]);}expect(state.market('eq-arg-h1',32)).toBe(base.market('eq-arg-h1',32));expect(state.market('eq-arg-h1',32,4).buyCount).toBe(base.market('eq-arg-h1',32,4).buyCount+1n);
   // The whole next stop replays from the ledger of stop 32 (its earlier buys too), then every later stop.
   const later=base.history('eq-arg-h1').filter(h=>h.kind==='buy'&&h.stop>=33).length;expect(state.diagnostics.quoteCalls-base.diagnostics.quoteCalls).toBe(1+later);
  });
  it('insertion order of tick and stop entries never changes the replayed ledgers',()=>{
   const a=base.withEntry(req({stop:35,id:'j1'})).state.withEntry(req({tick:4,id:'j2'})).state.withEntry(req({tick:2,outcome:1,id:'j3'})).state;
   const b=base.withEntry(req({tick:2,outcome:1,id:'j3'})).state.withEntry(req({tick:4,id:'j2'})).state.withEntry(req({stop:35,id:'j1'})).state;
   for(const s of base.stops)for(let t=0;t<base.ticks(s.index);t++){const x=a.market('eq-arg-h1',s.index,t),y=b.market('eq-arg-h1',s.index,t);expect(x.outcomes).toEqual(y.outcomes);expect(x.historyLength).toBe(y.historyLength);}
   for(const id of ['j1','j2','j3'])expect(a.entries.find(e=>e.id===id)!.fill).toEqual(b.entries.find(e=>e.id===id)!.fill);
   const reset=a.withoutEntries();for(const s of base.stops)for(let t=0;t<base.ticks(s.index);t++)expect(reset.market('eq-arg-h1',s.index,t)).toBe(base.market('eq-arg-h1',s.index,t));
  });
  it.each([['tick past the minute',{tick:TICKS}],['negative tick',{tick:-1}],['fraction tick',{tick:1.5}],['tick on a stop that does not tick',{stop:40,tick:1}]] as const)('refuses %s atomically',(_label,overrides)=>{
   for(const action of [()=>base.previewBuy(req(overrides)),()=>base.withEntry(req(overrides))])expect(action).toThrowError(expect.objectContaining({kind:'invalid_stop'}));
   expect(()=>base.market('eq-arg-h1',40,1)).toThrow(EngineError);expect(base.revision).toBe(0);expect(base.diagnostics.quoteCalls).toBe(CALLS);
  });
  it('payoutDelta5 compares the same tick five minutes earlier',()=>{
   const s=base.withEntry(req({stop:base.stopAt(29),tick:2})).state,now=base.stopAt(35),prior=base.stopAt(30);
   expect(s.payoutDelta5('eq-arg-h1',now,0,5)).toBe(s.position('eq-arg-h1',now,5)!.legs[0].payoutIfWinsNow!-s.position('eq-arg-h1',prior,5)!.legs[0].payoutIfWinsNow!);
   expect(s.payoutDelta5('eq-arg-h1',base.stopAt(34),0,1)).toBe(null);
  });
 });
 // operator 2026-10-14 round 2: MODEL "Who takes the lead? · before FT"
 it('lead-ft is born at 38′ post, stays open through half-time and settles at the 68′ Argentina goal',()=>{
  const v=base.markets.find(m=>m.key==='lead-ft')!;expect(v).toMatchObject({template:'next_goal',product:'take_lead',period:2,k:3,birthStop:41,birthMinute:38,settleStop:73,settleMinute:68,xDomain:[38,68],followRank:0});
  for(const s of base.stops){const m=base.market('lead-ft',s.index),i=s.index;expect(m.status).toBe(i<41?'unborn':i<73?'open':'resolved');expect(m.pending).toEqual(i<73?{kind:'unresolved'}:{kind:'winner',index:1,referenceSeq:6});}
  expect(base.market('lead-ft',73).result).toMatchObject({kind:'resolved',winner:1});expect(base.previewBuy(req({market:'lead-ft',outcome:2,stop:49})).minute).toBe(45);
 });
 describe('MODEL whole-match winner mw-ft',()=>{
  // operator 2026-10-14: main match-winner market for the demo
  it('is born at stop 0, open all match, paused only for the 88′ VAR window and at full time',()=>{
   const v=base.markets[0]!;expect(v).toMatchObject({key:'mw-ft',template:'next_goal',product:'match_winner',period:2,k:3,birthStop:0,birthMinute:0,settleStop:98,settleMinute:90,xDomain:[0,90],followRank:0});
   for(const s of base.stops){const m=base.market('mw-ft',s.index),i=s.index;
    expect([m.status,m.pauseReason]).toEqual(i<94?['open',null]:i<96?['paused','var_review']:i<98?['open',null]:['resolved',null]);
    expect(m.epoch).toBe(i<96?1:2);expect(m.lifecycleSeq).toBe(i<94?2:i<96?3:i<98?4:6);
    expect(m.pending).toEqual(i<98?{kind:'unresolved'}:{kind:'winner',index:2,referenceSeq:9});}
   expect(base.fallbackMarket(0)).toBe('mw-ft');expect(base.fallbackMarket(1)).toBe('mw-ft');expect(base.fallbackMarket(13)).toBe('mw-ft');
  });
  it('answers Draw (2-2 after the confirmed 88′ goal) and settles exactly at confirmed full time',()=>{
   expect(base.match(98).score).toEqual([2,2]);expect(base.market('mw-ft',97).result).toBeNull();
   // operator 2026-10-25: first goal at 12′, quiet-minute trickle (448,700 TEST USDC, 794 buys)
   expect(base.market('mw-ft',98).result).toEqual({kind:'resolved',winner:2,rFinal:439726000000n,sWinner:416973828014065591280120n});
   const m=base.market('mw-ft',97);expect(m.reserveR).toBe(439726000000n);expect(m.totalGross).toBe(448700000000n);expect(m.buyCount).toBe(794n);
   expect(base.sides('mw-ft',97).map(s=>s.multipleBps)).toEqual([17881n,16378n,21245n]);
   expect([1,12,30,40,70,89].map(mi=>base.sides('mw-ft',base.stopAt(mi)).map(s=>s.multipleBps))).toEqual([[11971n,19627n,23802n],[10006n,38403n,125638n],[10120n,48136n,90944n],[15312n,17263n,56028n],[18239n,11361n,51373n],[16856n,15434n,25328n]]);
  });
  it('a buy at minute 10 prices from the minute-10 stop and settles won/lost like the protocol markets',()=>{
   const stop=base.stopAt(10),draw=base.previewBuy(req({market:'mw-ft',outcome:2,stop}));
   expect(draw.preP).toBe(base.sides('mw-ft',stop)[2].priceQ64);expect(draw.preP).not.toBe(base.sides('mw-ft',base.stopAt(9))[2].priceQ64);
   expect([draw.shares,draw.fee,draw.net,draw.minute]).toEqual([123162532810584786736n,500000n,24500000n,10]);// operator 2026-10-14 round 2
   const won=base.withEntry(req({market:'mw-ft',outcome:2,stop})).state;
   expect(won.position('mw-ft',97)!.legs[0].payoutIfWinsNow).toBe(129969253n);
   expect(won.position('mw-ft',98)).toMatchObject({status:'won',settlement:{kind:'won',winnings:129969253n,total:129969253n,label:'MODEL payout'}});
   expect(base.withEntry(req({market:'mw-ft',outcome:0,stop,referred:true})).state.position('mw-ft',98)).toMatchObject({status:'lost',settlement:{kind:'lost',winnings:0n,cashback:125000n,total:125000n}});
  });
  it('accepts a pre-kickoff and post-VAR buy and refuses the VAR window and full time',()=>{
   const pre=base.withEntry(req({market:'mw-ft',outcome:0,stop:0}));expect(pre.entry.fill.preP).toBe(P0_Q64);expect(pre.state.history('mw-ft').find(h=>h.entryId===pre.entry.id)!.second).toBe(-1);
   expect(base.withEntry(req({market:'mw-ft',outcome:1,stop:96})).entry.minute).toBe(89);
   for(const stop of [94,95,98])expect(()=>base.previewBuy(req({market:'mw-ft',stop}))).toThrowError(expect.objectContaining({kind:'market_not_open'}));
  });
  // operator 2026-10-14 round 2: compares lifecycle and identity of the four protocol markets with both MODEL extensions (mw-ft, lead-ft) removed;
  // it still holds byte-for-byte because both runs use the same protocol flows.
  it('leaves the four protocol markets byte-identical to a protocol-only timeline',async()=>{
   const {'mw-ft':_winner,'lead-ft':_lead,...protocolFlows}=FP039_FLOWS,protocolOnly=await createTimelineState({script:{...FP039_MATCH,events:[{kind:'kickoff',minute:0},...FP039_MATCH.events.slice(1)]},flows:protocolFlows});
   expect(protocolOnly.markets.map(m=>m.key)).toEqual(['eq-arg-h1','ng-h1','eq-eng-h2','ng-h2']);expect(protocolOnly.diagnostics.quoteCalls).toBe(2081);
   for(const plan of protocolOnly.markets){expect(base.markets.find(m=>m.key===plan.key)).toEqual(plan);expect(base.history(plan.key)).toEqual(protocolOnly.history(plan.key));
    for(const s of base.stops){expect(base.market(plan.key,s.index)).toEqual(protocolOnly.market(plan.key,s.index));expect(base.sides(plan.key,s.index)).toEqual(protocolOnly.sides(plan.key,s.index));}}
  });
 });
});
