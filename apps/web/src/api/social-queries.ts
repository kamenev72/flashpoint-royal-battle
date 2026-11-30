/** Stateless consumers; the SDK owns wire admission and bound continuation cursors. */
import {readLeaderboard,readWalletAnalyticsV2,readPublicProfile,readShareCardV2,SocialApiError,
 type ApiEndpoint,type FinancialReadOptions,type FinancialReadCursor,type FinancialReadResult,type FinancialPage,
 type FinancialRow,type FinancialMetric,type SocialPublicProfile,type SocialShareCard,
 type AnalyticsReadCursor,type AnalyticsSnapshotV2,type WalletAnalyticsSnapshot,type WalletAnalyticsReadOptions,
 type SocialOpenPosition} from '@flashpoint/client';
export type SocialPeriod=Pick<FinancialReadOptions,'period'|'sourceId'|'fixtureId'>;
export type FinancialCollection=Readonly<{page:FinancialPage;rows:readonly FinancialRow[]}>;
export type WalletAnalyticsCollection=Readonly<{page:WalletAnalyticsSnapshot|AnalyticsSnapshotV2;rows:readonly (WalletAnalyticsSnapshot['rows'][number]|AnalyticsSnapshotV2['rows'][number])[]}>;
export type WalletProfileFinancial=Readonly<{summary:WalletAnalyticsCollection;history:WalletAnalyticsCollection;positions:WalletAnalyticsCollection;activity:WalletAnalyticsCollection}>;
export type ProfileSnapshot=Readonly<{wallet:string;profile:SocialPublicProfile|null;metadataState:'available'|'absent'|'unavailable';financial:WalletProfileFinancial;portfolio:WalletAnalyticsCollection;history:WalletAnalyticsCollection;openPositions:readonly SocialOpenPosition[]}>;
async function allPages(read:(cursor?:FinancialReadCursor)=>Promise<FinancialReadResult>):Promise<FinancialCollection> {
 let cursor:FinancialReadCursor|undefined,first:FinancialPage|undefined;const rows:FinancialRow[]=[];
 do {const result=await read(cursor);first??=result.page;rows.push(...result.page.rows);
  if(rows.length>10000)throw Error('Social history unavailable');cursor=result.next??undefined;
 } while(cursor);
 return {page:first!,rows:Object.freeze(rows)};
}
async function walletPages(endpoint:ApiEndpoint,wallet:string,options:WalletAnalyticsReadOptions):Promise<WalletAnalyticsCollection> {
 let cursor:AnalyticsReadCursor|undefined,first:AnalyticsSnapshotV2|undefined;
 const rows:AnalyticsSnapshotV2['rows'][number][]=[];
 do {
  const result=await readWalletAnalyticsV2(endpoint,wallet,{...options,...(cursor?{cursor}:{})});
  first??=result.page;rows.push(...result.page.rows);
  if(rows.length>10000)throw Error('Wallet analytics unavailable');cursor=result.next??undefined;
 }while(cursor);
 return {page:first!,rows:Object.freeze(rows)};
}
function financialFence(page:WalletAnalyticsSnapshot|AnalyticsSnapshotV2):string {
 return JSON.stringify({schema:page.schema_version,model:'model_version' in page?page.model_version:null,snapshot:page.snapshot_id,binding:page.binding,asOf:page.as_of,time:page.as_of_unix,commitment:page.commitment,coverage:page.coverage,expiry:page.expires_at});
}
export async function loadProfileSnapshot(endpoint:ApiEndpoint,wallet:string,period:SocialPeriod,signal:AbortSignal):Promise<ProfileSnapshot> {
 // Metadata absence/errors never gate the public chain read. Aborted contexts
 // still reject rather than supplying address fallback from an obsolete route.
 const metadata=readPublicProfile(endpoint,wallet,{signal}).then(profile=>({profile,metadataState:'available' as const})).catch(error=>{
  signal.throwIfAborted();return {profile:null,metadataState:error instanceof SocialApiError&&error.status===404?'absent' as const:'unavailable' as const};
 });
 const [summary,optional]=await Promise.all([walletPages(endpoint,wallet,{...period,view:'summary',limit:100,signal}),metadata]);
 const pinned={snapshot:summary.page.snapshot_id,limit:100,signal};
 const lifetime:SocialPeriod=period.period==='match'?period:{period:'all-time'};
 const [history,positions,activity]=await Promise.all([
  walletPages(endpoint,wallet,{...period,...pinned,view:'history'}),
  walletPages(endpoint,wallet,{...lifetime,...pinned,view:'positions'}),
  walletPages(endpoint,wallet,{...lifetime,...pinned,view:'activity'})]);
 signal.throwIfAborted();
 const fence=financialFence(summary.page);
 if([history,positions,activity].some(value=>financialFence(value.page)!==fence))throw Error('Wallet financial snapshot changed');
 const openPositions:SocialOpenPosition[]=positions.rows.flatMap(row=>row.kind==='position'&&(row.status==='open'||row.status==='paused')?[{
  market:row.market,market_id:row.market_id,status:row.status,gross:row.gross_micro,buy_count:row.buy_count,
  shares_q64:row.availability==='available'?row.outcomes.map(value=>value.shares_q64!):null,
  availability:row.availability,unknown_reasons:row.unknown_reasons,
 }]:[]);
 const financial={summary,history,positions,activity};
 return {wallet,...optional,financial,portfolio:summary,history,openPositions:Object.freeze(openPositions)};
}
export function loadSocialRanking(endpoint:ApiEndpoint,period:SocialPeriod,metric:FinancialMetric,signal:AbortSignal):Promise<FinancialCollection> {
 return allPages(cursor=>readLeaderboard(endpoint,{...period,metric,limit:100,signal,...(cursor?{cursor}:{})}));
}
/** Bind optional metadata version separately from all public financial views. */
export async function loadPinnedShare(endpoint:ApiEndpoint,snapshot:ProfileSnapshot,marketId:string,period:SocialPeriod,signal:AbortSignal):Promise<SocialShareCard> {
 if(snapshot.metadataState==='unavailable')throw Error('Share metadata unavailable');
 const root=snapshot.financial.summary.page;
 const card=await readShareCardV2(endpoint,snapshot.wallet,{marketId,...period,financialSnapshot:root.snapshot_id},{signal});
 signal.throwIfAborted();
 const metadata=card.metadata,position=metadata.position;
 const open=snapshot.openPositions.filter(row=>row.market_id===marketId&&row.market===metadata.market);
 if(metadata.profile_version!==(snapshot.profile?.version??null)||metadata.financial_snapshot_id!==root.snapshot_id||JSON.stringify(metadata.open_positions)!==JSON.stringify(open))throw Error('Share context changed');
 const now=BigInt(Math.floor(Date.now()/1000)),fence=financialFence(root);
 for(const collection of Object.values(snapshot.financial)) {
  const page=collection.page;
  if(financialFence(page)!==fence||page.as_of!==metadata.as_of||page.as_of_unix!==metadata.as_of_unix||page.commitment!==metadata.commitment||JSON.stringify(page.coverage)!==JSON.stringify(metadata.coverage)||BigInt(page.expires_at)<=now)throw Error('Share snapshot changed');
 }
 if(root.period!==metadata.period)throw Error('Share period changed');
 const summary=snapshot.financial.summary.rows[0];
 if(!summary||summary.kind!=='summary'||summary.wallet!==metadata.wallet||summary.gross_micro!==metadata.stats.gross||summary.profit_micro!==metadata.stats.profit||JSON.stringify(summary.roi)!==JSON.stringify(metadata.stats.roi)||summary.resolved_count!==metadata.stats.resolved_count||summary.void_refunded_volume_micro!==metadata.stats.void_refunded_volume||summary.availability!==metadata.stats.availability)throw Error('Share statistics changed');
 const shown=snapshot.financial.history.rows.find(row=>(row.kind==='position'||row.kind==='result')&&row.market===metadata.market&&row.wallet===metadata.wallet)??null;
 if(shown===null){if(position!==null)throw Error('Share position changed');}
 else {
  if((shown.kind!=='position'&&shown.kind!=='result')||position===null)throw Error('Share position changed');
  const pairs=[['gross_micro','gross'],['buy_count','buy_count'],['winnings_micro','winnings'],['cashback_micro','cashback'],['entitlement_micro','entitlement'],['profit_micro','profit'],['paid_micro','paid'],['claimable_micro','claimable'],['refund_micro','refund'],['status','status'],['terminal_time','terminal_time'],['source_id','source_id'],['fixture_id','fixture_id'],['availability','availability']] as const;
  if(pairs.some(([key,legacy])=>shown[key]!==position[legacy])||JSON.stringify(shown.roi)!==JSON.stringify(position.roi)||JSON.stringify(shown.unknown_reasons)!==JSON.stringify(position.unknown_reasons))throw Error('Share position changed');
 }
 return card;
}
