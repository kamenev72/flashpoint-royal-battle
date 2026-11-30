/** operator 2026-10-14 round 2: MODEL SocialFi dataset · PROTOTYPE DATA · FICTIONAL TRADERS.
 * Wraps the shared synthetic social port: leaderboard, public profiles and wallet analytics are answered
 * here with a rolling snapshot clock (the shared fixture freezes its clock at page load, so every
 * snapshot it issues is refused by the SDK as expired ~5 minutes into a demo). Everything else
 * (auth, private profile edits, share) passes through unchanged. No network, no real users. */
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS,type AnalyticsRow,type AnalyticsPositionRow,type FinancialPage,type FinancialPeriod,type FinancialRow,type MarketAnalyticsSnapshot,type WalletAnalyticsSnapshot} from '@flashpoint/client';
import {getAddressDecoder,getProgramDerivedAddress} from '@solana/kit';
import type {MarketAnalyticsCollection} from '../../src/api/market-queries';
import type {SocialModel,SocialMarketLabel} from '../../src/social/social-view';

export const MODEL_SOCIAL_NOTICE='PROTOTYPE DATA · FICTIONAL TRADERS';
export const MODEL_PROFILE_NAME='UberDegen72';
type Period='7d'|'all-time'|'match';
type Stat=readonly [profitUsd:number,roiPct:number,resolved:number];
/** [name, all-time, 7 days, this match | null]. Profit in USD, ROI in percent; gross is derived (profit ÷ ROI).
 * MODEL entry budgets include meaningful losses; summary ROI and history share these same figures. */
