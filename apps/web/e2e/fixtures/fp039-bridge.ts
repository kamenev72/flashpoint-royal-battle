/** Local orchestration of canonical time, MODEL economics and synthetic wallet. */
import {createPublicApiProfile,type ApiEndpoint,type MarketsProjection} from '@flashpoint/client';
import type {SnapshotIngressMetrics} from '../../src/social/snapshot-ingress';
import type {TimeAt} from '../../src/markets/time-control';
import {createModelAnalytics} from './fp039-analytics';
import {createModelJournal,createModelPurchaseRuntime,type WalletRequest} from './fp039-chain';
import {DEMO_HOSTS,EVIDENCE,KICKOFF_UNIX,SESSION_TTL_MS} from './fp039-constants';
import type {EnginePort} from './fp039-engine-port';
import {buildProjectionContent,createProjectionPusher} from './fp039-projection';
import {createModelQueryClient} from './fp039-query-client';
import type {ModelSeed} from './fp039-seed';
import {createMatchTimeControl,type TimeControlDeps} from './fp039-time-control';

/** Exact hostnames, or `*.suffix` for any single- or multi-label subdomain of that suffix (never the bare suffix). */
export function hostAllowed(hostname:string,hosts:readonly string[]):boolean{
 return hosts.some(host=>host.startsWith('*.')?hostname.length>host.length-1&&hostname.endsWith(host.slice(1)):hostname===host);
}
export function modelLocation(input:string,hosts:readonly string[]=DEMO_HOSTS):Readonly<{allowed:boolean;redirect:string|null;url?:string;initialMinute?:number|null}>{
 const url=new URL(input);
 if(url.hostname==='localhost'){url.hostname='127.0.0.1';return {allowed:false,redirect:url.href};}
 if(!hostAllowed(url.hostname,hosts)||(url.protocol!=='http:'&&url.protocol!=='https:'))return {allowed:false,redirect:null};
 const values=url.searchParams.getAll('t'),value=values[0];
 const initialMinute=values.length===1&&value!==undefined&&/^(0|[1-9][0-9]*)$/.test(value)&&Number(value)<=90?Number(value):null;
 url.searchParams.delete('t');return {allowed:true,redirect:null,url:url.href,initialMinute};
}
/** The App endpoint of the MODEL page origin: literal loopback stays a string, the public demo origin
 * (https) is a public API profile, as in src/runtime/production-host.tsx. */
