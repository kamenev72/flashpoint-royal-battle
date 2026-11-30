/** Pinned integer-only narrative ticket generator; all volumes are TEST USDC. */
import {stopIndex,type MarketPlan,type Stop} from './fp039-match-script';
/** rush (optional) is the number of leading rows drawn only from small RUSH rungs (the opening crowd). Other cells
 * of more than RETAIL_CELL TEST USDC keep max(RETAIL_CELL, retailPct percent (default 8)) for retail wallets (retailPct 0: only the sub-500 remainder); the rest is whale/large tickets. */
export type FlowTable = Readonly<{firstMinute:number;opening:readonly number[];rows:readonly (readonly number[])[];retailPct?:number;rush?:number}>;
export type FlowTables = Readonly<Record<string,FlowTable>>;
function table(firstMinute:number,opening:number[],rows:number[][],retailPct?:number,rush?:number):FlowTable{return Object.freeze({firstMinute,opening:Object.freeze(opening),rows:Object.freeze(rows.map(row=>Object.freeze(row))),...(retailPct===undefined?{}:{retailPct}),...(rush===undefined?{}:{rush})});}
/** Integer linear ramp of whole-minute rows, rounded to 10 TEST USDC. */
export function ramp(minutes:number,from:readonly number[],to:readonly number[],step=10):number[][]{return Array.from({length:minutes},(_,i)=>from.map((v,o)=>Math.round((v+(to[o]-v)*i/Math.max(1,minutes-1))/step)*step));}
/** Whole-minute rows first..last from a base row, with scripted minute overrides (pressure spikes, rushes, pauses). */
export function script(first:number,last:number,base:readonly number[],spikes:Readonly<Record<number,readonly number[]>>):number[][]{return Array.from({length:last-first+1},(_,i)=>[...(spikes[first+i]??base)]);}
// operator 2026-10-14 round 2: market dynamics. Every market has (a) an opening rush of many small buys in its first two
// minutes, skewed to the side the crowd believes, (b) a quiet trickle, (c) scripted pressure spikes — a believable burst
// that fizzles, a counter-burst for the other side, then the burst right before the deciding goal — and (d) heavy-tailed
// ticket sizes (mostly 50–500, some 2–10k whales). Flash pools collect ~100–200k TEST USDC, the main market ~300–500k,
// at most 900 buys each (chart MAX_POINTS 1000 incl. user entries). Operator 2026-10-25: quiet minutes carry a steady
// retail trickle (more traders and trades), so sub-minute ticks keep moving prices between the bursts. Rows are minutes firstMinute.. (stamped at the
// minute's pre stop); all volumes are TEST USDC and must be multiples of 5.
export const FP039_FLOWS:FlowTables = Object.freeze({
 // MODEL product extension (keeper follow-up): whole-match winner. Outcomes 0 England, 1 Argentina, 2 Draw; rows are
 // minutes 1..90 (89 is the paused VAR minute); bias follows the score 0-0, 1-0 (12'), 1-1 (38'), 1-2 (68'), 2-2 (88'/89').
 // Operator 2026-10-25: the first goal moved to 12', so the Argentina spike sits at 5–6' and England's pressure at 9–12'.
 'mw-ft':table(1,[0,0,0],script(1,90,[150,100,150],{
  1:[400,300,250],2:[3000,2500,2000],5:[200,6000,200],6:[200,3500,200],
  9:[9000,150,200],10:[14000,150,200],11:[18000,150,200],12:[18000,150,200],13:[5000,150,200],14:[3500,150,200],15:[2500,150,200],
  20:[7000,150,200],21:[4000,150,200],26:[2500,150,1200],27:[1500,150,1500],
  36:[200,9000,2500],37:[200,15000,3000],38:[200,19000,3500],39:[200,2500,3000],40:[200,2000,2500],
  52:[200,7000,1200],53:[200,3000,1500],57:[8000,150,1200],58:[11000,150,1500],59:[2000,150,2000],
  65:[200,8000,1500],66:[200,14000,2000],67:[200,17000,2500],68:[200,21000,2500],69:[200,4000,600],70:[200,3000,600],
  76:[7000,150,2500],77:[9000,150,3500],85:[5000,150,9000],86:[6000,150,14000],87:[7000,150,18000],88:[8000,150,22000],89:[0,0,0],90:[200,150,26000],
 }),0,1),
 // eq-arg-h1 (Yes/No, born 12' at 1-0, answered Yes by the 38' goal): Argentina spike 32' fizzles, England spike 35', Argentina 36–38'.
 // Operator 2026-10-25 (first goal at 12'): opening rush 13–14', a quiet run with two small bursts (20', 25'), then the
 // former 31–38' narrative unchanged.
 'eq-arg-h1':table(13,[0,0],[[100,250],[900,1500],...script(15,30,[400,500],{20:[2500,600],21:[1200,700],25:[500,3000],26:[600,1800]}),[500,900],[7000,700],[3500,1500],[400,2500],[800,16000],[12000,1800],[21000,2500],[34000,3000]],8,2),
 // ng-h1 (England/Argentina/No goal, born 12', answered Argentina at 38').
 'ng-h1':table(13,[0,0,0],[[300,150,250],[1300,800,1000],...script(15,30,[450,350,500],{19:[3000,500,600],20:[1500,700,900],24:[600,2500,800],25:[500,1500,1200]}),[700,500,900],[800,7500,600],[1200,3000,2000],[1000,600,2500],[15000,800,1500],[1500,11000,1000],[2000,19000,1200],[2500,30000,1000]],8,2),
 // lead-ft (England/Argentina/Nobody, born 38' at 1-1, answered Argentina by the 68' goal): England spike 43–44' fizzles,
 // Nobody drift into half-time, Argentina spike 51–52' fizzles, England spike 57–58', Argentina 65–68'.
 'lead-ft':table(39,[0,0,0],script(39,68,[300,200,300],{
  39:[300,200,250],40:[1300,1000,900],43:[7000,500,800],44:[5000,600,1200],45:[800,500,2500],46:[600,600,1500],
  51:[500,4000,600],52:[600,9000,800],53:[1500,2000,1500],57:[8000,600,700],58:[12000,800,900],59:[2000,700,2500],60:[500,500,3000],63:[600,700,2000],
  64:[500,1500,1500],65:[800,6000,1200],66:[1000,11000,1000],67:[1500,18000,1200],68:[2000,26000,1000],
 }),4,2),
 // ng-h2 (England/Argentina/No goal, born 68' at 1-2, answered England by the VAR-confirmed 88' goal).
 'ng-h2':table(69,[0,0,0],[[150,350,250],[900,1500,1100],[500,700,700],[500,600,800],[600,6500,700],[700,3500,1200],[500,700,1500],[6500,600,900],[4000,800,1500],[600,600,2000],
  [500,500,2500],[700,8000,1200],[800,3000,2500],[600,500,4000],[500,600,4500],[1500,700,3000],[5000,800,2500],[11000,1000,1500],[18000,1500,1500],[27000,2000,1000]],8,2),
 // eq-eng-h2 (Yes/No, born 68' at 1-2, answered Yes by the VAR-confirmed 88' goal).
 'eq-eng-h2':table(69,[0,0],[[200,450],[1000,1600],[500,800],[500,900],[600,7000],[800,3000],[500,1200],[7000,800],[4500,1500],[500,2000],
  [400,2500],[800,9000],[1000,3000],[500,4000],[600,4500],[2000,2500],[6000,2000],[12000,1500],[19000,1500],[29000,1500]],8,2),
});
/** operator 2026-10-14 round 2: wallet population. Tiers by ticket size: 5 whales (2.5–10k, ids 0–4, shared across
 * markets), 24 large traders (500–2,000, ids 5–28) and a retail pool of RETAIL_POOL wallets (10–200, ids 29+; drawn
 * uniformly, so most buy once and a few repeat). Holder names are "MODEL trader N" = id + 1 (fp039-analytics). */