const TRADERS:readonly (readonly [string,Stat,Stat,Stat|null])[]=[
 ['UberDegen69',[241086,141,212],[38420,121,31],[6240,188,4]],
 ['Kekius Maximus',[63519,137,148],[21880,114,22],[3915,126,3]],
 ['Harry Bölz',[18742,128,96],[9610,108,17],[2480,97,3]],
 ['Offside Oracle',[14310,126,88],[5120,101,12],[1840,74,2]],
 ['Wen Lambo',[11975,122,73],[4380,96,11],[-420,-38,2]],
 ['Gigachad Gary',[9864,118,64],[3910,88,9],[1210,61,2]],
 ['Stoppage Time Sam',[8730,117,59],[3305,79,10],[960,55,2]],
 ['Nutmeg Ned',[7615,97,52],[2980,72,8],[1530,112,1]],
 ['DiamondHandz',[6904,64,77],[2210,41,9],[-310,-22,2]],
 ['Moonboi Max',[6122,88,45],[1985,53,7],[740,49,1]],
 ['Late Equalizer',[5530,71,41],[1760,44,8],[2205,138,2]],
 ['Parlay Pirate',[4980,57,39],[1520,38,6],[410,27,1]],
 ['Free Kick Fiona',[4410,62,36],[1390,36,7],[655,44,1]],
 ['Tiki Taka Tina',[3875,49,34],[1188,31,6],[-180,-15,1]],
 ['Halftime Hodler',[3320,41,30],[1040,27,5],[290,21,1]],
 ['Back Post Bandit',[2945,38,28],[910,24,5],[515,36,1]],
 ['Golden Boot Goose',[2610,33,27],[805,22,4],[-95,-9,1]],
 ['Sir Bets-a-Lot',[2290,29,31],[712,19,6],[180,14,1]],
 ['Kickoff Kenji',[1985,26,22],[640,17,4],[360,29,1]],
 ['Volley Valkyrie',[1720,24,20],[585,16,3],null],
 ['Clean Sheet Clara',[1455,21,19],[512,14,4],[140,12,1]],
 ['Liquidity Larry',[1210,17,24],[455,12,5],[-260,-31,1]],
 ['Long Ball Lars',[995,14,16],[390,11,3],null],
 ['Hat-trick Hans',[812,12,15],[318,9,3],[95,8,1]],
 ['Corner Flag Carl',[640,9,14],[260,8,2],null],
 ['Sweeper Keeper',[488,7,12],[205,6,3],[-60,-6,1]],
 ['Chip Shot Charlie',[322,5,11],[142,4,2],null],
 ['NoCapNiko',[205,3,9],[96,3,2],[45,4,1]],
 ['Underdog Ulf',[118,2,10],[-140,-5,3],null],
 ['Low Block Lou',[-215,-4,13],[-260,-9,3],null],
 ['Bench Warmer',[-480,-8,12],[-385,-13,2],[-120,-20,1]],
 ['Fade The Public',[-760,-11,17],[-410,-15,4],null],
 ['Paper Hands Pete',[-1190,-17,18],[-655,-22,4],[-210,-35,1]],
 ['VAR Victim',[-1640,-23,15],[-720,-28,3],null],
 ['Moon Mission 9',[-2215,-29,21],[-980,-31,5],[-340,-42,1]],
 ['Degen Dolores',[-3080,-36,26],[-1310,-39,6],null],
 ['Penalty Miss Pablo',[-4120,-44,19],[-1650,-47,4],[-520,-58,1]],
 ['Bottom Buyer',[-5310,-51,23],[-2080,-55,5],null],
];
/** Fictional resolved markets (invented clubs). [question, outcomes, winning outcome index]. */
const MARKETS:readonly (readonly [string,readonly string[],number])[]=[
 ['Who takes the lead? · OMR 2–1 KES',['Old Mill','Kestrel','No goal'],0],
 ['Will Dunmore score before 30′? · DUN 1–2 NH',['Yes','No'],1],
 ['Will Larkfield equalize before halftime? · LAR 0–1 SIT',['Yes','No'],1],
 ['Who takes the lead? · KES 2–0 KBR',['Kestrel','Kingsbridge','No goal'],0],
 ['Will Wexley score again before FT? · WEX 1–1 ASH',['Yes','No'],1],
 ['Will North Harbour equalize before full-time? · NH 1–0 WEX',['Yes','No'],1],
 ['Who takes the lead? · PVC 0–3 OMR',['Port Vale','Old Mill','No goal'],1],
 ['Will Eastgate score before 30′? · EAS 0–2 SIT',['Yes','No'],0],
 ['Will Kingsbridge equalize before full-time? · KBR 2–2 OMR',['Yes','No'],0],
 ['Will Saint Ives Town equalize before full-time? · OMR 2–3 SIT',['Yes','No'],0],
 ['Who takes the lead? · ASH 1–3 WEX',['Ashford','Wexley FC','No goal'],1],
 ['Will Kestrel score before halftime? · EAS 3–0 KES',['Yes','No'],1],
 ['Who takes the lead? · LAR 0–2 SIT',['Larkfield','Saint Ives','No goal'],1],
 ['Will Dunmore equalize before full-time? · NH 1–1 DUN',['Yes','No'],0],
];
/** UberDegen72 resolved history: [market index, held outcome, entry USD, payout USD, days before the snapshot]. */
const OWN_HISTORY:readonly (readonly [number,number,number,number,number])[]=[
 [0,0,250,3125,1.2],[1,1,800,1424,2.1],[2,0,450,0,3.4],[3,0,1200,2688,4.6],[4,0,600,0,5.8],
 [5,1,1500,2310,9.5],[6,1,400,1640,13.2],[7,1,900,0,19.7],[8,0,2000,3560,26.1],
];
/** Biggest multiples (≥ $10 entry): [trader name, market index, outcome, entry USD, payout USD, in last 7 days]. */
const MULTIPLES:readonly (readonly [string,number,number,number,number,boolean])[]=[
 ['Kekius Maximus',9,0,120,2316,true],['UberDegen69',8,0,500,8450,false],['Offside Oracle',7,0,40,580,true],
 ['Harry Bölz',13,0,75,832.5,false],['Nutmeg Ned',12,1,30,294,true],['Wen Lambo',10,1,60,510,false],['Late Equalizer',11,1,25,180,true],
];
const MICRO=1_000_000n,EPOCH=30n,TTL=300n,DAY=86_400;
const micro=(usd:number):bigint=>BigInt(Math.round(usd*100))*10_000n;
const hex=(value:bigint|number,width:number)=>BigInt(value).toString(16).padStart(width,'0');
const coverage=():FinancialPage['coverage']=>({source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:[]});
function traderWallet(index:number):string{const bytes=new Uint8Array(32).fill(9);bytes[0]=index;bytes[1]=0xf3;return getAddressDecoder().decode(bytes);}
function leaderRow(wallet:string,profit:bigint,gross:bigint,resolved:number):FinancialRow{
 const entitlement=gross+profit,cashback=gross/200n;
 return {kind:'leaderboard',wallet,market:null,source_id:null,fixture_id:null,status:null,terminal_time:null,availability:'available',unknown_reasons:[],
  gross:gross.toString(),profit:profit.toString(),roi:{numerator:profit.toString(),denominator:gross.toString()},resolved_count:String(resolved),
  void_refunded_volume:'0',buy_count:String(resolved+Math.floor(resolved/3)),winnings:(entitlement-cashback).toString(),cashback:cashback.toString(),
  entitlement:entitlement.toString(),paid:entitlement.toString(),claimable:'0',refund:'0',referral:null};
}
/** operator 2026-10-14 round 3: Volume is the total traded volume (every buy: resolved, open and lost), not the
 * resolved entry. Deterministic per trader: 8–30× the resolved entry, floored at ~14–16× |profit| so Volume ≫ Profit
 * for every row (UberDegen69 · 7 days: +$38,420 profit, ~$611k volume). ROI keeps profit ÷ resolved entry. */