export function modelApiEndpoint(origin:string):ApiEndpoint{return origin.startsWith('https://')?createPublicApiProfile(origin):origin;}
export type BridgeDeps=Readonly<{port:EnginePort;seed:ModelSeed;marketsEndpoint:ApiEndpoint;initial?:TimeAt;sessionExpiresAt?:number}>&Pick<TimeControlDeps,'raf'|'caf'|'now'|'setTimer'|'clearTimer'|'doc'>;
export type ShellSnapshot=Readonly<{walletRequest:WalletRequest|null}>;
export function createBridge(deps:BridgeDeps){
 const {port,seed}=deps,now=deps.now??(()=>Date.UTC(2026,9,13,12,0)),started=now();
 if(!Number.isFinite(started))throw RangeError('MODEL session clock');
 const sessionExpiresAt=deps.sessionExpiresAt??started+SESSION_TTL_MS;
 const shellListeners=new Set<()=>void>();let shell:ShellSnapshot=Object.freeze({walletRequest:null}),disposed=false,metrics:SnapshotIngressMetrics|undefined;
 let pendingWallet:((confirmed:boolean)=>void)|null=null;
 const journal=createModelJournal(),analytics=createModelAnalytics({port,seed,sessionStartUnix:BigInt(Math.floor(started/1000)),marketsEndpoint:deps.marketsEndpoint});
 let activeTick=0,activeStop=port.current().stopAt((deps.initial??port.current().stops[0]).minute,(deps.initial??port.current().stops[0]).sub??undefined);
 const client=createModelQueryClient({marketsEndpoint:deps.marketsEndpoint,marketsFor:()=>pusher.current(),analyticsFor:id=>analytics.dataAt(id,activeStop,activeTick)});
 const pusher=createProjectionPusher(projection=>client.setQueryData(['markets',deps.marketsEndpoint],projection));
 let runtime:ReturnType<typeof createModelPurchaseRuntime>|undefined;
 const control=createMatchTimeControl({...deps,markets:seed.markets,kickoffUnix:KICKOFF_UNIX,evidence:EVIDENCE,onCommit:change=>{
  const state=port.current();activeStop=state.stopAt(change.key.minute,change.key.sub??undefined);activeTick=change.tick;
  pusher.pushIfChanged(change.key,buildProjectionContent(seed,state,activeStop));
  return pusher.current().cursor.seq;
 },onTick:change=>{
  // Operator 2026-10-25: sub-minute ticks move prices and tabs; the lifecycle projection is unchanged.
  const state=port.current();activeStop=state.stopAt(change.key.minute,change.key.sub??undefined);activeTick=change.tick;
 },onReset:()=>{port.reset();journal.clear();runtime?.clearQuotes();}});
 let refreshedState:ReturnType<EnginePort['current']>|null=null,refreshedStop=-1,refreshedTick=-1,refreshedMarket:string|null=null;
 function refreshSelected():void{
  const snapshot=control.getSnapshot(),state=port.current(),stop=state.stopAt(snapshot.committed.minute,snapshot.committed.sub??undefined),tick=snapshot.tick??0,market=snapshot.selectedMarketId;
  if(state===refreshedState&&stop===refreshedStop&&tick===refreshedTick&&market===refreshedMarket)return;
  refreshedState=state;refreshedStop=stop;refreshedTick=tick;refreshedMarket=market;
  analytics.refresh(client,market,stop,tick);
 }
 const unsubscribeAnalytics=control.subscribe(refreshSelected);refreshSelected();
 function emitShell(walletRequest:WalletRequest|null):void{shell=Object.freeze({walletRequest});for(const listener of [...shellListeners])listener();}
 function resolveWallet(confirmed:boolean):void{
  const resolve=pendingWallet;if(!resolve)return;pendingWallet=null;emitShell(null);control.setWalletHold(false);resolve(confirmed);
 }
 const wallet=Object.freeze({confirm:(request:WalletRequest):Promise<boolean>=>{
  if(disposed||pendingWallet)return Promise.reject(Error('MODEL wallet unavailable'));
  control.setWalletHold(true);emitShell(request);
  return new Promise<boolean>(resolve=>{pendingWallet=resolve;});
 }});
 // The runtime's operation hold belongs to the wallet; App has its own owner.
 const runtimeControl=Object.freeze({...control,setHold:control.setWalletHold});
 runtime=createModelPurchaseRuntime({port,seed,control:runtimeControl,wallet,journal,sessionExpiresAt,now,onEntry:()=>control.bump('entry'),contextSlot:()=>BigInt(pusher.current().context_slot!)});
 const debug=Object.freeze({control,timeline:()=>port.current(),state:()=>control.getSnapshot(),
  seek:(minute:number,sub?:'pre'|'post')=>{control.seek(minute,{phase:'commit',...(sub===undefined?{}:{sub})});return new Promise<void>(resolve=>{const raf=deps.raf??requestAnimationFrame;raf(()=>raf(()=>resolve()));});},
  selectedMarketId:()=>control.getSnapshot().selectedMarketId,
  analyticsAt:(id:string)=>analytics.dataAt(id,activeStop,activeTick),
  marketRows:(id:string)=>{const key=seed.specOf.get(id)??id,marketId=seed.ids.get(key);return marketId?analytics.history(marketId).rows:Object.freeze([]);},
  kickoffUnix:()=>KICKOFF_UNIX,pushes:pusher.pushes,metrics:()=>metrics,journal:journal.rows,
  markets:()=>Object.freeze(port.current().markets.map(m=>Object.freeze({key:m.key,marketId:m.marketId}))),quoteCalls:()=>port.current().diagnostics.quoteCalls,
  purchaseQuoteAttempts:()=>runtime?.quoteAttempts()??0});
 return Object.freeze({marketsEndpoint:deps.marketsEndpoint,control,runtime,client,projected:pusher.current,subscribeShell:(listener:()=>void)=>{shellListeners.add(listener);return ()=>shellListeners.delete(listener);},shell:()=>shell,resolveWallet,
  setMetrics:(next:SnapshotIngressMetrics)=>{metrics=next;},port:debug,
  dispose:()=>{if(disposed)return;disposed=true;resolveWallet(false);control.setWalletHold(false);unsubscribeAnalytics();control.dispose();client.clear();shellListeners.clear();}
 });
}
export type Bridge=ReturnType<typeof createBridge>;
export type Fp039Port=Bridge['port'];
declare global{interface Window{fp039:Fp039Port;}}