export const WHALE_USDC=Object.freeze([2500,3000,5000,7500,10000]),WHALE_WEIGHTS=Object.freeze([3,3,2,1,1]);
export const LARGE_USDC=Object.freeze([500,750,1000,1500,2000]),LARGE_WEIGHTS=Object.freeze([5,4,4,2,1]);
export const RETAIL_USDC=Object.freeze([5,10,20,25,50,75,100,150,200]),RETAIL_WEIGHTS=Object.freeze([0,1,2,3,8,6,12,10,12]);
/** Opening-rush rungs and weights: many small retail tickets (mostly 20–50 TEST USDC). */
export const RUSH_USDC=Object.freeze([5,10,20,25,50,75,100]),RUSH_WEIGHTS=Object.freeze([0,3,5,8,6,3,2]);
export const WHALES=5,LARGE_TRADERS=24,RETAIL_POOL=400,RETAIL_CELL=300;
export const MODEL_BUYERS=WHALES+LARGE_TRADERS+RETAIL_POOL;
export type ScriptedBuy = Readonly<{market:string;minute:number;ordinal:number;countInMinute:number;outcome:number;grossMicro:bigint;buyer:number}>;
export class FlowError extends Error {readonly kind='invalid_flow';constructor(detail='invalid_flow'){super(detail);}}
export function fnv1a32(text:string):number{let h=0x811c9dc5;for(let i=0;i<text.length;i++){h^=text.charCodeAt(i);h=Math.imul(h,0x01000193);}return h>>>0;}
export function mulberry32(seed:number):()=>number{let a=seed>>>0;return()=>{a=(a+0x6d2b79f5)>>>0;let t=Math.imul(a^(a>>>15),1|a);t=(t+Math.imul(t^(t>>>7),61|t))^t;return(t^(t>>>14))>>>0;};}
function shape(k:number,t:FlowTable):void{
 if(!Number.isSafeInteger(k)||k<2||k>3||!t||!Number.isSafeInteger(t.firstMinute)||t.firstMinute<0||t.firstMinute>90||!Array.isArray(t.opening)||t.opening.length!==k||t.opening.some(v=>!Number.isSafeInteger(v)||v!==0&&v<5)||!Array.isArray(t.rows)||t.rows.length===0||t.rows.length>91||t.rows.some(row=>!Array.isArray(row)||row.length!==k||row.some(v=>!Number.isSafeInteger(v)||v<0))||t.retailPct!==undefined&&(!Number.isSafeInteger(t.retailPct)||t.retailPct<0||t.retailPct>100)||t.rush!==undefined&&(!Number.isSafeInteger(t.rush)||t.rush<0||t.rush>t.rows.length)||t.rows.some(row=>row.some((v:number)=>v%5!==0))||t.opening.some((v:number)=>v%5!==0))throw new FlowError('shape');
}
export function validateFlow(plan:MarketPlan,t:FlowTable,stops:readonly Stop[],eventMinutes:ReadonlySet<number>):void{
 shape(plan.k,t);
 for(let i=0;i<t.rows.length;i++){if(t.rows[i].every(v=>v===0))continue;/* an empty minute stamps no ticket (mw-ft VAR pause) */const minute=t.firstMinute+i;let stamp:number;try{stamp=stopIndex(stops,minute,eventMinutes.has(minute)?'pre':undefined);}catch{throw new FlowError('stamp');}if(!plan.openRanges.some(([from,to])=>stamp>=from&&stamp<=to))throw new FlowError('market not open');}
}
/** Weighted rung draw among rungs <= rem; when no weighted rung fits, the remainder is one largest fitting rung. */
function draw(rng:()=>number,ladder:readonly number[],weights:readonly number[],rem:number):number{
 let total=0;for(let i=0;i<ladder.length;i++)if(ladder[i]<=rem)total+=weights[i];
 if(total>0){let r=rng()%total;for(let i=0;i<ladder.length;i++){if(ladder[i]>rem)continue;if(r<weights[i])return ladder[i];r-=weights[i];}}
 let usdc=0;for(const rung of ladder)if(rung<=rem)usdc=rung;return usdc;
}
export function generateFlow(key:string,k:number,t:FlowTable):readonly ScriptedBuy[]{
 shape(k,t);if(typeof key!=='string'||!key)throw new FlowError('key');const rng=mulberry32(fnv1a32('fp039:'+key)),out:ScriptedBuy[]=[],rush=t.rush??0,pct=t.retailPct??8;
 const retail=():number=>WHALES+LARGE_TRADERS+rng()%RETAIL_POOL;
 t.rows.forEach((vols,ri)=>{const minute=t.firstMinute+ri,tickets:{outcome:number;usdc:number;buyer:number}[]=[];
  for(let o=0;o<k;o++){
   const v=vols[o],small=ri<rush||(pct===0?v<500:v<=RETAIL_CELL);let big=small?0:pct===0?v:v-Math.max(RETAIL_CELL,Math.round(v*pct/500)*5);
   // Whale/large part: a whale ticket when >= 2.5k remains (two in three draws; always for retailPct 0, the main market), else a large ticket; below 500 it joins retail.
   while(big>=500){const whale=big>=2500&&(pct===0||rng()%3!==0),usdc=whale?draw(rng,WHALE_USDC,WHALE_WEIGHTS,big):draw(rng,LARGE_USDC,LARGE_WEIGHTS,big);tickets.push({outcome:o,usdc,buyer:whale?rng()%WHALES:WHALES+rng()%LARGE_TRADERS});big-=usdc;}
   let rem=v-tickets.filter(x=>x.outcome===o).reduce((n,x)=>n+x.usdc,0);
   while(rem>=5){const usdc=ri<rush?draw(rng,RUSH_USDC,RUSH_WEIGHTS,rem):draw(rng,RETAIL_USDC,RETAIL_WEIGHTS,rem);tickets.push({outcome:o,usdc,buyer:retail()});rem-=usdc;}
  }
  for(let i=tickets.length-1;i>0;i--){const j=rng()%(i+1);[tickets[i],tickets[j]]=[tickets[j],tickets[i]];}
  if(ri===0)tickets.unshift(...t.opening.flatMap((usdc,o)=>usdc>0?[{outcome:o,usdc,buyer:o}]:[]));
  tickets.forEach((ticket,ordinal)=>out.push(Object.freeze({market:key,minute,ordinal,countInMinute:tickets.length,outcome:ticket.outcome,grossMicro:BigInt(ticket.usdc)*1000000n,buyer:ticket.buyer})));
 });return Object.freeze(out);
}