function volumeUsd(entryUsd:number,profitUsd:number,resolved:number,index:number,pick:number):number{
 const k=8+((index*7+pick*5)%23),f=15.8-(index%4)*0.7;
 return Math.round(Math.max(entryUsd*k,Math.abs(profitUsd)*f)+resolved*137.5);
}
function statRow(wallet:string,[profitUsd,roiPct,resolved]:Stat):FinancialRow{
 const profit=micro(profitUsd),gross=(profit<0n?-profit:profit)*100n/BigInt(Math.abs(roiPct));
 return leaderRow(wallet,profit,gross,resolved);
}
/** Exact, varied MODEL allocations: cumulative division keeps every atomic remainder. */
function allocate(total:bigint,weights:readonly bigint[]):bigint[]{
 const denominator=weights.reduce((sum,weight)=>sum+weight,0n),cent=10_000n,cents=total/cent,remainder=total%cent;let through=0n,previous=0n;
 // Use readable cents for illustrative trades; retain the exact atomic remainder in the final trade.
 return weights.map((weight,index)=>{through+=weight;const next=cents*through/denominator*cent,value=next-previous;previous=next;return value+(index===weights.length-1?remainder:0n);});
}
type ModelSettlement=Readonly<{gross:bigint;profit:bigint;cashback:bigint;age:number}>;
/** Reconcile the last week and its older remainder independently, so all-time contains the identical recent rows.
 * Both wins and losses are fictional; allocations preserve each configured period total and production accounting. */
