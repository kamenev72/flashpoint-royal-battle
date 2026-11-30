import {useEffect,useState} from 'react';
import {useQuery} from '@tanstack/react-query';
import {readMarketAnalyticsV2,readPublicProfile,SocialApiError,type ApiEndpoint,type AnalyticsRow,type AnalyticsRowV2,type AnalyticsSnapshotV2,type MarketAnalyticsSnapshot,type MarketAnalyticsReadOptions,type AnalyticsReadCursor,type SocialPublicProfile} from '@flashpoint/client';
export type MarketAnalyticsCollection=Readonly<{page:MarketAnalyticsSnapshot|AnalyticsSnapshotV2;rows:readonly (AnalyticsRow|AnalyticsRowV2)[]}>;
type Outcome=Readonly<{index:number;label:string}>;
export type MarketAnalyticsContext=Readonly<{endpoint:ApiEndpoint|null;marketId:string|null;termsHash:string|null;outcomes:readonly Outcome[];outcome:number;genesis?:string|null;program?:string|null}>;
export type MarketAnalyticsData=Readonly<{history:MarketAnalyticsCollection;holdersByOutcome:ReadonlyMap<number,MarketAnalyticsCollection>;positions:MarketAnalyticsCollection;activity:MarketAnalyticsCollection;multiples:MarketAnalyticsCollection;profits:MarketAnalyticsCollection;names:ReadonlyMap<string,string|null>;metadataUnavailable:readonly string[];metadataLimited:boolean}>;
type LoadContext=MarketAnalyticsContext&Readonly<{signal:AbortSignal;read?:typeof readMarketAnalyticsV2;profile?:(endpoint:ApiEndpoint,wallet:string,options:{signal:AbortSignal})=>Promise<SocialPublicProfile|null>}>;
function fence(page:MarketAnalyticsSnapshot|AnalyticsSnapshotV2):string {return JSON.stringify([page.schema_version,'model_version' in page?page.model_version:null,page.snapshot_id,page.expires_at,page.binding,page.as_of,page.as_of_unix,page.commitment,page.coverage]);}
function assertBinding(page:AnalyticsSnapshotV2,context:MarketAnalyticsContext):void {
 if(page.schema_version!==2||page.model_version!==2||page.binding.market_id!==context.marketId||page.binding.terms_hash!==context.termsHash||JSON.stringify(page.binding.outcome_ids)!==JSON.stringify(context.outcomes.map(item=>String(item.index)))||context.genesis&&page.binding.genesis!==context.genesis||context.program&&page.binding.program!==context.program)throw Error('Market analytics identity changed. Refresh the market.');
}
/** One SDK-minted snapshot pins every market view. It never enters money admission. */
export async function loadMarketSnapshot(context:LoadContext):Promise<MarketAnalyticsData> {
 const {endpoint,marketId,termsHash,outcomes,signal}=context,read=context.read??readMarketAnalyticsV2;
 if(!endpoint||!marketId||!termsHash||!outcomes.some(item=>item.index===context.outcome))throw Error('Market analytics context is unavailable.');
 signal.throwIfAborted();let pinned:AnalyticsSnapshotV2|undefined;
 async function allPages(options:MarketAnalyticsReadOptions):Promise<MarketAnalyticsCollection> {
  let cursor:AnalyticsReadCursor|undefined,first:AnalyticsSnapshotV2|undefined;const rows:AnalyticsRowV2[]=[];
  do {
   signal.throwIfAborted();const result=await read(endpoint!,marketId!,{...options,period:'all-time',limit:100,signal,...(pinned?{snapshot:pinned.snapshot_id}:{}),...(cursor?{cursor}:{})});signal.throwIfAborted();
   assertBinding(result.page,context);if(pinned&&fence(result.page)!==fence(pinned))throw Error('Market analytics snapshot fence changed. Refresh the market.');
   pinned??=result.page;first??=result.page;rows.push(...result.page.rows);if(rows.length>10000)throw Error('Market analytics history is unavailable.');cursor=result.next??undefined;
  }while(cursor);
  return {page:first!,rows:Object.freeze(rows)};
 }
 const history=await allPages({view:'history'});
 const collections=await Promise.all([allPages({view:'positions'}),allPages({view:'activity'}),allPages({view:'results',metric:'multiple'}),allPages({view:'results',metric:'profit'}),...outcomes.map(item=>allPages({view:'holders',outcome:item.index}))]);
 signal.throwIfAborted();const [positions,activity,multiples,profits]=collections as [MarketAnalyticsCollection,MarketAnalyticsCollection,MarketAnalyticsCollection,MarketAnalyticsCollection,...MarketAnalyticsCollection[]];
 const wallets=[...new Set(collections.flatMap(collection=>collection.rows.flatMap(row=>'wallet' in row?[row.wallet]:'authority' in row&&row.authority?[row.authority]:row.kind==='successful_effects'?row.payload.kind==='event'?(row.payload.event.authority?[row.payload.event.authority]:[]):[row.payload.opening.requestor]:row.kind==='failed_attempt'?row.requested_buys.map(buy=>buy.buyer):row.kind==='incomplete_evidence'?[...row.requested_buys.map(buy=>buy.buyer),...row.requested_openings.map(opening=>opening.requestor)]:[])))],selectedWallets=wallets.slice(0,100),names=new Map<string,string|null>(),metadataUnavailable:string[]=[];
 const profile=context.profile??((endpoint,wallet,options)=>readPublicProfile(endpoint,wallet,options));let next=0;
 await Promise.all(Array.from({length:Math.min(8,selectedWallets.length)},async()=>{for(;;){const index=next++;if(index>=selectedWallets.length)return;const wallet=selectedWallets[index]!;signal.throwIfAborted();try{const metadata=await profile(endpoint!,wallet,{signal});signal.throwIfAborted();if(metadata!==null){if(metadata.wallet!==wallet)throw Error('Profile identity changed');names.set(wallet,metadata.display_name);}}catch(error){signal.throwIfAborted();if(!(error instanceof SocialApiError&&error.status===404))metadataUnavailable.push(wallet);}}}));
 signal.throwIfAborted();if(BigInt(history.page.expires_at)<=BigInt(Math.floor(Date.now()/1000)))throw Error('Market analytics snapshot expired. Refresh the market.');
 return {history,positions,activity,multiples,profits,holdersByOutcome:new Map(outcomes.map((item,index)=>[item.index,collections[index+4]!])),names,metadataUnavailable:Object.freeze(metadataUnavailable),metadataLimited:wallets.length>100};
}
export function useMarketAnalytics(context:MarketAnalyticsContext) {
 const [clock,setClock]=useState(0),enabled=context.endpoint!==null&&context.marketId!==null&&context.termsHash!==null&&context.outcomes.length>=2&&context.outcomes.some(item=>item.index===context.outcome);
 const query=useQuery({queryKey:['market-analytics',context.endpoint,context.marketId,context.termsHash,context.outcomes.map(item=>item.index),context.outcome,context.genesis??null,context.program??null],queryFn:({signal})=>loadMarketSnapshot({...context,signal}),enabled,retry:false,staleTime:0});
 const expires=query.data?.history.page.expires_at;
 useEffect(()=>{if(!expires)return;const remaining=BigInt(expires)*1000n-BigInt(Date.now());if(remaining<=0n)return;const timer=setTimeout(()=>setClock(value=>value+1),Number(remaining>300000n?300000n:remaining));return()=>clearTimeout(timer);},[expires,clock]);
 const expired=expires!==undefined&&BigInt(expires)<=BigInt(Math.floor(Date.now()/1000));
 const collections=query.data?[query.data.history,query.data.positions,query.data.activity,query.data.multiples,query.data.profits,...query.data.holdersByOutcome.values()]:[];
 const partial=collections.some(collection=>collection.page.availability!=='available'||!collection.page.coverage.complete||collection.rows.some(row=>row.availability!=='available'||((row.kind==='position'||row.kind==='result')&&(row.status==='open'||row.status==='paused')&&(row.indicative_availability!=='available'||row.outcomes.some(outcome=>outcome.availability!=='available')))));
 const state=!enabled?'unavailable':query.isFetching?'loading':expired?'expired':query.isError?'error':!query.data?'loading':partial?'partial':'ready';
 return {state:state as 'unavailable'|'loading'|'expired'|'error'|'ready'|'partial',data:state==='ready'||state==='partial'?query.data??null:null,reason:state==='expired'?'The analytics snapshot expired. Refresh the market.':state==='error'?(query.error instanceof Error?query.error.message:'Market analytics are unavailable.'):state==='unavailable'?'Verified market analytics are unavailable.':state==='partial'?'Partial analytics coverage; unavailable values remain unknown.':null,refresh:()=>{void query.refetch();}};
}
