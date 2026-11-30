/** Native terms are supplied by the engine; this module never encodes them. */
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS,MarketsProjectionSchema,hashBytes,verifyNativeTerms,type ImmutableTerms,type MarketsProjection} from '@flashpoint/client';
import {getProgramDerivedAddress,type Address} from '@solana/kit';
import {marketDisplay} from '../../src/display/teams';
import type {ScriptMarket} from '../../src/markets/time-control';
import {LEAD_QUESTION,MATCH_WINNER_QUESTION} from './fp039-match-script';
import type {TimelineState} from './fp039-timeline';
type ProjectionRow=MarketsProjection['markets'][number];
export type ModelSeed=Readonly<{base:MarketsProjection;rows:ReadonlyMap<string,ProjectionRow>;ids:ReadonlyMap<string,string>;specOf:ReadonlyMap<string,string>;terms:ReadonlyMap<string,ImmutableTerms>;labels:ReadonlyMap<string,string>;accounts:ReadonlyMap<string,Address>;resolutionRefs:ReadonlyMap<string,string>;analyticsSnapshotIds:ReadonlyMap<string,string>;markets:readonly ScriptMarket[]}>;
const text=new TextEncoder();
function metadataHash(domain:string,id:Uint8Array):Promise<string>{const prefix=text.encode(domain),bytes=new Uint8Array(prefix.length+id.length);bytes.set(prefix);bytes.set(id,prefix.length);return hashBytes(bytes);}
export async function buildModelSeed(base:MarketsProjection,state:TimelineState):Promise<ModelSeed>{
 const parsed=MarketsProjectionSchema.parse(base),ids=new Map<string,string>(),specOf=new Map<string,string>();
 for(const plan of state.markets){
  if(ids.has(plan.key)||specOf.has(plan.marketId)||plan.row.market_id!==plan.marketId||plan.row.original_terms.source_id!==parsed.source_id||plan.row.original_terms.fixture_id!==parsed.fixture_id)throw Error('MODEL seed binding mismatch');
  if(plan.row.original_terms.k!==plan.k||plan.row.original_terms.question.period!==plan.period||(plan.template==='equalizer')!==(plan.row.original_terms.template_id===1))throw Error('MODEL spec mismatch');
  ids.set(plan.key,plan.marketId);specOf.set(plan.marketId,plan.key);
 }
 const rows=new Map<string,ProjectionRow>(),terms=new Map<string,ImmutableTerms>(),labels=new Map<string,string>(),accounts=new Map<string,Address>(),resolutionRefs=new Map<string,string>(),analyticsSnapshotIds=new Map<string,string>();
 const markets=await Promise.all(state.markets.map(async plan=>{
  const verified=await verifyNativeTerms(plan.row,{mode:'direct'}),display=marketDisplay(plan.row,verified),id=Uint8Array.from(plan.marketId.match(/../g)!,h=>parseInt(h,16));
  const [pda,resolution,analytics]=await Promise.all([getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[text.encode('market'),id]}),metadataHash('flashpoint:model-resolution:v1',id),metadataHash('flashpoint:model-analytics:v1',id)]);
  // MODEL winner extension: native display reads it as a next-goal row, so the seed owns its question label
  // and exposes it to the UI as the 3-outcome family (ScriptMarket kinds are next_goal|equalizer).
  const winner=plan.product==='match_winner',question=winner?MATCH_WINNER_QUESTION:plan.product==='take_lead'?LEAD_QUESTION:display.question;
  rows.set(plan.key,Object.freeze({...plan.row,desired_status:'open',pending_outcome:{kind:'unresolved' as const},observed:null,price_q64:null}));terms.set(plan.key,verified);labels.set(plan.key,question);accounts.set(plan.key,pda[0]);resolutionRefs.set(plan.key,resolution);analyticsSnapshotIds.set(plan.key,analytics);
  return Object.freeze({marketId:plan.marketId,kind:plan.template,period:plan.period,birth:state.stops[plan.birthStop],end:state.stops[plan.settleStop??state.stops.length-1],followRank:plan.followRank,question,terms:plan.row});
 }));
 return Object.freeze({base:Object.freeze({...parsed,markets:[]}),rows,ids,specOf,terms,labels,accounts,resolutionRefs,analyticsSnapshotIds,markets:Object.freeze(markets)});
}
