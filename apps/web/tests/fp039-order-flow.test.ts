import {describe,expect,it} from 'vitest';
import {deriveProtocolPlan,FP039_MATCH} from '../e2e/fixtures/fp039-match-script';
import {FP039_FLOWS,FlowError,fnv1a32,generateFlow,LARGE_TRADERS,LARGE_USDC,MODEL_BUYERS,mulberry32,RETAIL_POOL,RETAIL_USDC,RUSH_USDC,validateFlow,WHALE_USDC,WHALES,type FlowTable} from '../e2e/fixtures/fp039-order-flow';
const pins = [
 // operator 2026-10-14 round 2; operator 2026-10-25: first goal at 12′, flow from 13′
 ['ng-h1',3,622,[204,233,185],328,141500000000n,[[13,0,0,10,316],[13,1,2,50,320],[13,2,0,25,210],[13,3,0,25,147],[13,4,1,75,203]],[38,48,1,150,201]],
 // operator 2026-10-14 round 2; operator 2026-10-25: first goal at 12′, flow from 13′
 ['eq-arg-h1',2,470,[238,232],291,132550000000n,[[13,0,1,20,298],[13,1,1,10,364],[13,2,1,10,50],[13,3,1,25,282],[13,4,1,10,382]],[38,40,1,100,405]],
 // operator 2026-10-14 round 2: take-lead market (born 38′, answered Argentina at 68′)
 ['lead-ft',3,610,[208,205,197],327,164550000000n,[[39,0,2,20,414],[39,1,1,25,325],[39,2,0,50,59],[39,3,2,20,82],[39,4,2,10,275]],[68,28,0,500,11]],
 // operator 2026-10-14 round 2
 ['ng-h2',3,569,[207,182,180],295,149850000000n,[[69,0,0,25,205],[69,1,0,20,57],[69,2,1,20,29],[69,3,2,75,424],[69,4,0,20,392]],[88,38,0,50,129]],
 // operator 2026-10-14 round 2
 ['eq-eng-h2',2,420,[215,205],261,138650000000n,[[69,0,1,20,74],[69,1,0,75,217],[69,2,1,20,155],[69,3,1,20,359],[69,4,1,20,286]],[88,39,0,200,101]],
 // operator 2026-10-14: main match-winner market for the demo; operator 2026-10-14 round 2
 ['mw-ft',3,794,[275,247,272],342,448700000000n,[[1,0,2,50,338],[1,1,0,20,285],[1,2,0,75,404],[1,3,1,5,48],[1,4,2,50,258]],[90,11,2,2500,2]],
] as const;
const FLASH_KEYS = ['ng-h1','eq-arg-h1','lead-ft','ng-h2','eq-eng-h2'] as const;
describe('deterministic MODEL order flow',()=>{
 it.each(pins)('pins all tickets, counts and volumes for %s',(key,k,count,per,buyers,gross,first,last)=>{
  const table=FP039_FLOWS[key],flow=generateFlow(key,k,table),p=deriveProtocolPlan(FP039_MATCH);
  validateFlow(p.markets.find(m=>m.key===key)!,table,p.stops,p.eventMinutes);
  expect(flow).toEqual(generateFlow(key,k,table));expect(flow).toHaveLength(count);
  expect(Array.from({length:k},(_,o)=>flow.filter(b=>b.outcome===o).length)).toEqual(per);
  expect(new Set(flow.map(b=>b.buyer)).size).toBe(buyers);expect(flow.reduce((s,b)=>s+b.grossMicro,0n)).toBe(gross);
  const tuple=(b:typeof flow[number])=>[b.minute,b.ordinal,b.outcome,Number(b.grossMicro/1000000n),b.buyer];
  expect(flow.slice(0,5).map(tuple)).toEqual(first);expect(tuple(flow.at(-1)!)).toEqual(last);
  // operator 2026-10-14 round 2: opening arrays are all zeros; row sums stay exact per minute and outcome.
  expect(table.opening).toEqual(Array(k).fill(0));
  for(let i=0;i<table.rows.length;i++)for(let o=0;o<k;o++)expect(flow.filter(b=>b.minute===table.firstMinute+i&&b.outcome===o).reduce((s,b)=>s+b.grossMicro,0n)).toBe(BigInt(table.rows[i][o]+(i===0?table.opening[o]:0))*1000000n);
  flow.forEach(b=>expect(Object.isFrozen(b)).toBe(true));expect(Object.isFrozen(flow)).toBe(true);
 });
 // operator 2026-10-14: main match-winner market for the demo
 it('funds every outcome and winner in the first minute, with exactly 3485 buys',()=>{
  const p=deriveProtocolPlan(FP039_MATCH);let total=0;
  // operator 2026-10-14 round 2: six planned markets (lead-ft added), each with exactly one flow table
  expect(p.markets.map(m=>m.key).sort()).toEqual(Object.keys(FP039_FLOWS).sort());expect(p.markets).toHaveLength(6);
  for(const m of p.markets){const flow=generateFlow(m.key,m.k,FP039_FLOWS[m.key]);total+=flow.length;for(let o=0;o<m.k;o++)expect(flow.some(b=>b.outcome===o&&b.minute===FP039_FLOWS[m.key].firstMinute)).toBe(true);expect(flow.some(b=>b.outcome===m.answer!.index)).toBe(true);}
  expect(total).toBe(3485); // operator 2026-10-25: first goal at 12′, steadier quiet-minute trickle
 });
 it.each([
  ['ng-h1',1305051578,[1583508459,228356118,551607985,2606845249]],['eq-arg-h1',2064072962,[2488645962,2792672969,449523826,1281750862]],
  ['ng-h2',1288273959,[2461084601,4059689349,2016614731,1163357]],['eq-eng-h2',19943231,[464269168,2895021009,4000014613,1743124159]],['mw-ft',464300994,[11479483,284502021,1823078130,2867460429]],
  ['lead-ft',1663475868,[4133825708,686694486,4199020846,2493837630]], // operator 2026-10-14 round 2
 ] as const)('pins fnv1a and integer mulberry32 for %s',(key,seed,values)=>{expect(fnv1a32('fp039:'+key)).toBe(seed);const r=mulberry32(seed);expect(values.map(()=>r())).toEqual(values);});
 // operator 2026-10-14: main match-winner market for the demo
 it('mw-ft trades every minute except the paused 89′ VAR minute and is the largest pool',()=>{
  const p=deriveProtocolPlan(FP039_MATCH),t=FP039_FLOWS['mw-ft'],flow=generateFlow('mw-ft',3,t),m=p.markets.find(m=>m.key==='mw-ft')!;
  expect([t.firstMinute,t.rows.length]).toEqual([1,90]);expect(t.rows[88]).toEqual([0,0,0]);expect(new Set(flow.map(b=>b.minute))).toEqual(new Set(Array.from({length:90},(_,i)=>i+1).filter(x=>x!==89)));
  const gross=(key:string)=>generateFlow(key,p.markets.find(m=>m.key===key)!.k,FP039_FLOWS[key]).reduce((s,b)=>s+b.grossMicro,0n);
  // operator 2026-10-14 round 2: main ~300–500k vs flash ~100–200k, so the true relation is >=2x (lead-ft is ~2.6x), not 4x.
  for(const key of FLASH_KEYS)expect(gross('mw-ft')>=gross(key)*2n).toBe(true);
  expect(()=>generateFlow('mw-ft',3,{...t,retailPct:101})).toThrow(FlowError);
  expect(()=>validateFlow(m,{...t,rows:t.rows.map((row,i)=>i===88?[5,0,0]:row)},p.stops,p.eventMinutes)).toThrow(FlowError);
 });
 // operator 2026-10-14 round 2: floorUsdc replaced by wallet tiers (retailPct/rush); chart MAX_POINTS=1000 keeps <=600 buys per market.
 // Operator 2026-10-25 («Можешь увеличить количество трейдеров и/или трейдов в симуляциях, и объемы тоже»): up to 900 buys and
 // 400 distinct wallets per market; 900 buys + 32 user entries + creation rows stay under the chart's 1,000 points.
 it.each(pins.map(([key,k])=>[key,k] as const))('keeps wallet tiers and the 900-buy cap for %s',(key,k)=>{
  const flow=generateFlow(key,k,FP039_FLOWS[key]),usdc=(b:typeof flow[number])=>Number(b.grossMicro/1000000n);
  expect(flow.length).toBeLessThanOrEqual(900);
  const rungs=new Set<number>([...WHALE_USDC,...LARGE_USDC,...RETAIL_USDC]);
  for(const b of flow){
   expect(rungs.has(usdc(b))).toBe(true);expect(b.buyer>=0&&b.buyer<MODEL_BUYERS).toBe(true);
   if(usdc(b)>=2500)expect(b.buyer).toBeLessThan(5);
   if(usdc(b)>=500&&usdc(b)<=2000)expect(b.buyer>=5&&b.buyer<=28).toBe(true);
   if(usdc(b)<=200)expect(b.buyer).toBeGreaterThanOrEqual(29);
  }
  if((FLASH_KEYS as readonly string[]).includes(key)){const buyers=new Set(flow.map(b=>b.buyer)).size;expect(buyers).toBeGreaterThanOrEqual(150);expect(buyers).toBeLessThanOrEqual(400);}
 });
 it('pins ladder and zero seed',()=>{
  expect(RETAIL_USDC).toEqual([5,10,20,25,50,75,100,150,200]);
  // operator 2026-10-14 round 2: tiered ladder and wallet population
  expect([WHALE_USDC,LARGE_USDC,RUSH_USDC]).toEqual([[2500,3000,5000,7500,10000],[500,750,1000,1500,2000],[5,10,20,25,50,75,100]]);
  expect([WHALES,LARGE_TRADERS,RETAIL_POOL,MODEL_BUYERS]).toEqual([5,24,400,429]);
  const r=mulberry32(0);expect([r(),r(),r()]).toEqual([1144304738,1416247,958946056]);
 });
 const malformed:readonly [string,FlowTable][] = [
  ['width',{...FP039_FLOWS['ng-h1'],rows:[[1,2]]}],['negative',{...FP039_FLOWS['ng-h1'],rows:[[-1,5,5]]}],['fraction',{...FP039_FLOWS['ng-h1'],rows:[[12.5,5,5]]}],
  ['unsafe',{...FP039_FLOWS['ng-h1'],rows:[[Number.MAX_SAFE_INTEGER+1,5,5]]}],['opening width',{...FP039_FLOWS['ng-h1'],opening:[5,5]}],
  ['small opening',{...FP039_FLOWS['ng-h1'],opening:[3,5,5]}],['empty',{...FP039_FLOWS['ng-h1'],rows:[]}],['pre-birth',{...FP039_FLOWS['ng-h1'],firstMinute:12}],
  ['after answer',{...FP039_FLOWS['ng-h1'],firstMinute:30}],['fraction minute',{...FP039_FLOWS['ng-h1'],firstMinute:29.5}],
  // operator 2026-10-14 round 2: tier knobs and the multiple-of-5 rule
  ['retailPct over 100',{...FP039_FLOWS['ng-h1'],retailPct:101}],['negative retailPct',{...FP039_FLOWS['ng-h1'],retailPct:-1}],
  ['rush past rows',{...FP039_FLOWS['ng-h1'],rush:27}],['row not multiple of 5',{...FP039_FLOWS['ng-h1'],rows:[[12,5,5]]}],
  ['opening not multiple of 5',{...FP039_FLOWS['ng-h1'],opening:[7,5,5]}],
 ];
 it.each(malformed)('rejects malformed flow %s',(_n,table)=>{const p=deriveProtocolPlan(FP039_MATCH);expect(()=>validateFlow(p.markets.find(m=>m.key==='ng-h1')!,table,p.stops,p.eventMinutes)).toThrow(FlowError);});
});
