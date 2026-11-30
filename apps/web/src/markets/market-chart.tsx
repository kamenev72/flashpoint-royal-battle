import {Fragment,memo,useCallback,useEffect,useId,useLayoutEffect,useMemo,useRef,useState,type KeyboardEvent,type PointerEvent,type ReactNode} from 'react';
import type {AnalyticsHistoryRow,AnalyticsPositionRow} from '@flashpoint/client';
import type {MarketAnalyticsCollection} from '../api/market-queries';
import {formatUsd,formatUsdExact2} from '../display/format';
import {formatTokensExactQ64,formatTokensQ64} from '../display/tokens';
import {defaultChartSettings,type ChartSettings} from './market-tools';
import {outcomeRole,outcomeDash} from './market-model';
import {cents,fixed} from '../purchases/your-position';
import type {MatchMoment,TimeSub} from './time-control';
import {ChartReplayMotion,type ReplayTrace} from './chart-replay-motion';
import {groupDigits,scientific,priceScale} from './chart-price-scale';
export {priceScale} from './chart-price-scale';
export type {PriceScale} from './chart-price-scale';
const Q64=1n<<64n,MAX_POINTS=1000;
type Outcome=Readonly<{index:number;label:string}>;
type Point=Readonly<{row:AnalyticsHistoryRow;price:bigint|null;x:bigint;sequence:number}>;
type Series=Readonly<{outcome:Outcome;segments:readonly (readonly Point[])[]}>;
type ChartModel=Readonly<{status:'available';xBasis:'UTC'|'causal sequence';series:readonly Series[];points:readonly Point[];allPoints:readonly Point[];total:number;minX:bigint;maxX:bigint;maxY:bigint}>|Readonly<{status:'unavailable';reason:string}>;
export function causalKey(row:Pick<AnalyticsHistoryRow,'causal_id'>):string {const id=row.causal_id;return [id.slot,id.block_ordinal,id.outer_index,id.inner_ordinal].join(':');}
/** Projection admission stays in the SDK/query owner; these checks bind display identity. */
export function buildChart(history:MarketAnalyticsCollection|null,outcomes:readonly Outcome[],marketId:string,termsHash:string,settings:ChartSettings=defaultChartSettings(outcomes.map(item=>item.index))):ChartModel {
 if(!history||history.page.view!=='history'||history.page.commitment!=='finalized'||history.page.binding.market_id!==marketId||history.page.binding.terms_hash!==termsHash||history.rows.length>10000)return {status:'unavailable',reason:'Verified price history is unavailable.'};
 const ids=outcomes.map(item=>String(item.index));
 if(JSON.stringify(history.page.binding.outcome_ids)!==JSON.stringify(ids)||history.rows.some(row=>row.kind!=='history'||row.market_id!==marketId||row.terms_hash!==termsHash||!ids.includes(row.outcome_id)))return {status:'unavailable',reason:'Price history identity changed. Refresh the market.'};
 const rows=history.rows as readonly AnalyticsHistoryRow[],identities=rows.map(row=>`${causalKey(row)}:${row.outcome_id}`);
 if(new Set(identities).size!==identities.length)return {status:'unavailable',reason:'Price history contains duplicate events.'};
 const selected=rows.filter(row=>settings.visibleOutcomes.includes(Number(row.outcome_id)));
 const unixLimit=8_640_000_000_000n;
 const utc=selected.length>0&&selected.every((row,index)=>row.block_time!==null&&BigInt(row.block_time)>=-unixLimit&&BigInt(row.block_time)<=unixLimit&&(index===0||BigInt(row.block_time)>=BigInt(selected[index-1]!.block_time!)));
 const sequence=new Map<string,number>();for(const row of rows){const key=causalKey(row);if(!sequence.has(key))sequence.set(key,sequence.size+1);}
 const allPoints=selected.map(row=>({row,price:row.availability==='available'&&row.stored_p_q64!==null?BigInt(row.stored_p_q64):null,x:utc?BigInt(row.block_time!):BigInt(sequence.get(causalKey(row))!),sequence:sequence.get(causalKey(row))!})),points=allPoints.slice(-MAX_POINTS);
 const series:Series[]=outcomes.filter(item=>settings.visibleOutcomes.includes(item.index)).map(outcome=>{const segments:Point[][]=[];let segment:Point[]=[];for(const point of points.filter(point=>point.row.outcome_id===String(outcome.index))){if(point.price===null){if(segment.length)segments.push(segment);segment=[];}else segment.push(point);}if(segment.length)segments.push(segment);return {outcome,segments};});
 const x=points.map(point=>point.x),prices=points.flatMap(point=>point.price===null?[]:[point.price]),maxY=prices.reduce((max,price)=>price>max?price:max,0n)||Q64;
 return {status:'available',xBasis:utc?'UTC':'causal sequence',series,points,allPoints,total:selected.length,minX:x[0]??0n,maxX:x[x.length-1]??0n,maxY};
}
function fixedPrice(price:bigint,digits=6):string {const scale=10n**BigInt(digits),scaled=price*scale/Q64,whole=scaled/scale,tail=(scaled%scale).toString().padStart(digits,'0').replace(/0+$/,'');return groupDigits(whole.toString())+(tail?'.'+tail:'');}
/** Rounded display of a stored price (USDC per share = USDC per 1K tokens, never a probability); exact values stay in Table view. */
export function displayPrice(price:bigint):string {
 const scaled=(price*1000n+Q64/2n)/Q64,whole=(scaled/1000n).toString();
 if(whole.length>9)return scientific(whole);
 if(price>0n&&scaled===0n)return '<0.001';
 return `${groupDigits(whole)}.${(scaled%1000n).toString().padStart(3,'0')}`;
}
const fx=(value:number)=>String(Math.round(value*100)/100);
/** Monotone cubic (Fritsch–Carlson / harmonic-mean tangents) through every point; no overshoot, equal-x pairs join vertically. */
export function monotonePath(points:readonly (readonly [number,number])[]):string {
 const n=points.length;if(n===0)return '';
 let path=`M ${fx(points[0]![0])} ${fx(points[0]![1])}`;if(n===1)return path;
 const slope:number[]=[];for(let k=0;k<n-1;k++){const h=points[k+1]![0]-points[k]![0];slope.push(h>0?(points[k+1]![1]-points[k]![1])/h:Number.NaN);}
 const tangent=points.map((_,k)=>{
  if(k===0)return Number.isFinite(slope[0]!)?slope[0]!:0;
  if(k===n-1)return Number.isFinite(slope[n-2]!)?slope[n-2]!:0;
  const a=slope[k-1]!,b=slope[k]!;return !Number.isFinite(a)||!Number.isFinite(b)||a*b<=0?0:2/(1/a+1/b);
 });
 for(let k=0;k<n-1;k++){
  const [x0,y0]=points[k]!,[x1,y1]=points[k+1]!,h=x1-x0;
  if(!(h>0)||n===2){path+=` L ${fx(x1)} ${fx(y1)}`;continue;}
  path+=` C ${fx(x0+h/3)} ${fx(y0+tangent[k]!*h/3)} ${fx(x1-h/3)} ${fx(y1-tangent[k+1]!*h/3)} ${fx(x1)} ${fx(y1)}`;
 }
 return path;
}
export function stepPath(points:readonly (readonly [number,number])[]):string {return points.map(([x,y],index)=>index===0?`M ${fx(x)} ${fx(y)}`:`H ${fx(x)} V ${fx(y)}`).join(' ');}
function coordinate(value:bigint,min:bigint,max:bigint,length:number):number {if(max===min)return length/2;return Number((value-min)*1_000_000n/(max-min))*length/1_000_000;}
function entryPrice(gross:string,shares:string):bigint|null {const q=BigInt(shares);return q>0n?BigInt(gross)*Q64*Q64/(1_000_000n*q):null;}
function sameFence(left:MarketAnalyticsCollection,right:MarketAnalyticsCollection):boolean {return left.page.snapshot_id===right.page.snapshot_id&&left.page.expires_at===right.page.expires_at&&left.page.as_of===right.page.as_of&&left.page.as_of_unix===right.page.as_of_unix&&left.page.commitment===right.page.commitment&&left.page.commitment==='finalized'&&JSON.stringify(left.page.binding)===JSON.stringify(right.page.binding)&&JSON.stringify(left.page.coverage)===JSON.stringify(right.page.coverage);}
const seriesDash=outcomeDash;
function OutcomeMarker({role,x,y,size=8,path=false}:{role:string;x:number;y:number;size?:number;path?:boolean}) {
 const r=size/2;
 // Replay singleton paths draw the same real price marker, without extending history.
 if(path&&(role==='b'||role==='no'))return <path data-marker="square" d={`M ${x-r+1} ${y-r} H ${x+r-1} A 1 1 0 0 1 ${x+r} ${y-r+1} V ${y+r-1} A 1 1 0 0 1 ${x+r-1} ${y+r} H ${x-r+1} A 1 1 0 0 1 ${x-r} ${y+r-1} V ${y-r+1} A 1 1 0 0 1 ${x-r+1} ${y-r} Z`} fill="currentColor"/>;
 if(role==='b'||role==='no')return <rect data-marker="square" x={x-r} y={y-r} width={size} height={size} rx="1" fill="currentColor"/>;
 if(role==='c')return <path data-marker="triangle" d={`M ${x} ${y-r*1.15} L ${x+r*1.1} ${y+r*.85} L ${x-r*1.1} ${y+r*.85} Z`} fill="currentColor"/>;
 if(role==='d')return <path data-marker="diamond" d={`M ${x} ${y-r*1.15} L ${x+r*1.15} ${y} L ${x} ${y+r*1.15} L ${x-r*1.15} ${y} Z`} fill="currentColor"/>;
 return path?<path data-marker="circle" d={`M ${x-r} ${y} A ${r} ${r} 0 1 0 ${x+r} ${y} A ${r} ${r} 0 1 0 ${x-r} ${y} Z`} fill="currentColor"/>:<circle data-marker="circle" cx={x} cy={y} r={r} fill="currentColor"/>;
}
const pad2=(value:number)=>String(value).padStart(2,'0');
function clock(seconds:bigint,withSeconds:boolean):string {const date=new Date(Number(seconds)*1000);return `${pad2(date.getUTCHours())}:${pad2(date.getUTCMinutes())}${withSeconds?':'+pad2(date.getUTCSeconds()):''}`;}
/** DS3.4 Price jump tier for one series head over a 4 s window: rises only, BigInt basis points (0.5% / 1.5% / 3%). */
export type JumpTier=0|1|2|3;
export function jumpTier(before:bigint|undefined,after:bigint):JumpTier {
 if(before===undefined||before<=0n||after<=before)return 0;
 const bp=(after-before)*10_000n/before;
 return bp>=300n?3:bp>=150n?2:bp>=50n?1:0;
}
const FX_WINDOW_MS=4000,JUMP_VISIBLE_MS=1600,ENTRY_POP_MS=700;
const SPARKS=Array.from({length:8},(_,k)=>{const angle=(-150+k*17)*Math.PI/180,radius=26+(k*13)%22;return {x:`${Math.round(Math.cos(angle)*radius)}px`,y:`${Math.round(Math.sin(angle)*radius)}px`,t:`${(k%3)*40}ms`};});
/** Verified series heads (last point of each outcome); a trailing gap has no head. */
function seriesHeads(history:MarketAnalyticsCollection|null,outcomes:readonly Outcome[],marketId:string,termsHash:string):Map<number,bigint>|null {
 const all=buildChart(history,outcomes,marketId,termsHash,defaultChartSettings(outcomes.map(item=>item.index)));if(all.status!=='available')return null;
 const heads=new Map<number,bigint>();for(const outcome of outcomes){const last=all.allPoints.filter(point=>point.row.outcome_id===String(outcome.index)).at(-1);if(last?.price!=null)heads.set(outcome.index,last.price);}
 return heads;
}
/** Verified wallet entries in this snapshot (all outcomes, independent of display settings). */
function walletEntryKeys(history:MarketAnalyticsCollection|null,outcomes:readonly Outcome[],marketId:string,termsHash:string,wallet:string|null):string[]|null {
 const all=buildChart(history,outcomes,marketId,termsHash,defaultChartSettings(outcomes.map(item=>item.index)));if(all.status!=='available')return null;
 return wallet?all.allPoints.filter(point=>point.row.event_kind==='Bought'&&point.row.authority===wallet&&point.row.availability==='available'&&point.row.gross_micro!==null&&point.row.shares_q64!==null&&BigInt(point.row.shares_q64)>0n).map(point=>`${causalKey(point.row)}:${point.row.outcome_id}`):[];
}
/** Match clock history is synthetic evidence; cutoff gates every DOM value. */
export type MatchAxis=Readonly<{evidence:'model'|'verified';kickoffUnix:bigint;fromMinute:number;toMinute:number;cutoffSecond:number;closedSecond?:number}>;
export const MATCH_AXIS_MAX_MINUTE=130;
export function matchCutoffSecond(minute:number,sub:TimeSub):number {
 if(!Number.isSafeInteger(minute)||minute<0||minute>MATCH_AXIS_MAX_MINUTE||(sub!=='pre'&&sub!=='post'&&sub!==null))return NaN;
 const second=minute*60-(sub==='pre'?1:0);return second>=0?second:NaN;
}
export const playheadMinute=(second:number)=>Math.ceil(second/60);
export const pointMinute=(kickoff:bigint,x:bigint)=>Number((x-kickoff)/60n);
export const minuteText=(minute:number)=>`${minute}′`;
export type MatchWindow=Readonly<{status:'ready';minX:bigint;maxX:bigint;from:number;to:number}>|Readonly<{status:'invalid';reason:string}>;
export function matchWindow(chart:ChartModel,axis:MatchAxis):MatchWindow {
 const {kickoffUnix:k,fromMinute:from,toMinute:to}=axis;
 if(typeof k!=='bigint'||!Number.isSafeInteger(from)||!Number.isSafeInteger(to)||from<0||from>=to||to>MATCH_AXIS_MAX_MINUTE)return {status:'invalid',reason:'Replay window is unavailable.'};
 if(chart.status!=='available')return {status:'invalid',reason:'Price history is unavailable.'};
 if(chart.total>MAX_POINTS)return {status:'invalid',reason:'Replay price history is too long to draw.'};
 if(chart.total>0&&chart.xBasis!=='UTC')return {status:'invalid',reason:'Replay price history is out of order.'};
 const minX=k+BigInt(from*60),maxX=k+BigInt(to*60);
 // A kickoff birth is stamped one second before 0′ (MODEL main market); only a window that starts at kickoff gets that one-minute lead-in.
 const lead=from===0?60n:0n;
 if(chart.allPoints.some(point=>point.x<minX-lead||point.x>maxX))return {status:'invalid',reason:'Replay price history is outside this market window.'};
 return {status:'ready',minX,maxX,from,to};
}
export type PriceGap=Readonly<{from:bigint;to:bigint;events:number}>;
/** Spans with no verified price (an `unavailable` history event) in a visible series, from the last priced point before
 *  to the first priced point after (or the unpriced event itself at an edge). The line is broken there and nothing is
 *  interpolated or carried forward; overlapping spans of different outcomes merge. */
