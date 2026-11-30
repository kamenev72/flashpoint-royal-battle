import {beforeAll, describe, expect, it, vi} from 'vitest';
import {webcrypto, createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {verifyNativeTerms} from '@flashpoint/client';
import {FP039_MATCH, LEAD_KEY, buildStops, deriveProtocolPlan, isLeadKey, nativeTermsRow, ScriptError, stopIndex, validateScript, type MatchScript, type MatchEvent} from '../e2e/fixtures/fp039-match-script';
import {marketDisplay} from '../src/display/teams';

beforeAll(() => vi.stubGlobal('crypto', webcrypto));
export const loneGoal: MatchScript = { ...FP039_MATCH, events: [{kind:'kickoff',minute:0},{kind:'goal',minute:10,side:2,actionId:10,review:null},{kind:'half_time',minute:45},{kind:'second_half',minute:46},{kind:'full_time',minute:90}] };
const change = (events: readonly MatchEvent[]): MatchScript => ({...FP039_MATCH, events});
const identities = {
 'ng-h1':['08018d14b61ac179c782b65c333268fc80e5ed81b4f58c5b75991845fc93f216','ec9617b1bc8bce61c2f1510b2166fed6ee9f9736bb33c7990931df28882c4040','0de3d6b41d1e330e28d3d83dad44e3989f361b493237ae4e94b5826d79f872c6'],
 'eq-arg-h1':['90057f6e80a77bc49d84958440bbf40825507e6ea3811936bdfa3568945a9498','d3e70dfd0612a74f650ea52d36fbaf3a82625410ae0539d7c93d5ca90d327416','ffbe3e067b4b2866c51c6df3925b192de799ef8850bda4ced7ed731538503253'],
 'ng-h2':['8345b86559aedea7eedadc9a19d9d00a22afe899f8e4fb5d93516bca5a6f3dc5','5d3e17c98c62941e8fb83b4fe3efe37f8eb7d311c4138e07cb7a89efcfd2067a','e6f2e3b41598e19e165f493048cb2c40d37189735ef4a87c44920f1f9d6f0543'],
 'eq-eng-h2':['e2034defec7952828312e22a1a910a06ca318a62885abdfb4be1b4118d40e160','82f548a97c671fdcc8ca12ae2a8dc8a0cf34379ec99b48c1d53a500b1f49ce2b','0c45406354071648afee7f3d42d1191fd0ba0c56aab98694cf62a27a1c166c63'],
 // operator 2026-10-14: main match-winner market for the demo; its question_key is ng-h2's (SDK accepts only protocol questions), market_id/terms_hash are unique.
 'mw-ft':['8345b86559aedea7eedadc9a19d9d00a22afe899f8e4fb5d93516bca5a6f3dc5','5173789a8204e0fa66b0224927b3feadb8e3ca8b9f92718055f993cb412c0971','a9a48f5cb6e7ad19c5942fae4f69cff5bf5c9de178b41135fb16affa8750190a'],
 // operator 2026-10-14 round 2: MODEL lead market; question_key is ng-h2's too, market_id/terms_hash unique (birth_ref = the levelling 38′ goal).
 'lead-ft':['8345b86559aedea7eedadc9a19d9d00a22afe899f8e4fb5d93516bca5a6f3dc5','2205da98e1b4889764c883d94cd1e23ff27d53ed33479554e5a9c3ef6bfdcb60','c03e1a4b1f74aa8ebe62d816d289b7cf065b7fe64c6d41862a5faccae8fa11b0'],
} as const;

// Operator 2026-10-25: first goal at 12′ (was 28′); first-half protocol markets are born at stop 14 (12′ post).
describe('protocol script', () => {
 it('derives exactly the canonical four markets and all transitions', () => {
  const p = deriveProtocolPlan(FP039_MATCH);
  // operator 2026-10-14: main match-winner market for the demo
  // operator 2026-10-14 round 2: lead-ft (MODEL extension) is born at the levelling 38′ goal.
  expect(p.markets.map(m=>m.key)).toEqual(['mw-ft','eq-arg-h1','ng-h1','lead-ft','eq-eng-h2','ng-h2']);
  for (const m of p.markets.filter(m=>m.template!=='match_winner'&&m.template!=='take_lead')) {
   const h1=m.question.period===1, ng=m.template==='next_goal';
   expect(m.question).toEqual({version:1,side:ng?0:h1?2:1,period:h1?1:2,predicate:ng?1:0,cutoff:0});
   expect([m.k,m.actionId,m.openingSeq,m.openingClockMs,m.birthScore,m.birthStop,m.followRank]).toEqual([ng?3:2,h1?12:68,h1?2:6,h1?720000:4080000,h1?[1,0]:[1,2],h1?14:73,ng?1:0]);
   // operator 2026-10-14 round 2: MODEL product decision — early settlement on the deciding goal (38′ post = stop 41;
   // the VAR-reviewed 88′ goal when the review confirms at 89′ post = stop 96); the keeper settles at period end (follow-up P4).
   expect(m.transitions).toEqual(h1?[
    {stop:14,op:'create_then_pause',reason:null,epoch:0,lifecycleSeq:1},{stop:14,op:'resume',reason:null,epoch:1,lifecycleSeq:2},
    {stop:41,op:'pause',reason:'answer_known',epoch:1,lifecycleSeq:3},{stop:41,op:'resolve',reason:null,epoch:1,lifecycleSeq:4},
   ]:[{stop:73,op:'create_then_pause',reason:null,epoch:0,lifecycleSeq:1},{stop:73,op:'resume',reason:null,epoch:1,lifecycleSeq:2},
    {stop:94,op:'pause',reason:'var_review',epoch:1,lifecycleSeq:3},{stop:96,op:'resolve',reason:null,epoch:1,lifecycleSeq:4}]);
   expect(m.answer).toEqual({stop:h1?41:96,index:h1&&ng?1:0,referenceSeq:h1?3:7});
   expect(m.settle).toEqual({stop:h1?41:96,kind:'resolve',index:h1&&ng?1:0});expect(m.settleMinute).toBe(h1?38:89);
   expect(m.openRanges).toEqual([h1?[14,40]:[73,93]]);
  }
  expect(p.nonBirths).toEqual([{stop:41,question:'next_goal(1)',reason:'duplicate_question'},{stop:96,question:'next_goal(2)',reason:'duplicate_question'}]);
 });
 // operator 2026-10-14 round 2: MODEL "Who takes the lead? · before FT"
 it('births lead-ft at the levelling 38′ goal, keeps it open through half-time and settles it at the 68′ Argentina goal', async () => {
  const p = deriveProtocolPlan(FP039_MATCH), m = p.markets.find(m=>m.key===LEAD_KEY)!;
  expect([m.template,m.question,m.k,m.outcomeOrder,m.actionId,m.openingSeq,m.openingClockMs,m.birthScore,m.birthStop,m.followRank]).toEqual(['take_lead',{version:1,side:0,period:2,predicate:1,cutoff:0},3,[0,1,2],38,3,2280000,[1,1],41,0]);
  expect(m.transitions).toEqual([{stop:41,op:'create_then_pause',reason:null,epoch:0,lifecycleSeq:1},{stop:41,op:'resume',reason:null,epoch:1,lifecycleSeq:2},{stop:73,op:'pause',reason:'answer_known',epoch:1,lifecycleSeq:3},{stop:73,op:'resolve',reason:null,epoch:1,lifecycleSeq:4}]);
  expect([m.answer,m.settle,m.openRanges,m.settleMinute]).toEqual([{stop:73,index:1,referenceSeq:6},{stop:73,kind:'resolve',index:1},[[41,72]],68]);
  expect(isLeadKey('lead-ft')).toBe(true);expect(isLeadKey('ng-h2')).toBe(false);
  // No lead market at the VAR-confirmed 2-2 (only 1 minute remains) and none without the kickoff opt-in.
  expect(p.markets.filter(x=>x.template==='take_lead').map(x=>x.key)).toEqual(['lead-ft']);
  expect(deriveProtocolPlan(change([{kind:'kickoff',minute:0},...FP039_MATCH.events.slice(1)])).markets.some(x=>x.template==='take_lead')).toBe(false);
  // Unanswered lead market answers Nobody at FT (period end).
  const nobody=deriveProtocolPlan(change([{kind:'kickoff',minute:0,actionId:0},{kind:'goal',minute:10,side:1,actionId:10,review:null},{kind:'goal',minute:20,side:2,actionId:20,review:null},{kind:'half_time',minute:45},{kind:'second_half',minute:46},{kind:'full_time',minute:90}]));
  const lead=nobody.markets.find(x=>x.key===LEAD_KEY)!;expect(lead.answer?.index).toBe(2);expect(lead.settleMinute).toBe(90);expect(lead.openRanges).toHaveLength(1);
 });
 it('labels lead-ft as "Who takes the lead? · before FT" with a Nobody outcome', async () => {
  const p = deriveProtocolPlan(FP039_MATCH), m = p.markets.find(m=>m.key===LEAD_KEY)!;
  const row=await nativeTermsRow(m,FP039_MATCH),verified=await verifyNativeTerms(row,{mode:'direct'}),display=marketDisplay(row,verified);
  expect([display.question,display.outcomes.map(o=>o.label)]).toEqual(['Who takes the lead? · before FT',['England','Argentina','Nobody']]);
  const ng2=p.markets.find(x=>x.key==='ng-h2')!,ngRow=await nativeTermsRow(ng2,FP039_MATCH);expect(marketDisplay(ngRow,await verifyNativeTerms(ngRow,{mode:'direct'})).question).toBe('Who scores next? · 2nd half');
 });
 // operator 2026-10-14: main match-winner market for the demo
 it('plans the MODEL whole-match winner from the kickoff action and leaves protocol plans unchanged', () => {
  const p = deriveProtocolPlan(FP039_MATCH), m = p.markets[0]!;
  expect([m.key,m.template,m.question,m.k,m.outcomeOrder,m.actionId,m.openingSeq,m.openingClockMs,m.birthScore,m.birthStop,m.followRank]).toEqual(['mw-ft','match_winner',{version:1,side:0,period:2,predicate:1,cutoff:0},3,[0,1,2],0,0,0,[0,0],0,0]);
  expect(m.transitions).toEqual([{stop:0,op:'create_then_pause',reason:null,epoch:0,lifecycleSeq:1},{stop:0,op:'resume',reason:null,epoch:1,lifecycleSeq:2},{stop:94,op:'pause',reason:'var_review',epoch:1,lifecycleSeq:3},{stop:96,op:'resume',reason:null,epoch:2,lifecycleSeq:4},{stop:98,op:'pause',reason:'answer_known',epoch:2,lifecycleSeq:5},{stop:98,op:'resolve',reason:null,epoch:2,lifecycleSeq:6}]);
  expect([m.answer,m.settle,m.openRanges,m.settleMinute]).toEqual([{stop:98,index:2,referenceSeq:9},{stop:98,kind:'resolve',index:2},[[0,93],[96,97]],90]);
  const protocolOnly = deriveProtocolPlan(change([{kind:'kickoff',minute:0},...FP039_MATCH.events.slice(1)]));
  // operator 2026-10-14 round 2: protocol plans are unchanged by both MODEL extensions (mw-ft, lead-ft).
  expect(protocolOnly.markets).toEqual(p.markets.filter(x=>x.template!=='match_winner'&&x.template!=='take_lead'));expect(protocolOnly.nonBirths).toEqual(p.nonBirths);expect(protocolOnly.matchStates).toEqual(p.matchStates);
  expect(()=>validateScript(change([{kind:'kickoff',minute:0,actionId:12},...FP039_MATCH.events.slice(1)]))).toThrow(ScriptError);
  expect(()=>validateScript(change([{kind:'kickoff',minute:0,actionId:-1},...FP039_MATCH.events.slice(1)]))).toThrow(ScriptError);
 });
 it('pins authoritative coordinator protocol sources', () => {
  const root=resolve(import.meta.dirname,'../../..');
  for (const [path,hash] of [['crates/market-client/src/templates.rs','a63ce556f746d921f98ee5e15910439e450d976dbd089bf879b1cda04d5680ef'],['crates/keeper/src/reducer.rs','233632f5c4e33ad42be8ac105d36ad596ca0ef5fbea987bcc4c45588e8d61b5e']]) {
   const bytes=readFileSync(root+'/'+path);expect(createHash('sha256').update(bytes).digest('hex')).toBe(hash);
   expect(createHash('sha256').update(Buffer.concat([bytes,Buffer.from('x')])).digest('hex')).not.toBe(hash);
  }
 });
 it.each(Object.entries(identities))('accepts native immutable terms for %s and rejects tampering', async(key,ids) => {
  const p=deriveProtocolPlan(FP039_MATCH), m=p.markets.find(m=>m.key===key)!;
  const row=await nativeTermsRow(m,FP039_MATCH);
  expect([row.question_key,row.terms_hash,row.market_id]).toEqual(ids);
  expect(row.original_terms.canonical_hex).toHaveLength(186);
  await expect(verifyNativeTerms(row,{mode:'direct'})).resolves.toHaveProperty('marketId',row.market_id);
  await expect(verifyNativeTerms({...row,original_terms:{...row.original_terms,opening_seq:'99'}},{mode:'direct'})).rejects.toThrow();
  expect(Object.isFrozen(row.original_terms.question)).toBe(true);
 });
 it('matches exact ng-h1 canonical bytes and public period-2 question key', async()=>{
  const p=deriveProtocolPlan(FP039_MATCH), rows=await Promise.all(p.markets.map(m=>nativeTermsRow(m,FP039_MATCH)));
  // mw-ft deliberately shares ng-h2's question_key; market ids and terms hashes stay unique.
  // operator 2026-10-14 round 2: lead-ft also shares ng-h2's question_key; 6 unique market ids and terms hashes.
  expect(new Set(rows.map(r=>r.question_key)).size).toBe(4);expect(new Set(rows.map(r=>r.market_id)).size).toBe(6);expect(new Set(rows.map(r=>r.terms_hash)).size).toBe(6);
  const ng=rows[p.markets.findIndex(m=>m.key==='ng-h1')];
  expect(ng.original_terms.canonical_hex).toBe('01000100010007000000000000008002000100010000010100030001020c00000000000000000000000000000000000000000000000000000000000000020000000000000080fc0a00000000000c000000000000000100000000000000');
  const pub=JSON.parse(readFileSync(resolve(import.meta.dirname,'../e2e/fixtures/fp020-public.json'),'utf8'));
  expect(rows[p.markets.findIndex(m=>m.key==='ng-h2')].question_key).toBe(pub.markets[1].question_key);
 });
 it('builds 99 frozen ordered stops and exact match facts at all transitions',()=>{
  const p=deriveProtocolPlan(FP039_MATCH), s=p.stops;
  expect(s).toHaveLength(99);
  for(const [m,sub,i] of [[0,'pre',0],[0,'post',1],[12,'pre',13],[12,'post',14],[28,null,30],[30,null,32],[38,'pre',40],[38,'post',41],[45,'post',49],[46,null,50],[68,'post',73],[72,null,77],[88,'pre',93],[88,'post',94],[89,'pre',95],[89,'post',96],[90,'pre',97],[90,'post',98]] as const)expect(stopIndex(s,m,sub??undefined)).toBe(i);
  expect(stopIndex(s,28)).toBe(30);expect(stopIndex(s,30,'pre')).toBe(32);
  s.forEach((v,i)=>{expect(v.index).toBe(i);expect(v.clockMs).toBe(v.minute*60000);expect(Object.isFrozen(v)).toBe(true);});
  const indexes=[0,1,14,41,49,50,73,94,96,98];
  expect(indexes.map(i=>p.matchStates[i].revisionSeq)).toEqual([0,1,2,3,4,5,6,7,8,9]);
  expect(indexes.map(i=>p.matchStates[i].score)).toEqual([[0,0],[0,0],[1,0],[1,1],[1,1],[1,1],[1,2],[1,2],[2,2],[2,2]]);
  expect(p.matchStates[94]).toMatchObject({varActive:true,healthy:false,pendingGoal:{side:1,minute:88}});
  expect(p.matchStates[95].varActive).toBe(true);expect(p.matchStates[96].healthy).toBe(true);
  for(const stop of s)expect(p.matchStates[stop.index].period).toBe(stop.index===0?'pre_match':stop.index<49?'first_half':stop.index===49?'half_time':stop.index<98?'second_half':'full_time');
 });
 it('synthetic non-equalizing VAR resumes only the equalizer with epoch 2',()=>{
  const script=change([{kind:'kickoff',minute:0},{kind:'goal',minute:10,side:1,actionId:10,review:null},{kind:'goal',minute:20,side:1,actionId:20,review:{until:21}},{kind:'half_time',minute:45},{kind:'second_half',minute:46},{kind:'full_time',minute:90}]);
  const p=deriveProtocolPlan(script), eq=p.markets.find(m=>m.template==='equalizer')!, ng=p.markets.find(m=>m.template==='next_goal')!, resume=stopIndex(p.stops,21);
  expect(eq.transitions.find(t=>t.stop===resume)).toMatchObject({op:'resume',epoch:2,lifecycleSeq:4});
  // operator 2026-10-14 round 2: the confirmed goal answers next-goal, which now settles immediately at the confirmation.
  expect(ng.transitions.find(t=>t.stop===resume)).toMatchObject({op:'resolve',epoch:1,lifecycleSeq:4});expect(ng.settle?.stop).toBe(resume);
  expect(eq.transitions.slice(-2).map(t=>[t.op,t.lifecycleSeq])).toEqual([['pause',5],['resolve',6]]);
  expect(p.nonBirths.filter(n=>n.stop===resume).map(n=>n.question)).toEqual(['next_goal(1)','equalizer(2,1)']);
 });
 it('lone goal resolves No goal and No at validated half-time',()=>{
  const p=deriveProtocolPlan(loneGoal);expect(p.stops).toHaveLength(95);
  for(const m of p.markets)expect(m.answer).toEqual({stop:48,index:m.template==='next_goal'?2:1,referenceSeq:3});
 });
 const badScripts: readonly [string,MatchScript][] = [
  ['no kickoff',change(FP039_MATCH.events.slice(1))],['not monotone',change([...FP039_MATCH.events.slice(0,2),FP039_MATCH.events[1],...FP039_MATCH.events.slice(2)])],
  ...[45,46,50.5].map(minute=>[String(minute),change(FP039_MATCH.events.map((e,i)=>i===1?{...e,minute}:e) as MatchEvent[])] as [string,MatchScript]),
  ['side 3',change(FP039_MATCH.events.map((e,i)=>i===1?{...e,side:3}:e) as MatchEvent[])],
  ...[12,38,91].map(until=>['bad review '+until,change(FP039_MATCH.events.map((e,i)=>i===1?{...e,review:{until}}:e) as MatchEvent[])] as [string,MatchScript]),
  ...[-1,1.5,Number.MAX_SAFE_INTEGER+1,38].map(actionId=>['bad id '+actionId,change(FP039_MATCH.events.map((e,i)=>i===1?{...e,actionId}:e) as MatchEvent[])] as [string,MatchScript]),
  ['no fulltime',change(FP039_MATCH.events.slice(0,-1))],['no halftime',change(FP039_MATCH.events.filter(e=>e.kind!=='half_time'))],['no second half',change(FP039_MATCH.events.filter(e=>e.kind!=='second_half'))],
 ];
 it.each(badScripts)('rejects malformed script: %s',(_label,script)=>{expect(()=>validateScript(script)).toThrow(ScriptError);});
 it.each([-1,91,28.5,NaN,Number.MAX_SAFE_INTEGER])('rejects bad stop minute %s',m=>expect(()=>stopIndex(buildStops(FP039_MATCH),m)).toThrow());
});