function settlements(gross:bigint,profit:bigint,cashback:bigint,count:number,recent:boolean,seed:number):ModelSettlement[]{
 if(count<2||gross<=0n||gross+profit<=cashback)throw Error('Inconsistent MODEL settlement bucket');
 const losses=Math.max(1,Math.floor(count/3)),wins=count-losses;
 // Deterministic sessions vary in size and spacing. Losses consume real fixture entry,
 // so even a high-ROI profile can dip without inventing PnL outside its history.
 const sample=(index:number,salt:number)=>{
  let value=Math.imul(seed+1,0x9e3779b1)^Math.imul(index+1,0x85ebca6b)^salt;
  value=Math.imul(value^(value>>>16),0x7feb352d);return (value^(value>>>15))>>>0;
 };
 const weights=(length:number,salt:number)=>Array.from({length},(_value,index)=>BigInt(1+(sample(index,salt)%23)**3));
 const lostGross=profit<0n?-profit+(gross+profit)*3n/4n:gross*3n/4n;
 // Losing sessions arrive in short runs, with session budgets independent of win sizes.
 const lossWeights=Array.from({length:losses},(_value,index)=>BigInt(1+(sample(Math.floor(index/3),13)%7)**3));
 const losingSlots=new Set<number>(),lossGroups=Math.ceil(losses/3);
 for(let group=0;group<lossGroups;group++){
  const start=Math.floor((group+1)*count/(lossGroups+1));
  for(let offset=0;offset<Math.min(3,losses-group*3);offset++)losingSlots.add(start+offset);
 }
 const entryWeights=Array.from({length:wins},(_value,index)=>BigInt(2+sample(index,3)%11));
 const lossEntry=allocate(lostGross,lossWeights),winEntry=allocate(gross-lostGross,entryWeights);
 const winProfit=allocate(profit+lostGross,weights(wins,5));
 const winPayout=winEntry.map((entry,index)=>entry+winProfit[index]!);
 const winCashback=allocate(cashback,winPayout),gaps=Array.from({length:count},(_value,index)=>1+(sample(index,17)%17)**3);
 const span=gaps.reduce((sum,gap)=>sum+gap,0);let loss=0,win=0,elapsed=0;
 return Array.from({length:count},(_value,index)=>{
  const losing=losingSlots.has(index),at=losing?loss++:win++;
  const age=Math.round(((recent?.35:8)+(recent?6.2:103)*elapsed/span)*DAY);elapsed+=gaps[index]!;
  return {gross:losing?lossEntry[at]!:winEntry[at]!,profit:losing?-lossEntry[at]!:winProfit[at]!,cashback:losing?0n:winCashback[at]!,
   age};
 });
}
export type ModelSocialOptions=Readonly<{wallet:string;endpoint:string;genesis:string;base:typeof fetch;now?:()=>number}>;
export type ModelSocial=Readonly<{fetch:typeof fetch;model:SocialModel;wallets:readonly string[]}>;
/** Builds the MODEL social port; `base` keeps answering every route this dataset does not own. */
export async function createModelSocial({wallet,endpoint,genesis,base,now=()=>Date.now()}:ModelSocialOptions):Promise<ModelSocial>{
 const wallets=TRADERS.map((_trader,index)=>traderWallet(index+1));
 const names=new Map<string,string>(TRADERS.map(([name],index)=>[wallets[index]!,name]));names.set(wallet,MODEL_PROFILE_NAME);
 const byName=new Map([...names].map(([address,name])=>[name,address]));
 const marketIds=MARKETS.map((_market,index)=>'f3'+hex(index+1,62));
 const pdas=await Promise.all(marketIds.map(async id=>(await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from(id.match(/../g)!,pair=>parseInt(pair,16))]}))[0]));
 const labels=new Map<string,SocialMarketLabel>(MARKETS.map(([question,outcomes],index)=>[marketIds[index]!,Object.freeze({question,outcomes})]));
 const identity=new Map<string,number>([[wallet,0],...wallets.map((address,index)=>[address,index+1] as const)]);
 const epochOf=()=>BigInt(Math.floor(now()/1000))/EPOCH;
 const clock=(epoch:bigint)=>({asOf:epoch*EPOCH,expires:epoch*EPOCH+TTL});
 const snapshotId=(epoch:bigint,root:number)=>hex(epoch,32)+hex(root,32);
 const histories=new Map<string,Promise<readonly Readonly<{row:AnalyticsPositionRow;age:number}>[]>>();
 /** Derive only the opened trader's fictional public markets; no eager work or live source is needed. */
 function traderHistory(subject:string):Promise<readonly Readonly<{row:AnalyticsPositionRow;age:number}>[]>{
  const cached=histories.get(subject);if(cached)return cached;
  const index=wallets.indexOf(subject),trader=TRADERS[index]!,week=statRow(subject,trader[2]),all=statRow(subject,trader[1]);
  const recent=settlements(BigInt(week.gross!),BigInt(week.profit!),BigInt(week.cashback!),Number(week.resolved_count),true,index);
  const older=settlements(BigInt(all.gross!)-BigInt(week.gross!),BigInt(all.profit!)-BigInt(week.profit!),BigInt(all.cashback!)-BigInt(week.cashback!),Number(all.resolved_count)-Number(week.resolved_count),false,index+1);
  const pending=Promise.all([...recent,...older].map(async({gross,profit,cashback,age},position)=>{
   const id='f4'+hex(index+1,4)+hex(position+1,58),template=MARKETS[(index*3+position)%MARKETS.length]!,[question,outcomes,winner]=template;
   const held=profit>0n?winner:(winner+1)%outcomes.length,entitlement=gross+profit;
   const [market]=await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from(id.match(/../g)!,pair=>parseInt(pair,16))]});
   labels.set(id,Object.freeze({question,outcomes}));
   const row:AnalyticsPositionRow={kind:'position',wallet:subject,market,market_id:id,terms_hash:'a'.repeat(64),source_id:'7',fixture_id:String(920000+index*1000+position),status:'resolved',
    availability:'available',unknown_reasons:[],gross_micro:gross.toString(),buy_count:'1',
    outcomes:outcomes.map((_label,outcome)=>({outcome_id:String(outcome),shares_q64:outcome===held?(gross*(1n<<64n)/MICRO).toString():'0',entry_gross_micro:outcome===held?gross.toString():'0',average_entry:null,
     current_price_q64:null,price_as_of_slot:null,price_as_of_unix:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable',unknown_reasons:['terminal_lifecycle']})),
    indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,
    terminal_time:null,winnings_micro:(entitlement-cashback).toString(),cashback_micro:cashback.toString(),entitlement_micro:entitlement.toString(),profit_micro:profit.toString(),
    roi:{numerator:profit.toString(),denominator:gross.toString()},result_multiple:{numerator:entitlement.toString(),denominator:gross.toString()},refund_micro:'0',paid_micro:entitlement.toString(),claimable_micro:'0'};
   return {row,age};
  }));
  histories.set(subject,pending);return pending;
 }
 async function traderRows(subject:string,asOf:bigint,period:string):Promise<AnalyticsPositionRow[]>{
  if(period.startsWith('match:'))return [];
  return (await traderHistory(subject)).filter(({age})=>period!=='7d'||age<=7*DAY).map(({row,age})=>({...row,terminal_time:(asOf-BigInt(age)).toString()}))
   .sort((a,b)=>{const x=BigInt(a.gross_micro!),y=BigInt(b.gross_micro!);return x>y?-1:x<y?1:a.market_id<b.market_id?-1:a.market_id>b.market_id?1:0;});
 }
 function ownRows(asOf:bigint,period:string):AnalyticsRow[]{
  if(period.startsWith('match:'))return [];
  return OWN_HISTORY.flatMap(([market,outcome,entryUsd,payoutUsd,days])=>{
   const terminal=asOf-BigInt(Math.round(days*DAY));if(period==='7d'&&days>7)return [];
   const gross=micro(entryUsd),entitlement=micro(payoutUsd),profit=entitlement-gross,id=marketIds[market]!,count=MARKETS[market]![1].length;
   const row={kind:'position',wallet,market:pdas[market]!,market_id:id,terms_hash:'a'.repeat(64),source_id:'7',fixture_id:String(9100+market),status:'resolved',
    availability:'available',unknown_reasons:[],gross_micro:gross.toString(),buy_count:'1',
    outcomes:Array.from({length:count},(_value,index)=>({outcome_id:String(index),shares_q64:'0',entry_gross_micro:index===outcome?gross.toString():'0',average_entry:null,current_price_q64:null,price_as_of_slot:null,price_as_of_unix:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable',unknown_reasons:['terminal_lifecycle']})),
    indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,
    terminal_time:terminal.toString(),winnings_micro:entitlement.toString(),cashback_micro:'0',entitlement_micro:entitlement.toString(),profit_micro:profit.toString(),
    roi:{numerator:profit.toString(),denominator:gross.toString()},result_multiple:{numerator:entitlement.toString(),denominator:gross.toString()},
    refund_micro:'0',paid_micro:entitlement.toString(),claimable_micro:'0'};
   return [row as AnalyticsRow];
  }).sort((a,b)=>{const x=BigInt((a as {gross_micro:string}).gross_micro),y=BigInt((b as {gross_micro:string}).gross_micro);return x>y?-1:x<y?1:0;});
 }
 function ownSummary(period:string):FinancialRow|null{
  const rows=ownRows(0n,period) as {gross_micro:string;profit_micro:string}[];if(!rows.length)return null;
  const gross=rows.reduce((sum,row)=>sum+BigInt(row.gross_micro),0n),profit=rows.reduce((sum,row)=>sum+BigInt(row.profit_micro),0n);
  return leaderRow(wallet,profit,gross,rows.length);
 }
 function ranking(period:Period,metric:'profit'|'roi'):FinancialRow[]{
  const pick=period==='7d'?2:period==='all-time'?1:3;
  const rows=TRADERS.flatMap((trader,index)=>{const stat=trader[pick] as Stat|null;return stat?[statRow(wallets[index]!,stat)]:[];});
  const own=ownSummary(period==='match'?'match:':period);if(own)rows.push(own);
  const order=(a:FinancialRow,b:FinancialRow)=>{
   const x=metric==='profit'?BigInt(a.profit!):BigInt(a.roi!.numerator)*BigInt(b.roi!.denominator),y=metric==='profit'?BigInt(b.profit!):BigInt(b.roi!.numerator)*BigInt(a.roi!.denominator);
   return x>y?-1:x<y?1:a.wallet<b.wallet?-1:a.wallet>b.wallet?1:0;
  };
  return rows.sort(order);
 }
 function wirePeriod(url:URL):string{const period=url.searchParams.get('period')??'7d';return period==='match'?`match:${url.searchParams.get('source_id')}:${url.searchParams.get('fixture_id')}`:period;}
 function leaderboard(url:URL):FinancialPage{
  const period=(url.searchParams.get('period')??'7d') as Period,metric=url.searchParams.get('metric')==='roi'?'roi':'profit',epoch=epochOf(),{asOf,expires}=clock(epoch);
  const rows=ranking(period,metric).slice(0,100);
  return {version:'1',snapshot_id:snapshotId(epoch,0xffff),period:wirePeriod(url),metric,as_of:'42',as_of_unix:asOf.toString(),commitment:'finalized',availability:'available',coverage:coverage(),
   units:{amount:'usdc_atomic',roi:'ratio',terminal_time:'unix_seconds_utc'},rows,total_rows:String(rows.length),excluded_wallets:'0',next_cursor:null,expires_at:expires.toString()};
 }
 async function walletAnalytics(subject:string,url:URL):Promise<WalletAnalyticsSnapshot>{
  const root=identity.get(subject)!,pinned=url.searchParams.get('snapshot'),epoch=pinned&&/^[0-9a-f]{64}$/.test(pinned)?BigInt('0x'+pinned.slice(0,32)):epochOf(),{asOf,expires}=clock(epoch);
  const view=url.searchParams.get('view') as WalletAnalyticsSnapshot['view'],period=wirePeriod(url);
  let rows:AnalyticsRow[]=[];
  if(view==='history')rows=subject===wallet?ownRows(asOf,period):await traderRows(subject,asOf,period);
  else if(view==='summary'){
   const source=subject===wallet?ownSummary(period):(()=>{const index=wallets.indexOf(subject),stat=TRADERS[index]![period==='7d'?2:period==='all-time'?1:3] as Stat|null;return stat?statRow(subject,stat):null;})();
   rows=[{kind:'summary',wallet:subject,availability:'available',unknown_reasons:[],gross_micro:source?.gross??'0',profit_micro:source?.profit??'0',roi:source?.roi??null,resolved_count:source?.resolved_count??'0',void_refunded_volume_micro:'0'}];
  }
  // Preserve SDK pagination (the largest existing headline is 212 resolved markets).
  const total=rows.length,limit=Number(url.searchParams.get('limit')??50),cursor=url.searchParams.get('cursor');
  const offset=cursor&&/^[0-9a-f]{64}$/.test(cursor)?Number(BigInt('0x'+cursor)):0;
  return {schema_version:1,snapshot_id:snapshotId(epoch,root),expires_at:expires.toString(),binding:{genesis,program:FLASHPOINT_MARKET_PROGRAM_ADDRESS,wallet:subject,market:null,market_id:null,terms_hash:null,outcome_ids:[]},
   view,period,metric:null,outcome:null,as_of:'42',as_of_unix:asOf.toString(),commitment:'finalized',availability:'available',coverage:coverage(),rows:rows.slice(offset,offset+limit),total_rows:String(total),next_cursor:offset+limit<total?hex(offset+limit,64):null};
 }
 function multiples(period:Period):MarketAnalyticsCollection|null{
  const asOf=clock(epochOf()).asOf;
  const rows=MULTIPLES.filter(entry=>period==='all-time'||period==='7d'&&entry[5]||period==='match'&&false).map(([name,market,outcome,entryUsd,payoutUsd],index)=>{
   const gross=micro(entryUsd),entitlement=micro(payoutUsd),profit=entitlement-gross,owner=byName.get(name)!;
   return {kind:'result',wallet:owner,market:pdas[market]!,market_id:marketIds[market]!,terms_hash:'a'.repeat(64),source_id:'7',fixture_id:String(9100+market),status:'resolved',availability:'available',unknown_reasons:[],
    gross_micro:gross.toString(),buy_count:'1',outcomes:[{outcome_id:String(outcome)}],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:String(asOf-BigInt((index+1)*DAY)),
    winnings_micro:entitlement.toString(),cashback_micro:'0',entitlement_micro:entitlement.toString(),profit_micro:profit.toString(),roi:{numerator:profit.toString(),denominator:gross.toString()},
    result_multiple:{numerator:entitlement.toString(),denominator:gross.toString()},refund_micro:'0',paid_micro:entitlement.toString(),claimable_micro:'0',indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle']} as unknown as AnalyticsRow;
  });
  // Own MODEL multiple (same position as the profile history's 12.5× win).
  if(period!=='match'){const own=ownRows(asOf,'all-time').find(row=>(row as {market_id:string}).market_id===marketIds[0]);if(own)rows.push({...own,kind:'result'} as AnalyticsRow);}
  const page={schema_version:1,view:'results',period:period==='match'?'match:':period,metric:'multiple',availability:'available',coverage:coverage(),rows,total_rows:String(rows.length),next_cursor:null} as unknown as MarketAnalyticsSnapshot;
  return {page,rows};
 }
 const route:typeof fetch=async(input,init)=>{
  const url=new URL(input instanceof Request?input.url:String(input)),path=url.pathname;
  if(url.origin!==endpoint||(init?.method??'GET')!=='GET')return base(input,init);
  if(path==='/v1/leaderboard')return Response.json(leaderboard(url));
  // main reads wallet analytics through the SDK v2 route (readWalletAnalyticsV2); the MODEL rows are the same, re-labelled v2.
  const analytics=/^\/v([12])\/wallet-analytics\/([1-9A-HJ-NP-Za-km-z]{32,44})$/.exec(path);
  if(analytics&&identity.has(analytics[2]!)){const value=await walletAnalytics(analytics[2]!,url);return Response.json(analytics[1]==='2'?{...value,schema_version:2,model_version:2}:value);}
  const profile=/^\/v1\/profiles\/([1-9A-HJ-NP-Za-km-z]{32,44})$/.exec(path);
  if(profile&&identity.has(profile[1]!)&&profile[1]!==wallet)return Response.json({schema_version:2,wallet:profile[1],display_name:names.get(profile[1]!)!,version:'1',x_link:null});
  if(path==='/v1/profiles/'+wallet||path==='/v1/profile'){
   // The owner keeps the shared edit flow; an unnamed MODEL profile defaults to UberDegen72.
   const response=await base(input,init);if(!response.ok)return response;
   const value=await response.json() as {display_name:string|null};return Response.json({...value,display_name:value.display_name??MODEL_PROFILE_NAME});
  }
  return base(input,init);
 };
 function volume(subject:string,period:FinancialPeriod):string|null{
  const pick=period==='7d'?2:period==='all-time'?1:3;
  if(subject===wallet){
   const own=ownSummary(period==='match'?'match:':period);if(!own)return null;
   const entry=Number(BigInt(own.gross!))/1e6,profit=Number(BigInt(own.profit!))/1e6;
   return micro(Math.round(Math.max(entry*12,Math.abs(profit)*14.2)+Number(own.resolved_count)*137.5)).toString();
  }
  const index=wallets.indexOf(subject),stat=index<0?null:TRADERS[index]![pick] as Stat|null;if(!stat)return null;
  const [profitUsd,roiPct,resolved]=stat;
  return micro(volumeUsd(Math.abs(profitUsd)*100/Math.abs(roiPct),profitUsd,resolved,index,pick)).toString();
 }
 const model:SocialModel=Object.freeze({notice:MODEL_SOCIAL_NOTICE,names,marketLabel:(marketId:string)=>labels.get(marketId)??null,multiples,volume});
 return Object.freeze({fetch:route,model,wallets});
}
