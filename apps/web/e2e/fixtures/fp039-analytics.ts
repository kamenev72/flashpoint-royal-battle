/** MODEL analytics only: full chart history, committed activity/positions. */
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS,type AnalyticsHistoryRow,type AnalyticsPositionRow,type AnalyticsRow,type ApiEndpoint,type MarketAnalyticsSnapshot} from '@flashpoint/client';
import {getAddressDecoder} from '@solana/kit';
import type {QueryClient} from '@tanstack/react-query';
import type {MarketAnalyticsCollection,MarketAnalyticsData} from '../../src/api/market-queries';
import {ANALYTICS_ENDPOINT,KICKOFF_UNIX,MODEL_GENESIS,RESULT_MIN_GROSS,WALLET} from './fp039-constants';
import {settlePosition,type Settlement} from './fp039-curve';
import type {EnginePort} from './fp039-engine-port';
import type {ModelSeed} from './fp039-seed';
import {tickSecond,type HistoryEvent,type MarketState,type TimelineState} from './fp039-timeline';
export type ModelAnalytics=Readonly<{history:(marketId:string)=>MarketAnalyticsCollection;dataAt:(marketId:string,stop:number,tick?:number)=>MarketAnalyticsData;queryKeyFor:(marketId:string)=>readonly unknown[];refresh:(client:QueryClient,selectedMarketId:string|null,stop:number,tick?:number)=>number}>;
type Holding={wallet:string;shares:bigint[];gross:bigint[];buys:number;cashback:bigint};
type StateCache={history:Map<string,MarketAnalyticsCollection>;data:Map<string,Map<string,MarketAnalyticsData>>};
const decoder=getAddressDecoder(),holders=new Map<number,string>();
/** operator 2026-10-14 round 2: ids < 216 keep the uniform fill(40+id) wallet; the retail pool (ids up to MODEL_BUYERS)
 * uses fill(7) with the id little-endian in bytes 0–1 — distinct from every uniform fill (WALLET, MODEL_GENESIS). */
