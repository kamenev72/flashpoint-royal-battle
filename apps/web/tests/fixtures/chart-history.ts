import type {AnalyticsHistoryRow,MarketAnalyticsSnapshot} from '@flashpoint/client';
import {formatSharesQ64} from '../../src/display/format';
export const marketId='a'.repeat(64),termsHash='b'.repeat(64),market='1'.repeat(32),wallet='2'.repeat(32),q64=1n<<64n;
export const outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
export function point(slot:number,price:bigint|null,extra:Partial<AnalyticsHistoryRow>={}):AnalyticsHistoryRow{return {kind:'history',market,market_id:marketId,terms_hash:termsHash,outcome_id:'0',causal_id:{slot:String(slot),block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:'Bought',block_time:null,stored_p_q64:price?.toString()??null,authority:null,gross_micro:null,shares_q64:null,availability:price===null?'unavailable':'available',unknown_reasons:price===null?['missing_price']:[],...extra};}
export function history(rows:AnalyticsHistoryRow[]){const page:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:'c'.repeat(64),expires_at:'9999999999',binding:{genesis:market,program:wallet,wallet:null,market,market_id:marketId,terms_hash:termsHash,outcome_ids:['0','1']},view:'history',period:'all-time',metric:null,outcome:null,as_of:'10000',as_of_unix:null,commitment:'finalized',availability:'available',coverage:{source:'accounting_projection',complete:true,origin_admitted:true,as_of:'10000',census_slot:'10000',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};return {page,rows};}
export const K=1_700_000_000n;
export const price=(milli:bigint|number)=>(BigInt(milli)*q64+999n)/1000n;
let nextSlot=0;
export function resetTimedRows(){nextSlot=0;}
export function timedRow(second:number,outcome:number,milli:bigint|number|null,extra:Partial<AnalyticsHistoryRow>={}):AnalyticsHistoryRow{return point(++nextSlot,milli===null?null:price(milli),{block_time:String(K+BigInt(second)),outcome_id:String(outcome),...extra});}
const group=(value:string)=>value.replace(/\B(?=(\d{3})+(?!\d))/g,',');
export function exact64(p:bigint):string{const scale=10n**64n,scaled=p*scale/q64,whole=scaled/scale,tail=(scaled%scale).toString().padStart(64,'0').replace(/0+$/,'');return group(whole.toString())+(tail?'.'+tail:'');}
export function trunc3(p:bigint):string{const scaled=p*1000n/q64;return `${group((scaled/1000n).toString())}.${(scaled%1000n).toString().padStart(3,'0')}`;}
export function round3(p:bigint):string{const scaled=(p*1000n+q64/2n)/q64,whole=(scaled/1000n).toString();if(whole.length>9)return `≈ ${whole.slice(0,1)}.${whole.slice(1,4)}e${whole.length-1}`;if(p>0n&&scaled===0n)return '<0.001';return `${group(whole)}.${(scaled%1000n).toString().padStart(3,'0')}`;}
function values(row:AnalyticsHistoryRow):string[]{const result:string[]=[];if(row.stored_p_q64!==null){const p=BigInt(row.stored_p_q64);result.push(row.stored_p_q64,exact64(p),trunc3(p),round3(p),formatSharesQ64(p,3));}if(row.authority===wallet){if(row.gross_micro!==null)result.push(row.gross_micro);if(row.shares_q64!==null)result.push(row.shares_q64);}return result;}
export function forbiddenAfter(rows:readonly AnalyticsHistoryRow[],cutoffX:bigint):string[]{const past=new Set(rows.filter(row=>row.block_time!==null&&BigInt(row.block_time)<=cutoffX).flatMap(values));return [...new Set(rows.filter(row=>row.block_time!==null&&BigInt(row.block_time)>cutoffX).flatMap(values))].filter(value=>!past.has(value));}
/** Unit-aware numeric surfaces distinguish current percentages/multiples from a price. */
export function findLeaks(html:string,forbidden:readonly string[],options?:Readonly<{numericUnit:'scalar'}>):string[]{return forbidden.filter(value=>{
 const scalar=options?.numericUnit==='scalar'&&/^\d[\d,]*(?:\.\d+)?$/.test(value),prefix=scalar?'(?<![A-Za-z\\d.,×])':'(?<![\\d.,])',suffix=scalar?'(?![A-Za-z\\d.,%×′])':'(?!\\d)';
 return new RegExp(`${prefix}${value.replace(/[.*+?^${}()|[\]\\]/g,'\\$&')}${suffix}`).test(html);
});}
/** Closed MODEL money roles; every other text and every captured attribute stays in the scan. */
export const CURRENT_MONEY_SELECTORS={
 pool:'.market-question-facts > span:first-child > b',
 payout:'.your-position[data-model] .your-position-pay-figure > b',
 gain:'.your-position[data-model] .your-position-pay-sub > span:not(.your-position-delta5)',
 delta5:'.your-position[data-model] .your-position-delta5',
 ticketTokens:'.ticket-quote > div:first-child > dd',
 ticketAvg:'.ticket-quote > div:nth-child(2) > dd',
 ticketPayout:'.ticket-payout-value',
 ticketGain:'.ticket-payout-sub',
} as const;
export const CURRENT_ROI_SELECTOR='td.dt-chg > span[class^="change-"]';
export const CURRENT_QUESTION_SELECTOR='.market-question h1';
export const CURRENT_RULES_QUESTION_SELECTOR='details#terms > h3';
export const STRUCTURAL_COUNT_SELECTORS=['.ds35-mm-outcomes','.ds3-mm-prices','.results-podium','.ticket-outcomes','svg[data-point-count]','.market-chart-end'] as const;
export type DOMSurface=Readonly<{kind:'text'|'attribute';value:string;selector:string;elementId:number;parentText:string;childElementCount:number;selectorCount:number;attributeName:string|null;rowWallet?:string;rowView?:'positions'|'holders';moneyRole?:'ticket-minimum'|'ticket-impact';tabCountRole?:'positions'|'holders'|'activity';numericUnit?:'quick-usdc-amount'|'chart-event-sequence'|'trader-ordinal'|'replay-event'|'percent'|'rate';axisIndex?:number}>;
export type CurrentMoneyContext=Readonly<{frameIndex:number;committedIndex:number;expected:readonly Readonly<{selector:string;text:string;parentText?:string;childElementCount?:number}>[];question?:string|null;rulesQuestion?:string|null;minimumTokens?:string|null;impactText?:string|null;birthPhrases?:readonly string[];tabCounts?:Readonly<{positions:string|null;holders:string|null;activity:string|null}>;roi?:readonly Readonly<{wallet:string;view:'positions'|'holders';text:string}>[];axis?:readonly Readonly<{exact:string;visual:string}>[]}>;
/** Qualify only one exact engine-verified leaf; attributes retain the intrinsic numeric unit scan. */
export function findSurfaceLeaks(surfaces:readonly DOMSurface[],forbidden:readonly string[],current:CurrentMoneyContext):string[]{
 const closed=new Set<string>(Object.values(CURRENT_MONEY_SELECTORS));
 const atOrBefore=Number.isSafeInteger(current.frameIndex)&&Number.isSafeInteger(current.committedIndex)&&current.committedIndex>=0&&current.committedIndex<=current.frameIndex;
 const qualified=(surface:DOMSurface):boolean=>{
  if(surface.axisIndex!==undefined){
   const tick=current.axis?.[surface.axisIndex];if(!tick)return false;
   if(surface.selector==='text'&&surface.kind==='text'&&surface.attributeName===null)return surface.value===tick.visual&&surface.parentText===tick.visual&&surface.childElementCount===0;
   if(surface.selector==='text'&&surface.kind==='attribute'&&surface.attributeName==='aria-label')return surface.value===`${tick.exact} USDC per 1K tokens`;
   if(surface.selector==='title'&&surface.kind==='text'&&surface.attributeName===null)return surface.value===`Y axis ${tick.exact} USDC per 1K tokens`;
   return false;
  }
  if(!atOrBefore)return false;
  if(surface.kind!=='text'||surface.attributeName!==null)return false;
  if(surface.selector===CURRENT_QUESTION_SELECTOR||surface.selector===CURRENT_RULES_QUESTION_SELECTOR){const question=surface.selector===CURRENT_QUESTION_SELECTOR?current.question:current.rulesQuestion;return question!==undefined&&question!==null&&surface.selectorCount===1&&surface.childElementCount===0&&surface.value===question&&surface.parentText===question;}
  if(surface.moneyRole==='ticket-minimum'){
   const text=current.minimumTokens===undefined||current.minimumTokens===null?null:`${current.minimumTokens} tokens`;
   return text!==null&&surface.childElementCount===0&&surface.value===text&&surface.parentText===text&&surfaces.filter(item=>item.kind==='text'&&item.moneyRole==='ticket-minimum').length===1;
  }
  if(surface.moneyRole==='ticket-impact')return current.impactText!==undefined&&current.impactText!==null&&surface.childElementCount===0&&surface.value===current.impactText&&surface.parentText===current.impactText&&surfaces.filter(item=>item.kind==='text'&&item.moneyRole==='ticket-impact').length===1;
  if(surface.tabCountRole){const count=current.tabCounts?.[surface.tabCountRole];return count!==undefined&&count!==null&&surface.childElementCount===0&&surface.value===count&&surface.parentText===count&&surfaces.filter(item=>item.kind==='text'&&item.tabCountRole===surface.tabCountRole).length===1;}
  if(surface.selector===CURRENT_ROI_SELECTOR&&surface.rowWallet&&surface.rowView&&surface.childElementCount===0&&surface.parentText===surface.value){
   const matches=current.roi?.filter(item=>item.wallet===surface.rowWallet&&item.view===surface.rowView&&item.text===surface.value)??[];
   const nodes=surfaces.filter(item=>item.kind==='text'&&item.selector===CURRENT_ROI_SELECTOR&&item.rowWallet===surface.rowWallet&&item.rowView===surface.rowView);
   return matches.length===1&&nodes.length===1;
  }
  if(!closed.has(surface.selector)||surface.selectorCount!==1)return false;
  const expected=current.expected.filter(item=>item.selector===surface.selector),texts=surfaces.filter(item=>item.kind==='text'&&item.selector===surface.selector);
  return expected.length===1&&texts.filter(item=>item.value===expected[0].text).length===1&&surface.value===expected[0].text&&surface.parentText===(expected[0].parentText??expected[0].text)&&surface.childElementCount===(expected[0].childElementCount??0);
 };
 const raw=surfaces.filter(surface=>!qualified(surface)).map(surface=>{
  if(surface.selector!=='desc'||surface.kind!=='text'||!current.axis?.length)return surface;
  const phrase=`Y axis ticks: ${current.axis.map(tick=>tick.exact).join(', ')} USDC per 1K tokens.`;
  return {...surface,value:surface.value.replace(phrase,'')};
 });
 // Structural counts/indexes and quick-add USDC controls have a different numeric unit from a curve price.
 // Keep every other text/attribute, including price descriptions and financial data-*.
 const scalarRaw=raw.filter(surface=>{
  if(!/^(0|[1-9]\d*)$/.test(surface.value))return true;
  return !(surface.attributeName==='data-count'&&STRUCTURAL_COUNT_SELECTORS.slice(0,4).includes(surface.selector as typeof STRUCTURAL_COUNT_SELECTORS[number]))&&!(surface.attributeName==='data-point-count'&&surface.selector==='svg[data-point-count]')&&!(surface.attributeName==='data-replay-head'&&surface.selector==='.market-chart-end');
 });
 const numericText=scalarRaw.filter(surface=>surface.kind==='attribute'||surface.numericUnit===undefined).map(surface=>{
  let value=surface.numericUnit==='trader-ordinal'&&surface.attributeName==='title'?surface.value.replace(/^MODEL trader \d{1,9} · /,''):surface.value;
  for(const phrase of current.birthPhrases??[])value=value.replaceAll(phrase,'new markets');
  return value;
 }).join('\n'),allText=raw.map(surface=>surface.value).join('\n');
 return forbidden.filter(value=>findLeaks(/^\d[\d,]*(?:\.\d+)?$/.test(value)?numericText:allText,[value],{numericUnit:'scalar'}).length>0);
}
