/** Public, illustrative display control. It neither constructs nor verifies native terms. */
import type {NativeTermsInput} from '@flashpoint/client';
import {followTarget, positionRank, type MatchMoment, type MatchTimeControl, type ScriptMarket, type TimeAt, type TimeSnapshot} from '../../src/markets/time-control';
import {eventMinutes, momentStops, normalizePosition, seekTo, stepStop} from '../../src/markets/scrub-model';
export const ILLUSTRATIVE_NAMES=['Team A','Team B'] as const;
const at=(minute:number):TimeAt=>Object.freeze({minute,sub:'post'});
const market=(index:number,kind:ScriptMarket['kind'],period:1|2,question:string):ScriptMarket=>Object.freeze({marketId:String(index).repeat(64),kind,period,birth:at(period===1?28:68),end:at(period===1?45:90),followRank:kind==='equalizer'?0:1,question,terms:{market_id:String(index).repeat(64)} as NativeTermsInput});
export const ILLUSTRATIVE_MARKETS:readonly ScriptMarket[]=Object.freeze([
 market(1,'equalizer',1,'Will Team B equalize before half-time?'),market(2,'next_goal',1,'Next goal before half-time'),
 market(3,'equalizer',2,'Will Team A equalize before full-time?'),market(4,'next_goal',2,'Next goal in the second half'),
]);
const birth=(m:ScriptMarket):MatchMoment=>({id:'birth-'+m.marketId,kind:'birth',at:m.birth,marketId:m.marketId,family:m.kind,period:m.period,followRank:m.followRank,question:m.question});
export const ILLUSTRATIVE_MOMENTS:readonly MatchMoment[]=Object.freeze([
 {id:'ko',kind:'kickoff',at:at(0)},
 {id:'g28',kind:'goal',at:at(28),side:1,score:[1,0],valid:true,review:null},
 birth(ILLUSTRATIVE_MARKETS[0]!),birth(ILLUSTRATIVE_MARKETS[1]!),
 {id:'g38',kind:'goal',at:at(38),side:2,score:[1,1],valid:true,review:null},
 ...ILLUSTRATIVE_MARKETS.slice(0,2).map(m=>({id:'pause-'+m.marketId,kind:'pause' as const,at:at(38),marketId:m.marketId,reason:'answer_known' as const})),
 {id:'ht',kind:'half_time',at:at(45)},
 ...ILLUSTRATIVE_MARKETS.slice(0,2).map(m=>({id:'settle-'+m.marketId,kind:'settle' as const,at:at(45),marketId:m.marketId})),
 {id:'g68',kind:'goal',at:at(68),side:2,score:[1,2],valid:true,review:null},
 birth(ILLUSTRATIVE_MARKETS[2]!),birth(ILLUSTRATIVE_MARKETS[3]!),
 {id:'g88',kind:'goal',at:at(88),side:1,score:[2,2],valid:true,review:{until:at(89)}},
 {id:'var88',kind:'var',at:at(88),until:at(89),goalId:'g88'},
 ...ILLUSTRATIVE_MARKETS.slice(2).map(m=>({id:'pause-'+m.marketId,kind:'pause' as const,at:at(88),marketId:m.marketId,reason:'var_review' as const})),
 {id:'ft',kind:'full_time',at:at(90)},
 ...ILLUSTRATIVE_MARKETS.slice(2).map(m=>({id:'settle-'+m.marketId,kind:'settle' as const,at:at(90),marketId:m.marketId})),
]);
type Initial=Partial<Pick<TimeSnapshot,'minute'|'sub'|'selectedMarketId'|'playing'|'speed'|'follow'|'held'>>&{moments?:readonly MatchMoment[]};
export function createIllustrativeTimeControl(initial:Initial={}):MatchTimeControl&{set:(patch:Partial<TimeSnapshot>)=>void}{
 const moments=initial.moments??ILLUSTRATIVE_MOMENTS,events=eventMinutes(moments),listeners=new Set<()=>void>();
 const facts=(p:TimeAt)=>{
  const rank=positionRank(p),goal=[...moments].reverse().find(m=>m.kind==='goal'&&m.valid&&positionRank(m.at)<=rank);
  const score=goal?.kind==='goal'?goal.score:[0,0] as const;
  const period=rank<2?'pre_match':rank<137?'first_half':p.minute===45?'half_time':rank<272?'second_half':'full_time';
  return {period,score,varActive:moments.some(m=>m.kind==='var'&&positionRank(m.at)<=rank&&rank<positionRank(m.until))} as const;
 };
 const start=normalizePosition(initial.minute??30,initial.sub??null,events)!;
 let snapshot:TimeSnapshot={...start,committed:start,...facts(start),dragging:false,playing:false,speed:1,follow:true,held:false,selectedMarketId:null,projectionSeq:'100',...initial};
 snapshot={...snapshot,...start};let entries={revision:0,entries:[] as const};
 const emit=()=>listeners.forEach(f=>f());
 const set=(patch:Partial<TimeSnapshot>)=>{const p=normalizePosition(patch.minute??snapshot.minute,patch.sub===undefined?snapshot.sub:patch.sub,events)!;snapshot={...snapshot,...p,...facts(p),...patch};emit();};
 const control:MatchTimeControl&{set:(patch:Partial<TimeSnapshot>)=>void}={
  subscribe:listener=>{listeners.add(listener);return ()=>listeners.delete(listener);},getSnapshot:()=>snapshot,getMoments:()=>moments,getEntries:()=>entries,
  markets:ILLUSTRATIVE_MARKETS,kickoffUnix:0n,evidence:{label:'ILLUSTRATIVE MODEL · scripted match',currency:'TEST USDC',wallet:'Illustrative wallet: no funds move'},set,
  seek:(minute,options)=>{if(snapshot.held||!Number.isFinite(minute)||(options.phase!=='drag'&&options.phase!=='commit'))return;const p=normalizePosition(minute,options.sub??null,events)!;const committed=options.phase==='commit';
   const selectedMarketId=committed?followTarget({markets:ILLUSTRATIVE_MARKETS,from:snapshot.committed,to:p,selectedId:snapshot.selectedMarketId,follow:snapshot.follow}):snapshot.selectedMarketId;
   snapshot={...snapshot,...p,...facts(p),playing:false,dragging:!committed,selectedMarketId,committed:committed?p:snapshot.committed};emit();},
  stepMoment:direction=>{if(snapshot.held)return;const stop=stepStop(momentStops(moments),snapshot.committed,direction);if(stop)seekTo(control,stop.at,'commit');},
  play:()=>{if(snapshot.held)return;if(positionRank(snapshot)===272)control.seek(0,{phase:'commit',sub:'pre'});set({playing:true});},pause:()=>{if(snapshot.playing)set({playing:false});},
  setSpeed:speed=>set({speed}),setFollow:follow=>{if(!snapshot.held)set({follow});},
  selectMarket:id=>{const market=ILLUSTRATIVE_MARKETS.find(m=>m.marketId===id);if(snapshot.held||!market||positionRank(market.birth)>positionRank(snapshot.committed))return false;if(snapshot.selectedMarketId!==id)set({selectedMarketId:id});return true;},
  resetEntries:()=>{if(!snapshot.held){entries={revision:entries.revision+1,entries:[]};emit();}},setHold:held=>set({held,...(held?{playing:false}:{})}),
 };
 return control;
}