function holderBytes(index:number):Uint8Array{if(index<216)return new Uint8Array(32).fill(40+index);const bytes=new Uint8Array(32).fill(7);bytes[0]=index&255;bytes[1]=index>>8;return bytes;}
function buyer(event:HistoryEvent):string|null{
 if(event.kind==='created')return null;if(event.actor==='user')return WALLET;
 const index=event.buyer!;if(!holders.has(index))holders.set(index,decoder.decode(holderBytes(index)));return holders.get(index)!;
}
const bigOrder=(a:bigint,b:bigint)=>a>b?-1:a<b?1:0;
export function createModelAnalytics({port,seed,sessionStartUnix,marketsEndpoint}:Readonly<{port:EnginePort;seed:ModelSeed;sessionStartUnix:bigint;marketsEndpoint?:ApiEndpoint}>):ModelAnalytics{
 const caches=new WeakMap<TimelineState,StateCache>();
 function cache(state:TimelineState):StateCache{let found=caches.get(state);if(!found){found={history:new Map(),data:new Map()};caches.set(state,found);}return found;}
 function spec(marketId:string):string{const key=seed.specOf.get(marketId);if(!key)throw Error('MODEL analytics market unknown');return key;}
 function collection(key:string,view:MarketAnalyticsSnapshot['view'],rows:readonly AnalyticsRow[],outcome:string|null=null,metric:MarketAnalyticsSnapshot['metric']=null):MarketAnalyticsCollection{
  const marketId=seed.ids.get(key)!,terms=seed.terms.get(key)!;
  const page:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:seed.analyticsSnapshotIds.get(key)!,expires_at:String(sessionStartUnix+43200n),binding:{genesis:MODEL_GENESIS,program:FLASHPOINT_MARKET_PROGRAM_ADDRESS,wallet:null,market:seed.accounts.get(key)!,market_id:marketId,terms_hash:terms.termsHash,outcome_ids:terms.outcomes.map(o=>String(o.index))},view,period:'all-time',metric,as_of:'1000000',as_of_unix:String(KICKOFF_UNIX+6000n),commitment:'finalized',availability:'available',coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'1000000',census_slot:'1000000',intervals:[{from:'0',to:'1000000'}],unknown_reasons:[]},rows:rows.slice(0,100),total_rows:String(rows.length),next_cursor:null,outcome};
  return Object.freeze({page,rows:Object.freeze([...rows])});
 }
 function historyFor(state:TimelineState,key:string):MarketAnalyticsCollection{
  const store=cache(state);if(store.history.has(key))return store.history.get(key)!;
  const rows:AnalyticsHistoryRow[]=state.history(key).map(event=>({kind:'history',market:seed.accounts.get(key)!,market_id:seed.ids.get(key)!,terms_hash:seed.terms.get(key)!.termsHash,causal_id:{slot:String(event.stop),outer_index:event.kind==='created'?'0':event.actor==='user'?'2':'1',block_ordinal:event.kind==='created'?'0':String(event.ordinal),inner_ordinal:'0'},event_kind:event.kind==='created'?'MarketCreated':'Bought',block_time:String(KICKOFF_UNIX+BigInt(event.second)),authority:buyer(event),gross_micro:event.kind==='buy'?String(event.gross):null,shares_q64:event.kind==='buy'?String(event.shares):null,stored_p_q64:String(event.pAfterQ64),availability:'available',unknown_reasons:[],outcome_id:String(event.outcome)}));
  rows.sort((a,b)=>{const seconds=BigInt(a.block_time!)-BigInt(b.block_time!);if(seconds!==0n)return seconds<0n?-1:1;const outer=Number(a.causal_id.outer_index)-Number(b.causal_id.outer_index);if(outer)return outer;return bigOrder(BigInt(b.causal_id.block_ordinal),BigInt(a.causal_id.block_ordinal));});
  const result=collection(key,'history',rows);store.history.set(key,result);return result;
 }
 function positionRow(state:TimelineState,key:string,stop:number,tick:number,holding:Holding,model:MarketState):AnalyticsPositionRow{
  const gross=holding.gross.reduce((n,v)=>n+v,0n),terminal=model.result!==null,position=holding.wallet===WALLET?state.position(key,stop,tick):null;
  const settlement:Settlement|null=terminal?holding.wallet===WALLET?position!.settlement:settlePosition(model.result!,{shares:holding.shares,grossPaid:gross,cashbackAccrued:holding.cashback}):null;
  const outcomes=holding.shares.map((shares,index)=>{
   const entry=holding.gross[index],value=shares*model.outcomes[index].p*1000000n/(1n<<128n);
   return {outcome_id:String(index),shares_q64:String(shares),entry_gross_micro:String(entry),average_entry:shares>0n?{gross_micro:String(entry),shares_q64:String(shares)}:null,current_price_q64:terminal?null:String(model.outcomes[index].p),price_as_of_slot:terminal?null:String(stop),price_as_of_unix:terminal?null:String(KICKOFF_UNIX+BigInt(state.stops[stop].minute*60)),indicative_curve_value_micro:terminal?null:String(value),reference_change_num:terminal||entry===0n?null:String(value-entry),reference_change_den_micro:terminal||entry===0n?null:String(entry),availability:terminal?'unavailable' as const:'available' as const,unknown_reasons:terminal?['terminal_lifecycle']:[]};
  });
  const value=terminal?null:outcomes.reduce((n,o)=>n+BigInt(o.indicative_curve_value_micro!),0n),entitlement=settlement?.total??null,refund=settlement?.kind==='refund',profit=entitlement===null?null:refund?0n:entitlement-gross,plan=state.markets.find(m=>m.key===key)!;
  return {kind:'position',wallet:holding.wallet,market:seed.accounts.get(key)!,market_id:seed.ids.get(key)!,terms_hash:seed.terms.get(key)!.termsHash,source_id:String(seed.base.source_id),fixture_id:seed.base.fixture_id,status:model.status as 'open'|'paused'|'resolved'|'void',availability:'available',unknown_reasons:[],gross_micro:String(gross),buy_count:String(holding.buys),outcomes,indicative_availability:terminal?'unavailable':'available',indicative_unknown_reasons:terminal?['terminal_lifecycle']:[],indicative_curve_value_micro:value===null?null:String(value),reference_change_num:value===null?null:String(value-gross),reference_change_den_micro:value===null?null:String(gross),terminal_time:terminal?String(KICKOFF_UNIX+BigInt(state.stops[plan.settleStop!].minute*60)):null,winnings_micro:settlement?String(settlement.winnings):null,cashback_micro:settlement?String(settlement.cashback):null,entitlement_micro:entitlement===null?null:String(entitlement),profit_micro:profit===null?null:String(profit),roi:profit===null||refund?null:{numerator:String(profit),denominator:String(gross)},result_multiple:entitlement===null||refund?null:{numerator:String(entitlement),denominator:String(gross)},refund_micro:settlement?String(settlement.refund):null,paid_micro:terminal?'0':null,claimable_micro:entitlement===null?null:String(entitlement)};
 }
 function dataAt(marketId:string,stop:number,tick=0):MarketAnalyticsData{
  const state=port.current(),key=spec(marketId),model=state.market(key,stop,tick);if(model.status==='unborn')throw Error('MODEL analytics market not born');
  // Settled markets cannot receive more fills; their immutable final analytics needs one snapshot.
  if(model.status==='resolved'||model.status==='void'){const end=state.markets.find(m=>m.key===key)!.settleStop;if(end!==null&&end<stop){stop=end;tick=0;}}
  const store=cache(state);let recent=store.data.get(key);if(!recent){recent=new Map();store.data.set(key,recent);}const slot=stop+':'+tick,cached=recent.get(slot);if(cached){recent.delete(slot);recent.set(slot,cached);return cached;}
  // Activity shows the buys up to the stop or sub-minute tick on screen (same cut-off as the visible history).
  const cutoff=KICKOFF_UNIX+BigInt(tickSecond(state.stops[stop]!,tick)),history=historyFor(state,key),visible=state.visibleHistory(key,stop,tick),positions=new Map<string,Holding>();
  for(const event of visible){if(event.kind!=='buy')continue;const wallet=buyer(event)!;let holding=positions.get(wallet);if(!holding){holding={wallet,shares:model.outcomes.map(()=>0n),gross:model.outcomes.map(()=>0n),buys:0,cashback:0n};positions.set(wallet,holding);}holding.shares[event.outcome]+=event.shares;holding.gross[event.outcome]+=event.gross;holding.buys++;}
  const own=positions.get(WALLET);if(own)own.cashback=state.position(key,stop,tick)!.cashbackAccrued;
  const all=[...positions.values()].map(h=>positionRow(state,key,stop,tick,h,model)).sort((a,b)=>a.wallet===WALLET?-1:b.wallet===WALLET?1:bigOrder(BigInt(a.gross_micro!),BigInt(b.gross_micro!)));
  const positionRows=all.filter(row=>row.wallet===WALLET).concat(all.filter(row=>row.wallet!==WALLET).slice(0,12));
  const activity=(history.rows as readonly AnalyticsHistoryRow[]).filter(row=>row.event_kind==='Bought'&&BigInt(row.block_time!)<=cutoff).map(row=>({...row,kind:'activity' as const}));
  const results=all.filter(row=>row.status==='resolved'||row.status==='void').map(row=>({...row,kind:'result' as const}));
  const names=new Map<string,string|null>([[WALLET,null]]);for(const event of visible){if(event.actor==='model'&&event.kind==='buy')names.set(buyer(event)!,'MODEL trader '+(event.buyer!+1));}
  const data:MarketAnalyticsData=Object.freeze({history,positions:collection(key,'positions',positionRows),activity:collection(key,'activity',activity),holdersByOutcome:new Map(model.outcomes.map((_o,index)=>[index,collection(key,'holders',all.filter(row=>BigInt(row.outcomes[index].shares_q64!)>0n).sort((a,b)=>bigOrder(BigInt(a.outcomes[index].shares_q64!),BigInt(b.outcomes[index].shares_q64!))).slice(0,20),String(index))])),multiples:collection(key,'results',results.filter(row=>row.status==='resolved'&&BigInt(row.gross_micro!)>=RESULT_MIN_GROSS),null,'multiple'),profits:collection(key,'results',results,null,'profit'),names,metadataUnavailable:Object.freeze([]),metadataLimited:false});
  recent.set(slot,data);if(recent.size>2)recent.delete(recent.keys().next().value!);return data;
 }
 function queryKeyFor(marketId:string):readonly unknown[]{const key=spec(marketId),terms=seed.terms.get(key)!;return ['market-analytics',ANALYTICS_ENDPOINT,marketId,terms.termsHash,terms.outcomes.map(o=>o.index),0,null,null];}
 function refresh(client:QueryClient,selectedMarketId:string|null,stop:number,tick=0):number{
  if(selectedMarketId===null)return 0;
  const marketKey=seed.specOf.get(selectedMarketId),state=port.current();
  if(!marketKey||!state.existing(stop).includes(marketKey))return 0;
  const terms=seed.terms.get(marketKey)!,outcomes=terms.outcomes.map(item=>item.index);
  const matches=(key:readonly unknown[]):boolean=>{
   const indexed=key[4];
   return key.length===8&&key[0]==='market-analytics'&&(key[1]===ANALYTICS_ENDPOINT||marketsEndpoint!==undefined&&key[1]===marketsEndpoint)&&key[2]===selectedMarketId&&key[3]===terms.termsHash&&Array.isArray(indexed)&&indexed.length===outcomes.length&&outcomes.every((outcome,index)=>indexed[index]===outcome)&&outcomes.includes(key[5] as number)&&key[6]===null&&key[7]===null;
  };
  const cached=client.getQueryCache().findAll({queryKey:['market-analytics']}).filter(query=>matches(query.queryKey)),canonical=queryKeyFor(selectedMarketId),data=dataAt(selectedMarketId,stop,tick);let updates=0;
  for(const query of cached)if(query.state.data!==data){client.setQueryData(query.queryKey,data);updates++;}
  if(client.getQueryData(canonical)===undefined){client.setQueryData(canonical,data);updates++;}
  return updates;
 }
 return Object.freeze({history:(marketId:string)=>historyFor(port.current(),spec(marketId)),dataAt,queryKeyFor,refresh});
}