export function priceGaps(series:readonly Readonly<{outcome:Outcome}>[],points:readonly Readonly<{row:Pick<AnalyticsHistoryRow,'outcome_id'>;price:bigint|null;x:bigint}>[]):readonly PriceGap[] {
 const spans:{from:bigint;to:bigint;events:number}[]=[];
 for(const item of series){
  let open:{from:bigint;to:bigint;events:number}|null=null,last:bigint|null=null;
  for(const point of points){
   if(point.row.outcome_id!==String(item.outcome.index))continue;
   if(point.price===null){if(open){open.to=point.x;open.events++;}else open={from:last??point.x,to:point.x,events:1};}
   else{if(open){open.to=point.x;spans.push(open);open=null;}last=point.x;}
  }
  if(open)spans.push(open);
 }
 spans.sort((a,b)=>a.from<b.from?-1:a.from>b.from?1:0);
 const merged:{from:bigint;to:bigint;events:number}[]=[];
 for(const span of spans){const prev=merged.at(-1);if(prev&&span.from<=prev.to){if(span.to>prev.to)prev.to=span.to;prev.events+=span.events;}else merged.push({...span});}
 return merged;
}
/** Upper bound includes every event tied at the cutoff second. */
export function pastCount(points:readonly Readonly<{x:bigint}>[],cutoffX:bigint):number {
 let lo=0,hi=points.length;while(lo<hi){const mid=(lo+hi)>>>1;if(points[mid]!.x<=cutoffX)lo=mid+1;else hi=mid;}return lo;
}
function cutChart(chart:Extract<ChartModel,{status:'available'}>,count:number):Extract<ChartModel,{status:'available'}> {
 if(count===chart.allPoints.length)return chart;
 const points=chart.allPoints.slice(0,count),last=points.at(-1)?.x;
 return {...chart,points,allPoints:points,total:count,series:chart.series.map(series=>({...series,segments:last===undefined?[]:series.segments.map(segment=>segment.filter(point=>point.x<=last)).filter(segment=>segment.length>0)}))};
}
export type MatchTick=Readonly<{x:bigint;label:string;anchor:'start'|'middle'|'end';playhead?:true}>;
export function matchTicks(win:Readonly<{minX:bigint;maxX:bigint;from:number;to:number}>,cutoffX:bigint,playhead:number,px:(x:bigint)=>number,labelWidth:(label:string)=>number,plotLeft:number,plotRight:number):MatchTick[] {
 const ticks:MatchTick[]=[{x:win.minX,label:minuteText(win.from),anchor:'start'}],middle=5*Math.round((win.from+win.to)/10);
 if(middle>win.from&&middle<win.to){const x=win.minX+BigInt((middle-win.from)*60),label=minuteText(middle),half=labelWidth(label)/2;if(px(x)-half>=plotLeft+labelWidth(minuteText(win.from))+8&&px(x)+half<=plotRight-labelWidth(minuteText(win.to))-8)ticks.push({x,label,anchor:'middle'});}
 ticks.push({x:win.maxX,label:minuteText(win.to),anchor:'end'});
 if(cutoffX<win.minX||cutoffX>win.maxX)return ticks;
 const head:MatchTick={x:cutoffX,label:minuteText(playhead),anchor:cutoffX===win.minX?'start':cutoffX===win.maxX?'end':'middle',playhead:true};
 const bounds=(tick:MatchTick)=>{const x=px(tick.x),w=labelWidth(tick.label);return tick.anchor==='start'?[x,x+w]:tick.anchor==='end'?[x-w,x]:[x-w/2,x+w/2];};
 const [lo,hi]=bounds(head);return [...ticks.filter(tick=>{const [a,b]=bounds(tick);return b+4<=lo!||a-4>=hi!;}),head].sort((a,b)=>a.x<b.x?-1:a.x>b.x?1:0);
}
const ChartTableRow=memo(function ChartTableRow({point,outcomeLabel,eventLabel,wallet}:{point:Point;outcomeLabel:string|undefined;eventLabel:string;wallet:string|null}) {
 return <tr><td>{eventLabel}</td><td>{outcomeLabel}</td><td>{point.price===null?'Unavailable':fixedPrice(point.price,64)}</td><td>{point.row.authority===wallet&&point.row.gross_micro!==null&&point.row.shares_q64!==null?`${formatUsd(BigInt(point.row.gross_micro))} / ${formatTokensExactQ64(BigInt(point.row.shares_q64))} tokens`:'—'}</td></tr>;
});
/** MODEL replay overlays. Goals carry the second they become known; the chart never draws one past the cutoff. */
export type ChartGoal=Readonly<{second:number;visibleSecond:number;label:string}>;
export type ChartOverlays=Readonly<{goals?:readonly ChartGoal[];
 /** Decided market at the committed minute, with the moment that makes its winner and frozen payout public. */
 settle?:Readonly<{winner:number;payoutPerShareQ64:bigint;visibleSecond:number}>|null}>;
