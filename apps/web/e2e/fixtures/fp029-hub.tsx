/** MODEL-only Live hub visual acceptance. No provider, signing, transfer or money execution.
 *  ?state=archive|stale (default archive: the current DTO proves only local_archive, so the hub never claims LIVE)
 *  ?scene=model (default): 5 synthetic markets / 3 goals / stored prices, built like e2e/fixtures/fp029-timeline.tsx
 *  ?scene=verified | resolved: the synthetic projection with SDK-verified terms (2 markets), optionally one settled. */
import {createRoot} from 'react-dom/client';
import type {MouseEvent} from 'react';
import {verifyNativeTerms,type ImmutableTerms,type MarketsProjection,type NativeTermsInput} from '@flashpoint/client';
import {AppShell} from '../../src/components/app-shell';
import {HubView} from '../../src/home/hub-view';
import type {MarketEconomics} from '../../src/markets/market-economics';
import {marketDisplay,type MarketDisplay} from '../../src/display/teams';
import {nativeProjection} from '../../tests/fixtures/synthetic-wallet';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';
declare global{interface Window{fp029Hub:{ready:boolean;state:'archive'|'stale';scene:'model'|'verified'|'resolved';quotes:number;signatures:number};}}
const Q64=1n<<64n,MIN=60_000;
const key=(row:NativeTermsInput)=>JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]);
type Spec={id:string;template:0|1;side:number;period:1|2;open:number;birth:[number,number];status:'open'|'resolved';winner?:number};
/** Same MODEL match as the timeline worker's fixture (not exported there): synthetic terms, display bound by id only. */
function modelScene(p:MarketsProjection){
 p.match={period:'second_half',clock_ms:String(58*MIN),score:[1,2],healthy:true,var_active:false,timeline:[{side:1,period:1,clock_ms:String(23*MIN),confirmed:true,valid:true},{side:2,period:1,clock_ms:String(39*MIN),confirmed:true,valid:true},{side:2,period:2,clock_ms:String(52*MIN),confirmed:true,valid:true}]};
 const specs:Spec[]=[
  {id:'1',template:1,side:2,period:1,open:23,birth:[1,0],status:'resolved',winner:0},
  {id:'2',template:0,side:0,period:1,open:23,birth:[1,0],status:'resolved',winner:1},
  {id:'3',template:0,side:0,period:1,open:39,birth:[1,1],status:'resolved',winner:2},
  {id:'4',template:1,side:1,period:2,open:52,birth:[1,2],status:'open'},
  {id:'5',template:0,side:0,period:2,open:52,birth:[1,2],status:'open'},
 ];
 p.markets=specs.map(spec=>{const row=structuredClone(nativeProjection.markets[spec.template===0?0:1]!);row.market_id=spec.id.repeat(64);row.terms_hash=(Number(spec.id)+5).toString(16).repeat(64);
  row.original_terms.question.period=spec.period;row.original_terms.question.side=spec.side;row.original_terms.opening_clock_ms=String(spec.open*MIN);row.original_terms.observed_birth_score=[...spec.birth];
  row.observed!.status=spec.status;row.observed!.winning_outcome=spec.winner??0;row.observed!.epoch='0';return row;});
 // MODEL: display binding by id only (terms are synthetic and NOT hash-verified); labelled in the banner.
 const displays=new Map<string,MarketDisplay>(p.markets.map(row=>[key(row),marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as ImmutableTerms)]));
 const price=(milli:bigint)=>(milli*Q64+999n)/1000n;
 const econ=new Map<string,MarketEconomics>([['4'.repeat(64),{reserveR:18_420_550_000n,totalGross:0n,buyCount:214n,outcomes:[{r:0n,s:0n,p:price(1842n)},{r:0n,s:0n,p:price(1214n)}]}],['5'.repeat(64),{reserveR:6_240_300_000n,totalGross:0n,buyCount:97n,outcomes:[{r:0n,s:0n,p:price(1512n)},{r:0n,s:0n,p:price(1338n)},{r:0n,s:0n,p:price(1106n)}]}]]);
 return {displays,selectedId:'4'.repeat(64),economics:(row:NativeTermsInput)=>econ.get(row.market_id),binary:null as string|null};
}
/** The synthetic projection with SDK-verified immutable terms; only the illustrative observation is moved. */
async function verifiedScene(p:MarketsProjection,resolved:boolean){
 const displays=new Map<string,MarketDisplay>();
 for(const input of p.markets){const terms=await verifyNativeTerms(input);displays.set(key(input),marketDisplay(input,terms));}
 if(p.match){p.match.period='first_half';p.match.clock_ms='2100000';p.match.var_active=false;p.match.healthy=true;}
 for(const row of p.markets)if(row.observed){row.observed.status='open';row.observed.epoch='0';}
 // Optional: a second Team 1 goal at 27′ settles "Who scores next? · 1st half" (Team 1); the equalizer stays open.
 const next=p.markets.find(row=>row.original_terms.question.predicate===1);
 if(resolved&&p.match&&next?.observed){
  p.match.clock_ms='2160000';p.match.score=[2,0];
  p.match.timeline=[...p.match.timeline,{side:1,period:1,clock_ms:'1620000',confirmed:true,valid:true}];
  next.observed.status='resolved';next.observed.winning_outcome=0;
 }
 // The binary market is the one the MODEL market fixture renders.
 return {displays,selectedId:null,economics:undefined,binary:p.markets.find(row=>row.original_terms.question.predicate===0)?.market_id??null};
}
export async function mount(){
 const query=new URLSearchParams(location.search),state=query.get('state')==='stale'?'stale':'archive';
 const requested=query.get('scene'),scene=requested==='verified'||requested==='resolved'?requested:'model';
 const projection:MarketsProjection=structuredClone(nativeProjection);
 // History stays local_archive in every scene, so the hub never claims a live match.
 projection.freshness=state==='stale'?'stale':'fresh';projection.finalized_current=state!=='stale';
 const built=scene==='model'?modelScene(projection):await verifiedScene(projection,scene==='resolved');
 function follow(event:MouseEvent<HTMLDivElement>){
  const link=(event.target as Element).closest('a'),href=link?.getAttribute('href')??'';
  if(!link||event.button!==0||event.ctrlKey||event.metaKey||event.shiftKey||event.altKey||!/^\/(markets|profiles)\//.test(href))return;
  event.preventDefault();
  const target=new URL(href,location.origin);
  // Only the verified scenes share their binary market with the MODEL market fixture; other links have no fixture route.
  if(built.binary&&target.pathname===`/markets/${built.binary}`)location.assign(`/e2e/fixtures/fp029-market.html?o=${target.searchParams.get('o')??'0'}`);
 }
 window.fp029Hub={ready:true,state,scene,quotes:0,signatures:0};
 const banner=scene==='model'?'MODEL · Synthetic match, markets and prices for visual review (terms not hash-verified)':`MODEL · Illustrative match observation over SDK-verified terms${scene==='resolved'?' · one settled market':''}`;
 createRoot(document.getElementById('root')!).render(<div onClick={follow}>
  <p className="fixture-evidence">{banner} · local archive{state==='stale'?' · stale source':''}. Purchases and signing are unavailable.</p>
  <AppShell walletSlot={<span>Design fixture</span>} activeSection="markets" demoMode="local-rehearsal">
   <HubView projection={projection} rows={projection.markets} displays={built.displays} selectedId={built.selectedId} economics={built.economics} walletConnected={false}/>
  </AppShell>
 </div>);
}