/** Valid goal moments as chart markers; a reviewed goal becomes visible when its review ends. */
export function chartGoals(moments:readonly MatchMoment[]):readonly ChartGoal[] {
 return Object.freeze(moments.flatMap(moment=>{
  if(moment.kind!=='goal'||!moment.valid)return [];
  const known=moment.review?.until??moment.at,second=matchCutoffSecond(moment.at.minute,null),visibleSecond=matchCutoffSecond(known.minute,known.sub);
  return Number.isSafeInteger(second)&&Number.isSafeInteger(visibleSecond)?[Object.freeze({second,visibleSecond:Math.max(second,visibleSecond),label:`${moment.score[0]}-${moment.score[1]} ${minuteText(moment.at.minute)}`})]:[];
 }));
}
/** The selected market's answer-known pause or settlement is the first safe moment for its frozen payout. */
export function chartSettleSecond(moments:readonly MatchMoment[],marketId:string):number|null {
 let first:number|null=null;
 for(const moment of moments){
  if(!('marketId' in moment)||moment.marketId!==marketId||moment.kind!=='settle'&&(moment.kind!=='pause'||moment.reason!=='answer_known'))continue;
  const second=matchCutoffSecond(moment.at.minute,moment.at.sub);
  if(Number.isSafeInteger(second)&&second>=0&&(first===null||second<first))first=second;
 }
 return first;
}
export type MarketChartProps=Readonly<{history:MarketAnalyticsCollection|null;positions?:MarketAnalyticsCollection|null;outcomes:readonly Outcome[];marketId:string;termsHash:string;wallet?:string|null;settings?:ChartSettings;selectedOutcome?:number;tools?:ReactNode;now?:number;archive?:boolean;matchAxis?:MatchAxis;pendingLabel?:string;overlays?:ChartOverlays;replayDuration?:number}>;
export function MarketChart({history,positions,outcomes,marketId,termsHash,wallet=null,settings=defaultChartSettings(outcomes.map(item=>item.index)),selectedOutcome=outcomes[0]?.index,tools=null,now=Date.now(),archive=false,matchAxis,pendingLabel,overlays,replayDuration=0}:MarketChartProps) {
 const firstDrawn=useRef<MarketAnalyticsCollection|null>(null),[drawDone,setDrawDone]=useState(false),uid=useId().replace(/:/g,''),gradientId=`${uid}-fill`,[width,setWidth]=useState(640),[textScale,setTextScale]=useState(1),[entry,setEntry]=useState<AnalyticsHistoryRow|null>(null);
 const identity=`${marketId}:${termsHash}`,timeMode=matchAxis!==undefined;
 const [hoverState,setHover]=useState<Readonly<{identity:string;index:number;x:bigint}>|null>(null),[announce,setAnnounce]=useState<Readonly<{identity:string;x:bigint;text:string}>|null>(null),[plotHeight0,setPlotHeight0]=useState(0);
 const [jump,setJump]=useState<Readonly<{n:number;tiers:ReadonlyMap<number,JumpTier>}>|null>(null),[freshEntries,setFreshEntries]=useState<ReadonlySet<string>>(()=>new Set());
 const motion=useRef<{identity:string;baseline:Map<number,bigint>|null;latest:Map<number,bigint>;lastFire:number;n:number;window:ReturnType<typeof setTimeout>|null;clear:ReturnType<typeof setTimeout>|null;entryIdentity:string;seen:Set<string>|null;pop:ReturnType<typeof setTimeout>|null}>({identity:'',baseline:null,latest:new Map(),lastFire:Number.NEGATIVE_INFINITY,n:0,window:null,clear:null,entryIdentity:'',seen:null,pop:null});
 useEffect(()=>()=>{const state=motion.current;for(const timer of [state.window,state.clear,state.pop])if(timer)clearTimeout(timer);},[]);
 // DS3.4 Price jump: head rises accumulate in a 4 s window, one effect per window; first show and other markets never fire.
 useEffect(()=>{
  const state=motion.current;if(timeMode){state.identity='';state.baseline=null;if(state.window){clearTimeout(state.window);state.window=null;}if(state.clear){clearTimeout(state.clear);state.clear=null;}if(jump!==null)setJump(null);return;}
  const identity=`${marketId}:${termsHash}`,heads=seriesHeads(history,outcomes,marketId,termsHash);if(!heads)return;
  if(state.identity!==identity||state.baseline===null){state.identity=identity;state.baseline=heads;state.latest=heads;if(state.window){clearTimeout(state.window);state.window=null;}setJump(previous=>previous===null?previous:null);return;}
  state.latest=heads;
  if(![...heads].some(([index,price])=>state.baseline!.get(index)!==price)||state.window)return;
  const evaluate=()=>{
   state.window=null;const tiers=new Map<number,JumpTier>();
   for(const [index,price] of state.latest){const tier=jumpTier(state.baseline?.get(index),price);if(tier)tiers.set(index,tier);}
   state.baseline=state.latest;state.lastFire=Date.now();
   if(!tiers.size)return;state.n+=1;setJump({n:state.n,tiers});
   if(state.clear)clearTimeout(state.clear);state.clear=setTimeout(()=>setJump(null),JUMP_VISIBLE_MS);
  };
  const wait=state.lastFire+FX_WINDOW_MS-Date.now();
  if(wait<=0)evaluate();else state.window=setTimeout(evaluate,wait);
 },[history,marketId,termsHash,outcomes,timeMode]);
 // DS3.4 Purchase confirm: only an entry absent from the previous verified snapshot pops; never on first show or a wallet/market switch.
 useLayoutEffect(()=>{
  const state=motion.current,identity=`${marketId}:${termsHash}:${wallet??''}`,keys=walletEntryKeys(history,outcomes,marketId,termsHash,wallet);if(keys===null)return;
  if(state.entryIdentity!==identity||state.seen===null){state.entryIdentity=identity;state.seen=new Set(keys);if(!timeMode||freshEntries.size>0)setFreshEntries(previous=>previous.size?new Set<string>():previous);return;}
  const added=keys.filter(key=>!state.seen!.has(key));for(const key of keys)state.seen.add(key);
  if(!added.length)return;setFreshEntries(new Set(added));
  if(state.pop)clearTimeout(state.pop);state.pop=setTimeout(()=>setFreshEntries(new Set()),ENTRY_POP_MS);
 },[history,wallet,marketId,termsHash,outcomes]);
 // Axis gutters follow the root text size so 200% text never clips tick labels.
 const observePlot=useCallback((node:HTMLDivElement|null)=>{if(!node||typeof ResizeObserver==='undefined')return;const observer=new ResizeObserver(entries=>{const box=entries[0]?.contentRect,measured=box?.width;if(measured&&Number.isFinite(measured))setWidth(Math.max(280,Math.floor(measured)));if(box&&Number.isFinite(box.height))setPlotHeight0(Math.floor(box.height));const root=Number.parseFloat(getComputedStyle(document.documentElement).fontSize);if(Number.isFinite(root)&&root>0)setTextScale(Math.min(3,Math.max(1,root/16)));});observer.observe(node);return()=>observer.disconnect();},[]);
 useEffect(()=>{if(!timeMode||entry!==null)setEntry(null);},[history,wallet]);
 useEffect(()=>{if(!timeMode||hoverState!==null)setHover(null);if(!timeMode||announce!==null)setAnnounce(null);},[history,selectedOutcome,settings.visibleOutcomes.join(',')]);
 const chart=useMemo(()=>buildChart(history,outcomes,marketId,termsHash,settings),[history,outcomes,marketId,termsHash,settings]);
 const win=useMemo(()=>matchAxis?matchWindow(chart,matchAxis):null,[chart,matchAxis?.kickoffUnix,matchAxis?.fromMinute,matchAxis?.toMinute]);
 const second=matchAxis?.cutoffSecond,cutoffOk=typeof second==='number'&&Number.isSafeInteger(second)&&second>=0&&second<=MATCH_AXIS_MAX_MINUTE*60;
 const close=matchAxis?.closedSecond,closed=win?.status==='ready'&&cutoffOk&&typeof close==='number'&&Number.isSafeInteger(close)&&close>=win.from*60&&close<=win.to*60&&close<=second!;
 const shownSecond=closed?close!:second;
 const ready=matchAxis&&win?.status==='ready'&&cutoffOk?{...win,cutoffX:matchAxis.kickoffUnix+BigInt(shownSecond!),playhead:playheadMinute(shownSecond!),lastMinute:closed?playheadMinute(close!):win.to,ended:closed||matchAxis.kickoffUnix+BigInt(second!)>=win.maxX}:null;
 const modelReplay=ready&&matchAxis?.evidence==='model';
 const count=ready&&chart.status==='available'?pastCount(chart.allPoints,ready.cutoffX):null;
 const view=useMemo(()=>chart.status==='available'&&count!==null?cutChart(chart,count):chart,[chart,count]);
 const hover=hoverState?.identity===identity&&(!ready||hoverState.x<=ready.cutoffX)?hoverState.index:null;
 const announceText=announce?.identity===identity&&(!ready||announce.x<=ready.cutoffX)?announce.text:'';
 const shownEntry=entry&&entry.market_id===marketId&&entry.terms_hash===termsHash&&(!ready||(entry.block_time!==null&&BigInt(entry.block_time)<=ready.cutoffX))?entry:null;
 const narrow=width<480,baseHeight=narrow?250:Math.min(390,Math.max(300,Math.round(width*.38)));
 // Draw plays once for the first shown snapshot (resize/hover re-renders keep it); any later snapshot is instant.
 useEffect(()=>{if(timeMode||chart.status!=='available'||chart.points.length===0||firstDrawn.current!==null)return;firstDrawn.current=history;const timer=setTimeout(()=>setDrawDone(true),1400);return()=>clearTimeout(timer);},[history,chart.status,timeMode]);
 if(chart.status==='unavailable'||!history||(timeMode&&!ready)||view.status!=='available'){
  if(timeMode){const text=!history?pendingLabel??'Loading price history…':chart.status==='unavailable'?'Price history is unavailable.':!cutoffOk?'Replay minute is unavailable.':win?.status==='invalid'?win.reason:'Replay window is unavailable.';return <section className="market-chart" aria-label="Curve price history" data-x-basis="match-minute" data-state={history?'unavailable':'pending'}><h2 className="market-chart-title">Curve price · USDC / 1K tokens</h2><div key="top" className="market-chart-top"><div className="market-chart-legend"/>{tools}</div><div key="plot" className="market-chart-plot" ref={observePlot} style={{['--plot-min' as string]:`${baseHeight/16}rem`}}><p className="market-chart-state" role="status">{text}</p></div></section>;}
  return <section className="market-chart" aria-label="Curve price history"><h2 className="market-chart-title">Curve price · USDC / 1K tokens</h2><p className="market-chart-state" role="status">{chart.status==='unavailable'?chart.reason:'Verified price history is unavailable.'}</p></section>;
 }

 const labelOf=(index:number|string)=>outcomes.find(item=>String(item.index)===String(index))?.label;
 const momentLabel=(point:Point)=>ready?minuteText(pointMinute(matchAxis!.kickoffUnix,point.x)):chart.xBasis==='UTC'?`${clock(point.x,true)} UTC`:`Event #${point.sequence}`;
 // The same verified moment, side and basis describe a plotted entry in MODEL and production.
 const entryTip=(point:Point)=>{const row=point.row,price=entryPrice(row.gross_micro!,row.shares_q64!);return `${momentLabel(point)} · ${labelOf(row.outcome_id)} · paid ${timeMode?cents(BigInt(row.gross_micro!)):formatUsdExact2(BigInt(row.gross_micro!))} · ${formatTokensQ64(BigInt(row.shares_q64!))} tokens · ${price===null?'—':displayPrice(price)} / 1K tokens`;};
 // My entries and My avg entry follow the ticket-selected outcome (like the area fill); every entry stays in Table view.
 const entries=settings.entries&&wallet?view.points.filter(point=>point.row.outcome_id===String(selectedOutcome)&&point.row.event_kind==='Bought'&&point.row.authority===wallet&&point.row.availability==='available'&&point.row.gross_micro!==null&&point.row.shares_q64!==null&&BigInt(point.row.shares_q64)>0n):[];
 const selectedEntryIndex=shownEntry?entries.findIndex(point=>causalKey(point.row)===causalKey(shownEntry)&&point.row.outcome_id===shownEntry.outcome_id):-1;
 const selectedEntryKey=selectedEntryIndex>=0?`${causalKey(entries[selectedEntryIndex]!.row)}:${entries[selectedEntryIndex]!.row.outcome_id}`:null;
 const averagePositions=wallet&&settings.average&&history&&positions&&sameFence(history,positions)&&history.page.coverage.complete&&positions.page.coverage.complete?positions.rows.filter((row):row is AnalyticsPositionRow=>row.kind==='position'&&row.wallet===wallet&&row.market_id===marketId&&row.terms_hash===termsHash&&row.availability==='available'):[];
 const productionAverages=averagePositions.flatMap(row=>row.outcomes.flatMap(item=>item.average_entry&&item.availability==='available'&&Number(item.outcome_id)===selectedOutcome&&settings.visibleOutcomes.includes(Number(item.outcome_id))?[{outcome:Number(item.outcome_id),basis:item.average_entry,price:entryPrice(item.average_entry.gross_micro,item.average_entry.shares_q64)}]:[]));
 const fullWallet=wallet?chart.points.filter(point=>point.row.outcome_id===String(selectedOutcome)&&point.row.event_kind==='Bought'&&point.row.authority===wallet&&point.row.availability==='available'&&point.row.gross_micro!==null&&point.row.shares_q64!==null&&BigInt(point.row.shares_q64)>0n):[];
 const pastWallet=ready?fullWallet.filter(point=>point.x<=ready.cutoffX):[];
 // A future own Buy discloses only its event type and minute. Its side, availability and basis cannot select or color a ghost.
 const futureOwn=ready&&settings.entries&&wallet?(history.rows as readonly AnalyticsHistoryRow[]).flatMap(row=>{
  if(row.event_kind!=='Bought'||row.authority!==wallet||row.block_time===null||!/^\d+$/.test(row.block_time))return [];
  const x=BigInt(row.block_time);return x>ready.cutoffX&&x>=ready.minX&&x<=ready.maxX?[{x,key:causalKey(row)}]:[];
 }):[];
 const ghosts=[...new Map(futureOwn.map(point=>[point.key,point])).values()].slice(0,MAX_POINTS);
 const gross=pastWallet.reduce((sum,point)=>sum+BigInt(point.row.gross_micro!),0n),shares=pastWallet.reduce((sum,point)=>sum+BigInt(point.row.shares_q64!),0n);
 const averages=timeMode?(settings.average&&pastWallet.length&&selectedOutcome!==undefined&&settings.visibleOutcomes.includes(selectedOutcome)?[{outcome:selectedOutcome,basis:{gross_micro:gross.toString(),shares_q64:shares.toString()},price:entryPrice(gross.toString(),shares.toString())}]:[]):productionAverages;
 // The committed answer cannot enter either the line or Y domain before its causal moment in a drag preview.
 const settled=overlays?.settle;
 const settle=ready&&settled&&Number.isSafeInteger(settled.visibleSecond)&&settled.visibleSecond>=0&&settled.visibleSecond<=shownSecond!&&averages.length>0&&selectedOutcome!==undefined?{price:settled.winner===selectedOutcome?settled.payoutPerShareQ64:0n}:null;
 const goalMarks=ready&&overlays?.goals?overlays.goals.filter(goal=>goal.visibleSecond<=matchAxis!.cutoffSecond&&goal.second>ready.from*60&&goal.second<=ready.to*60):[];
 const domainPrices=[...(settle?[settle.price]:[]),...(ready?view.points:chart.points).flatMap(point=>point.price===null?[]:[point.price]),...(ready?pastWallet:entries).flatMap(point=>{const price=entryPrice(point.row.gross_micro!,point.row.shares_q64!);return price===null?[]:[price];}),...averages.flatMap(item=>item.price===null?[]:[item.price])];
 const hasPastPrice=!ready||domainPrices.length>0,scale=priceScale(domainPrices.length?domainPrices:[Q64]);
 const tickChars=Math.max(4,...scale.labels.map(label=>label.length)),right=10,freeLeft=width-right-160;
 // Replay X geometry depends on viewport and text scale, never on a future or newly admitted price.
 const replayLeft=Math.max(narrow?78:84,Math.ceil((narrow?7:9)*6.7*textScale)+16);
 const left=ready?Math.min(freeLeft,replayLeft):Math.max(narrow?54:60,Math.ceil(tickChars*6.7*textScale)+16);
 const axisChars=Math.max(3,Math.floor((left-16)/(6.7*textScale)));
 const visualY=(index:number)=>{const label=scale.labels[index]!,exact=scale.exact[index]!;if(!ready||label.length<=axisChars)return label;if(exact.length<=axisChars)return exact;
  const micro=scale.microTicks[index]!;if(micro===0n)return '0';const digits=micro.toString(),compact=`≈${digits[0]}e${digits.length-7}`;return compact.length<=axisChars?compact:'≈…';
 };
 const top=14,bottom=Math.max(30,Math.ceil(11*textScale)+19),height=plotHeight0>=120?plotHeight0:baseHeight,plotWidth=Math.max(160,width-left-right),plotHeight=height-top-bottom,plotBottom=top+plotHeight;
 // "Now" only for a still-valid snapshot whose as-of time is close to the last verified trade; archive keeps its own time.
 const asOf=history.page.as_of_unix!==null&&/^-?\d+$/.test(history.page.as_of_unix)?BigInt(history.page.as_of_unix):null,expiry=/^\d+$/.test(history.page.expires_at)?BigInt(history.page.expires_at):0n,nowSeconds=BigInt(Math.floor(now/1000));
 const nowEdge=!timeMode&&!archive&&chart.xBasis==='UTC'&&chart.points.length>0&&asOf!==null&&expiry>nowSeconds&&asOf>=chart.maxX&&(asOf-chart.maxX<=60n||(asOf-chart.maxX)*4n<=chart.maxX-chart.minX);
 const minX=ready?.minX??chart.minX,maxX=ready?.maxX??(nowEdge?asOf!:chart.maxX),span=maxX-minX;
 const px=(value:bigint)=>left+coordinate(value,minX,maxX,plotWidth),py=(value:bigint)=>top+plotHeight-coordinate(value,scale.lo,scale.hi,plotHeight);
 const tickWidth=(label:string)=>label.length*6.7*textScale;
 // Seconds remain in the accessible point table when the two endpoint labels cannot fit at 200% text.
 const secondTicks=span<180n&&tickWidth(clock(minX,true))+tickWidth(nowEdge?'Now':clock(maxX,true))+12<=plotWidth;
 const timeLabel=(x:bigint)=>chart.xBasis==='UTC'?clock(x,secondTicks):`#${x}`;
 const allXTicks=chart.points.length===0?[]:span===0n?[{x:minX,label:timeLabel(minX),anchor:'middle' as const}]:[{x:minX,label:timeLabel(minX),anchor:'start' as const},{x:minX+span/2n,label:timeLabel(minX+span/2n),anchor:'middle' as const},{x:maxX,label:nowEdge?'Now':timeLabel(maxX),anchor:'end' as const}];
 // Drop the middle tick first, then the start tick if even the two endpoints would collide.
 const productionXTicks=allXTicks.length===3?tickWidth(allXTicks[0]!.label)+tickWidth(allXTicks[2]!.label)+12>plotWidth?[allXTicks[2]!]:tickWidth(allXTicks[0]!.label)+tickWidth(allXTicks[1]!.label)/2+8>plotWidth/2||tickWidth(allXTicks[2]!.label)+tickWidth(allXTicks[1]!.label)/2+8>plotWidth/2?[allXTicks[0]!,allXTicks[2]!]:allXTicks:allXTicks;
 const xTicks:readonly MatchTick[]=ready?matchTicks(ready,ready.cutoffX,ready.playhead,px,tickWidth,left,left+plotWidth):productionXTicks;
 const selectedRole=outcomeRole(selectedOutcome??0,outcomes),selectedSeries=view.series.find(series=>series.outcome.index===selectedOutcome);
 const anchors=(selectedSeries&&selectedSeries.segments.length?selectedSeries.segments.flat():view.points.filter(point=>point.price!==null));
 const active=hover!==null&&hover<anchors.length?anchors[hover]!:null;
 const seriesPoints=(index:number)=>view.points.filter(point=>point.row.outcome_id===String(index));
 const priceAt=(index:number,sequence:number|null)=>{const list=seriesPoints(index);let found:Point|undefined;for(const point of list){if(sequence===null||point.sequence<=sequence)found=point;}return found?.price??null;};
 const visibleSeries=view.series;
 // Real data: gaps stay visible (FP-060 step 4); the MODEL replay keeps its own drawing.
 const gaps=modelReplay?[]:priceGaps(view.series,view.points),gapEvents=gaps.reduce((sum,gap)=>sum+gap.events,0);
 const legend=visibleSeries.map(series=>{const price=priceAt(series.outcome.index,active?.sequence??null);return {series,role:outcomeRole(series.outcome.index,outcomes),price:price===null?'—':timeMode?fixed(price,Q64,3):displayPrice(price),exact:price};});
 // A plotted entry's full 44 px control box, not the tiny "You" ink, owns its plot space.
 const entryRects=entries.map(point=>({x:px(point.x),y:py(entryPrice(point.row.gross_micro!,point.row.shares_q64!)!)}));
 const targetSize=Math.max(44,32*textScale),entryRail=entryRects.some((one,index)=>one.x-targetSize/2<left||one.x+targetSize/2>left+plotWidth||one.y-targetSize<top||entryRects.some((two,other)=>other<index&&Math.abs(one.x-two.x)<targetSize+4&&Math.abs(one.y-two.y)<targetSize+4));
 // Keep the dashed average on the plot. If every label anchor meets an entry, put its readable value in the legend.
 const averageLabels=averages.flatMap(item=>{
  if(item.price===null)return [];
  const label=`Avg ${displayPrice(item.price)}`,labelWidth=label.length*7.2*textScale,priceY=py(item.price),labelY=Math.max(top+10,priceY-8),labelTop=labelY-12*textScale,labelBottom=labelY+3*textScale;
  const candidates=[{x:left+6,anchor:'start' as const,from:left+6,to:left+6+labelWidth},{x:left+plotWidth-6,anchor:'end' as const,from:left+plotWidth-6-labelWidth,to:left+plotWidth-6},{x:left+plotWidth/2,anchor:'middle' as const,from:left+(plotWidth-labelWidth)/2,to:left+(plotWidth+labelWidth)/2}];
  const place=candidates.find(candidate=>candidate.from>=left&&candidate.to<=left+plotWidth&&(entryRail||entryRects.every(entry=>entry.x+targetSize/2+4<=candidate.from||entry.x-targetSize/2-4>=candidate.to||entry.y+4<=labelTop||entry.y-targetSize-4>=labelBottom)))??null;
  return [{...item,label,priceY,place}];
 });
 // Dense entries move their visible, focusable labels into a wrapping rail; their plotted dots stay at exact prices.
 const entryButtons=entries.map((point,index)=>{
  const price=entryPrice(point.row.gross_micro!,point.row.shares_q64!)!,key=`${causalKey(point.row)}:${point.row.outcome_id}`,tip=entryTip(point),tipId=`${uid}-you-${index}`;
  return <Fragment key={key}><button type="button" className="market-chart-you" data-entry-tip="" data-entry-key={key} data-fresh={freshEntries.has(key)?'true':undefined} style={entryRail?undefined:{left:`${px(point.x)/width*100}%`,top:`${py(price)/height*100}%`}} aria-label={timeMode||entryRail?`Your entry ${index+1}`:`Your entry · ${labelOf(point.row.outcome_id)} · ${formatUsd(BigInt(point.row.gross_micro!))}`} aria-describedby={tipId} onPointerEnter={()=>setEntry(point.row)} onFocus={()=>setEntry(point.row)} onClick={()=>setEntry(point.row)}><span className="market-chart-you-label">{entryRail?`You ${index+1} · ${momentLabel(point)}`:'You'}</span><span className="market-chart-you-tip" aria-hidden="true">{tip}</span></button><span className="ui-visually-hidden" id={tipId}>{tip}</span></Fragment>;
 });
 function inspect(index:number|null,spoken:boolean){
  setHover(index===null?null:{identity,index,x:anchors[index]!.x});
  if(!spoken)return;
  if(index===null){setAnnounce(null);return;}
  const point=anchors[index]!;
  setAnnounce({identity,x:point.x,text:`${visibleSeries.map(series=>{const price=priceAt(series.outcome.index,point.sequence);return `${series.outcome.label} ${price===null?'unavailable':`${timeMode?fixed(price,Q64,3):displayPrice(price)} USDC per 1K tokens`}`;}).join(', ')} · ${momentLabel(point)}`});
 }
 function nearest(clientX:number,target:SVGRectElement){
  if(!anchors.length)return;const box=target.ownerSVGElement?.getBoundingClientRect();if(!box||box.width<=0)return;
  const x=(clientX-box.left)*width/box.width;let best=0,distance=Number.POSITIVE_INFINITY;
  anchors.forEach((point,index)=>{const gap=Math.abs(px(point.x)-x);if(gap<distance){distance=gap;best=index;}});
  if(best!==hover)inspect(best,false);
 }
 function onKey(event:KeyboardEvent<HTMLDivElement>){
  if(!anchors.length)return;const lastIndex=anchors.length-1;let next:number|null|undefined;
  if(event.key==='ArrowRight')next=hover===null?0:Math.min(lastIndex,hover+1);
  else if(event.key==='ArrowLeft')next=hover===null?lastIndex:Math.max(0,hover-1);
  else if(event.key==='Home')next=0;else if(event.key==='End')next=lastIndex;else if(event.key==='Escape'&&hover!==null)next=null;
  if(next===undefined)return;event.preventDefault();inspect(next,true);
 }
 const pathOf=(segment:readonly Point[])=>{const pts=segment.map(point=>[px(point.x),py(point.price!)] as const);return settings.step?stepPath(pts):monotonePath(pts);};
 const latest=view.series.map(series=>{const price=priceAt(series.outcome.index,null);return `${series.outcome.label} ${price===null?'unavailable':timeMode?fixed(price,Q64,3):displayPrice(price)}`;}).join(', ');
 const tableName=ready?`${matchAxis!.evidence==='model'?'MODEL':'Verified'} curve price data · match minutes`:`Verified curve price data · ${chart.xBasis}`;
 // MODEL rows have only text cells and no row-local state or focus target. Reuse their DOM slots across Follow market switches; verified history keeps causal identities.
 const table=<table className="market-table"><caption className="ui-visually-hidden">{tableName}</caption><thead><tr><th>Event</th><th>Outcome</th><th>Curve price · USDC / 1K tokens</th><th>Your entry</th></tr></thead><tbody>{view.allPoints.map((point,index)=><ChartTableRow key={modelReplay?index:`${causalKey(point.row)}:${point.row.outcome_id}`} point={point} outcomeLabel={labelOf(point.row.outcome_id)} eventLabel={ready?`${minuteText(pointMinute(matchAxis!.kickoffUnix,point.x))} · #${point.sequence}`:chart.xBasis==='UTC'?new Date(Number(point.x)*1000).toISOString():`#${point.sequence} · ${causalKey(point.row)}`} wallet={wallet}/>)}</tbody></table>;
 const showTable=settings.table||view.points.length===1;
 const expanded=showTable||selectedEntryIndex>=0||view.total>MAX_POINTS||view.points.length===0;
 return <section className="market-chart" aria-label="Curve price history" data-x-basis={ready?'match-minute':chart.xBasis} data-expanded={expanded?'true':undefined}><h2 className="market-chart-title">Curve price · USDC / 1K tokens</h2>
  <div key="top" className="market-chart-top"><div className="market-chart-legend">{legend.map(item=><span key={item.series.outcome.index} className={`market-chart-legend-item${!timeMode&&!active&&(jump?.tiers.get(item.series.outcome.index)??0)>=2?` is-flash fxs${jump!.n%2}`:''}`} data-outcome-role={item.role} style={{color:`var(--ds-outcome-${item.role})`}}><svg className="market-chart-legend-swatch" width="40" height="12" viewBox="0 0 40 12" aria-hidden="true"><line x1="1" x2="31" y1="6" y2="6" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeDasharray={seriesDash(item.series.outcome.index,outcomes)}/><OutcomeMarker role={item.role} x={35} y={6} size={10}/></svg><b>{item.series.outcome.label}</b>{(ready?ready.ended:archive)&&!active&&item.exact!==null&&<span className="market-chart-legend-last">Last</span>}<span className="market-chart-legend-price">{item.price}</span></span>)}{averageLabels.filter(item=>item.place===null).map(item=><span key={`average-${item.outcome}`} className="market-chart-avg-readout" data-outcome-role={outcomeRole(item.outcome,outcomes)}>{item.label}</span>)}{ready?<time className="market-chart-legend-time">{minuteText(active?pointMinute(matchAxis!.kickoffUnix,active.x):ready.ended?ready.lastMinute:ready.playhead)}</time>:active&&<time className="market-chart-legend-time">{chart.xBasis==='UTC'?clock(active.x,true):`#${active.sequence}`}</time>}</div>{tools}</div>
  {!timeMode&&chart.xBasis==='causal sequence'&&chart.points.length>0&&<p className="market-chart-basis">X-axis: causal sequence · verified times unavailable</p>}
  <div key="plot" className="market-chart-plot" ref={observePlot} style={{['--plot-min' as string]:`${baseHeight/16}rem`}} tabIndex={0} role="group" aria-label="Price chart · arrow keys step through verified trades" aria-keyshortcuts="ArrowLeft ArrowRight Home End Escape" onKeyDown={onKey} onBlur={()=>{if(hover!==null)inspect(null,false);}}>
  <svg role="img" aria-label={ready?`${matchAxis!.evidence==='model'?'MODEL':'Verified'} curve price history`:'Verified curve price history'} viewBox={`0 0 ${width} ${height}`} width="100%" height="100%" data-point-count={view.points.length} data-draw={timeMode?'instant':!drawDone&&(firstDrawn.current===null||firstDrawn.current===history)?'first':'instant'} data-line={settings.step?'step':'monotone'}>
   <desc>{ready?`Curve price in USDC per 1K tokens by match minute, ${ready.from}′ to ${ready.to}′${matchAxis!.evidence==='model'?', MODEL replay':''}. ${view.points.length?`At ${minuteText(ready.playhead)}: ${latest}`:`No trades yet at ${minuteText(ready.playhead)}`}.${ghosts.length?` Your entries ahead of the playhead: ${ghosts.map(point=>minuteText(pointMinute(matchAxis!.kickoffUnix,point.x))).join(', ')}.`:''} ${hasPastPrice?`Y axis ticks: ${scale.exact.join(', ')} USDC per 1K tokens.`:'Y axis awaits a past price.'}`:<>Curve price in USDC per 1K tokens by {chart.xBasis==='UTC'?'UTC time':'causal event order'}{latest?`. Latest: ${latest}`:''}. Y axis ticks: {scale.exact.join(', ')} USDC per 1K tokens.</>}</desc>
   <defs><linearGradient id={gradientId} x1="0" x2="0" y1="0" y2="1"><stop offset="0%" style={{stopColor:`color-mix(in srgb, var(--ds-outcome-${selectedRole}) 20%, transparent)`}}/><stop offset="100%" style={{stopColor:`color-mix(in srgb, var(--ds-outcome-${selectedRole}) 0%, transparent)`}}/></linearGradient></defs>
   {hasPastPrice&&scale.ticks.map((tick,index)=><g key={index}><title>Y axis {scale.exact[index]} USDC per 1K tokens</title>{settings.grid&&<line className="market-chart-grid" x1={left} x2={left+plotWidth} y1={py(tick)} y2={py(tick)} stroke="var(--ds-viz-grid)" strokeWidth="1"/>}<text className="market-chart-axis" x={left-10} y={py(tick)+4*textScale} textAnchor="end" aria-label={`${scale.exact[index]} USDC per 1K tokens`}>{visualY(index)}</text></g>)}
   {gaps.map(gap=>{const x0=px(gap.from),x1=px(gap.to),w=Math.max(4,x1-x0);return <rect key={`gap-${gap.from}-${gap.to}`} className="market-chart-gap" data-testid="price-gap" aria-hidden="true" x={x1-x0<4?x0-2:x0} y={top} width={w} height={plotHeight}/>;})}
   {modelReplay?<><ChartReplayMotion identity={`${identity}:${width}:${height}:${scale.lo}:${scale.hi}:${settings.step}:${settings.visibleOutcomes.join(',')}`} second={second??0} x={ready?px(ready.cutoffX<maxX?ready.cutoffX:maxX):left+plotWidth} left={left} top={top} height={plotHeight} duration={modelReplay?replayDuration:0} traces={modelReplay?visibleSeries.flatMap(series=>{const last=series.segments.at(-1),latest=seriesPoints(series.outcome.index).at(-1);return last&&latest?.price!==null?[{id:series.outcome.index,points:last.map(point=>[px(point.x),py(point.price!)] as const),step:settings.step} satisfies ReplayTrace]:[];}):[]} clipId={`${uid}-replay`} version={history}>
   {view.series.map(series=>{const role=outcomeRole(series.outcome.index,outcomes),last=series.segments.at(-1)?.at(-1),latest=seriesPoints(series.outcome.index).at(-1),head=modelReplay&&latest?.price===null?null:last,edge=modelReplay&&head?px(ready.cutoffX<maxX?ready.cutoffX:maxX):head?px(head.x):0;return <g key={series.outcome.index} className="market-chart-series" data-outcome-role={role} style={{color:`var(--ds-outcome-${role})`}}><g clipPath={ready?`url(#${uid}-replay)`:undefined}>{series.segments.map((segment,index)=>{
    if(segment.length===1)return <g key={index} data-testid="price-point"><OutcomeMarker role={role} x={px(segment[0]!.x)} y={py(segment[0]!.price!)} size={12} path={timeMode}/></g>;
    const path=pathOf(segment);
    return <g key={index}>{series.outcome.index===selectedOutcome&&<path data-testid="price-area" d={`${path} V ${fx(plotBottom)} H ${fx(px(segment[0]!.x))} Z`} fill={`url(#${gradientId})`} stroke="none"/>}<path data-testid="price-line" d={path} fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" strokeDasharray={seriesDash(series.outcome.index,outcomes)}/></g>;
   })}{modelReplay&&head&&edge>=px(head.x)&&<line data-testid="price-hold" x1={px(head.x)} x2={edge} y1={py(head.price!)} y2={py(head.price!)} stroke="currentColor" strokeWidth="2.5" strokeDasharray={seriesDash(series.outcome.index,outcomes)}/>}</g>{head&&(modelReplay||series.segments.at(-1)!.length>1)&&<g className="market-chart-end" data-replay-head={modelReplay?series.outcome.index:undefined} transform={`translate(${edge} ${py(head.price!)})`}><OutcomeMarker role={role} x={0} y={0} size={12}/></g>}</g>;})}
   {ready&&ready.cutoffX>=minX&&ready.cutoffX<=maxX&&<line className="market-chart-playhead" aria-hidden="true" x1={px(ready.cutoffX)} x2={px(ready.cutoffX)} y1={top} y2={plotBottom}/>}
   </ChartReplayMotion></>:<>{view.series.map(series=>{const role=outcomeRole(series.outcome.index,outcomes),last=series.segments.at(-1)?.at(-1);return <g key={series.outcome.index} className="market-chart-series" data-outcome-role={role} style={{color:`var(--ds-outcome-${role})`}}>{series.segments.map((segment,index)=>{
    if(segment.length===1)return <g key={index} data-testid="price-point"><OutcomeMarker role={role} x={px(segment[0]!.x)} y={py(segment[0]!.price!)} size={12} path={timeMode}/></g>;
    const path=pathOf(segment);
    return <g key={index}>{series.outcome.index===selectedOutcome&&<path data-testid="price-area" d={`${path} V ${fx(plotBottom)} H ${fx(px(segment[0]!.x))} Z`} fill={`url(#${gradientId})`} stroke="none"/>}<path data-testid="price-line" d={path} fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" strokeDasharray={seriesDash(series.outcome.index,outcomes)}/></g>;
   })}{last&&series.segments.at(-1)!.length>1&&<g className="market-chart-end"><OutcomeMarker role={role} x={px(last.x)} y={py(last.price!)} size={12}/></g>}</g>;})}</>}
   {averageLabels.map(item=>{
    return <g key={item.outcome} className="market-chart-average" data-label-location={item.place?'plot':'legend'} style={{color:`var(--ds-outcome-${outcomeRole(item.outcome,outcomes)})`}}><line x1={left} x2={left+plotWidth} y1={item.priceY} y2={item.priceY} stroke="currentColor" strokeWidth="1" strokeDasharray="4 5"><title>Average entry: {item.basis.gross_micro} micro USDC / {item.basis.shares_q64} Q64 shares</title></line>{item.place&&<text className="market-chart-avg-label" x={item.place.x} y={Math.max(top+10,item.priceY-8)} textAnchor={item.place.anchor} fill="currentColor">{item.label}</text>}</g>;
   })}
   {goalMarks.map(goal=>{
    const x=px(matchAxis!.kickoffUnix+BigInt(goal.second)),labelWidth=goal.label.length*7.2*textScale+4,plotRight=left+plotWidth;
    const fitsRight=x+4+labelWidth<=plotRight,fitsLeft=x-4-labelWidth>=left;
    const labelX=fitsRight?x+4:fitsLeft?x-4:Math.min(Math.max(x,left+labelWidth/2),plotRight-labelWidth/2);
    const anchor=fitsRight?'start':fitsLeft?'end':'middle';
    return <g key={`goal-${goal.second}`} className="market-chart-goal" data-testid="goal-marker" data-second={goal.second} aria-hidden="true"><line x1={x} x2={x} y1={top} y2={plotBottom}/><text x={labelX} y={top+9} textAnchor={anchor}>{goal.label}</text></g>;
   })}
   {settle&&<g className="market-chart-settle" data-testid="settle-line" style={{color:`var(--ds-outcome-${selectedRole})`}}><line x1={left} x2={left+plotWidth} y1={py(settle.price)} y2={py(settle.price)} stroke="currentColor" strokeWidth="1.5" strokeDasharray="8 4"><title>Settles at {fixed(settle.price,Q64,3)} TEST USDC per 1K tokens (MODEL)</title></line><text className="market-chart-avg-label" x={left+plotWidth-6} y={Math.max(top+10,py(settle.price)-8)} textAnchor="end" fill="currentColor">Settle {fixed(settle.price,Q64,3)}</text></g>}
   {entries.map(point=>{const price=entryPrice(point.row.gross_micro!,point.row.shares_q64!)!;const key=`${causalKey(point.row)}:${point.row.outcome_id}`,fresh=freshEntries.has(key),selected=selectedEntryKey===key,color=`var(--ds-outcome-${outcomeRole(Number(point.row.outcome_id),outcomes)})`;return <g key={key} aria-hidden="true">{fresh&&<circle className="market-chart-entry-halo" cx={px(point.x)} cy={py(price)} r="10" fill="none" stroke={color} strokeWidth="4"/>}<circle className={fresh?'market-chart-entry is-fresh':'market-chart-entry'} data-entry-key={key} data-selected={selected?'true':undefined} data-fresh={fresh?'true':undefined} cx={px(point.x)} cy={py(price)} r="6" fill={color}>{timeMode&&<title>{entryTip(point)}</title>}</circle>{selected&&<circle className="market-chart-entry-selection" cx={px(point.x)} cy={py(price)} r="11" fill="none"/>}</g>;})}
   {ghosts.map(point=>{const minute=pointMinute(matchAxis!.kickoffUnix,point.x);return <g key={`ghost-${point.key}`} className="market-chart-ghost" data-testid="entry-ghost" data-minute={minute} aria-hidden="true" style={{color:'var(--ds-text-3)'}}><circle cx={px(point.x)} cy={plotBottom} r="5"/><text x={px(point.x)} y={plotBottom-10} textAnchor="middle">You</text></g>;})}

   {!modelReplay&&ready&&ready.cutoffX>=minX&&ready.cutoffX<=maxX&&<line className="market-chart-playhead" aria-hidden="true" x1={px(ready.cutoffX)} x2={px(ready.cutoffX)} y1={top} y2={plotBottom}/>}
   {active&&<g className="market-chart-hover" aria-hidden="true"><line x1={px(active.x)} x2={px(active.x)} y1={top} y2={plotBottom} stroke="var(--ds-text-2)" strokeWidth="1" strokeDasharray="3 3"/><circle cx={px(active.x)} cy={py(active.price!)} r="5.5" fill="var(--ds-canvas)" stroke={`var(--ds-outcome-${outcomeRole(Number(active.row.outcome_id),outcomes)})`} strokeWidth="2.5"/></g>}
   {xTicks.map((tick,index)=><text className={tick.playhead?"market-chart-axis is-playhead":"market-chart-axis"} key={index} x={px(tick.x)} y={height-8} textAnchor={tick.anchor}>{tick.label}</text>)}
   <rect className="market-chart-hit" x={left} y={top} width={ready?Math.max(0,Math.min(px(ready.cutoffX),left+plotWidth)-left):plotWidth} height={plotHeight} fill="transparent" onPointerMove={event=>nearest(event.clientX,event.currentTarget)} onPointerDown={event=>nearest(event.clientX,event.currentTarget)} onPointerLeave={(event:PointerEvent<SVGRectElement>)=>{if(event.pointerType==='mouse')inspect(null,false);}}/>
  </svg>
  {!entryRail&&entryButtons}
  {!timeMode&&jump&&view.series.map(series=>{const tier=jump.tiers.get(series.outcome.index)??0,head=series.segments.at(-1)?.at(-1);if(!tier||!head)return null;const role=outcomeRole(series.outcome.index,outcomes);return <span key={`jump-${series.outcome.index}`} className={`market-chart-jump j${tier} fxs${jump.n%2}`} data-outcome-role={role} aria-hidden="true" style={{left:`${px(head.x)/width*100}%`,top:`${py(head.price!)/height*100}%`,color:`var(--ds-outcome-${role})`}}>{tier===3&&<span className="market-chart-sparks">{SPARKS.map((spark,index)=><i key={index} style={{['--x' as string]:spark.x,['--y' as string]:spark.y,['--t' as string]:spark.t}}/>)}</span>}</span>;})}
  {timeMode&&view.total===0&&<p className="market-chart-state" role="status">No trades yet.</p>}
  </div>
  {entryRail&&<div className="market-chart-entry-rail" role="group" aria-label="Your plotted entries">{entryButtons}</div>}
  {/* Pinned by contract v3-r2 §216: one micro line directly under the plot, inside the chart block. */}
  {!timeMode&&<p key="footnote" className="market-chart-footnote">Earlier entry at a lower price buys more tokens. Final payout depends on the resolved pool.</p>}
  <p className="ui-visually-hidden" aria-live="polite">{announceText}</p>
  {shownEntry&&selectedEntryIndex>=0&&<p className="market-chart-entry-basis" role="status">Your entry {selectedEntryIndex+1} · {momentLabel(entries[selectedEntryIndex]!)} · Gross entry {formatUsd(BigInt(shownEntry.gross_micro!))} incl. Flashpoint fee · Tokens {formatTokensExactQ64(BigInt(shownEntry.shares_q64!))} · Exact basis {shownEntry.gross_micro} micro USDC / {shownEntry.shares_q64} Q64 curve units (1 unit = 1,000 tokens)</p>}
  {gapEvents>0&&<p className="market-chart-note" data-testid="price-gap-note">Price unavailable for {gapEvents.toLocaleString('en-US')} verified {gapEvents===1?'event':'events'} · the line is broken there, not filled in.</p>}
  {view.total>MAX_POINTS&&<p className="market-chart-note">Showing the latest 1,000 of {view.total.toLocaleString('en-US')} verified points. Refresh for a new snapshot.</p>}
  {!timeMode&&chart.points.length===0&&<p className="market-chart-state" role="status">No verified price points in this snapshot.</p>}
  {showTable?<div className="market-chart-table"><p className="market-chart-table-title" aria-hidden="true">{tableName}</p><div className="market-chart-table-scroll market-table-wrap" role="region" aria-label={`${tableName} · scrollable`} tabIndex={0}>{table}</div></div>:<div className="market-chart-table ui-visually-hidden">{table}</div>}
 </section>;
}
