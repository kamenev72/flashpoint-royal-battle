/** MODEL-only visual fixture for the DS3.3 "In this match" block (timeline worker). No provider, signing or money. */
import {createRoot} from 'react-dom/client';
import {useState} from 'react';
import type {ImmutableTerms,MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import {MatchTimeline} from '../../src/markets/match-timeline';
import {MatchMarkets} from '../../src/markets/match-markets';
import type {MarketEconomics} from '../../src/markets/market-economics';
import {marketDisplay,type MarketDisplay} from '../../src/display/teams';
import {nativeProjection} from '../../tests/fixtures/synthetic-wallet';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';
const Q64=1n<<64n,MIN=60_000;
type Spec={id:string;template:0|1;side:number;period:1|2;open:number;birth:[number,number];status:'open'|'resolved'|'void'|'paused';winner?:number};
export function mount(){
 const query=new URLSearchParams(location.search),state=query.get('state')??'live',hub=query.get('view')==='hub';
 const p=structuredClone(nativeProjection) as MarketsProjection;
 p.freshness=state==='stale'?'stale':'fresh';p.finalized_current=true;
 p.match={period:'second_half',clock_ms:String(58*MIN),score:[1,2],healthy:true,var_active:false,timeline:[{side:1,period:1,clock_ms:String(23*MIN),confirmed:true,valid:true},{side:2,period:1,clock_ms:String(39*MIN),confirmed:true,valid:true},{side:2,period:2,clock_ms:String(52*MIN),confirmed:true,valid:true}]};
 const specs:Spec[]=[
  {id:'1',template:1,side:2,period:1,open:23,birth:[1,0],status:'resolved',winner:0},
  {id:'2',template:0,side:0,period:1,open:23,birth:[1,0],status:'resolved',winner:1},
  {id:'3',template:0,side:0,period:1,open:39,birth:[1,1],status:'resolved',winner:2},
  {id:'4',template:1,side:1,period:2,open:52,birth:[1,2],status:'open'},
  {id:'5',template:0,side:0,period:2,open:52,birth:[1,2],status:'open'},
 ];
 const base=nativeProjection.markets;
 p.markets=specs.map(spec=>{const row=structuredClone(base[spec.template===0?0:1]!);row.market_id=spec.id.repeat(64);row.terms_hash=(Number(spec.id)+5).toString(16).repeat(64);
  row.original_terms.question.period=spec.period;row.original_terms.question.side=spec.side;row.original_terms.opening_clock_ms=String(spec.open*MIN);row.original_terms.observed_birth_score=[...spec.birth];
  row.observed!.status=spec.status;row.observed!.winning_outcome=spec.winner??0;return row;});
 const rows:NativeTermsInput[]=p.markets;
 // MODEL: display binding by id only (terms are synthetic and NOT hash-verified); labelled on the page.
 const displays=new Map<string,MarketDisplay>(rows.map(row=>[row.market_id,marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as ImmutableTerms)]));
 const display=(row:NativeTermsInput)=>displays.get(row.market_id);
 const price=(milli:bigint)=>(milli*Q64+999n)/1000n;
 const econ=new Map<string,MarketEconomics>([['4'.repeat(64),{reserveR:18_420_550_000n,totalGross:0n,buyCount:214n,outcomes:[{r:0n,s:0n,p:price(1842n)},{r:0n,s:0n,p:price(1214n)}]}],['5'.repeat(64),{reserveR:6_240_300_000n,totalGross:0n,buyCount:97n,outcomes:[{r:0n,s:0n,p:price(1512n)},{r:0n,s:0n,p:price(1338n)},{r:0n,s:0n,p:price(1106n)}]}]]);
 const selected=rows[3]!;
 function Fixture(){const [strike,setStrike]=useState<{key:string}|null>(null);return <main className="fixture-timeline" style={{maxInlineSize:'61.125rem',margin:'0 auto',padding:'2rem 1rem',background:'var(--ds-canvas)',minBlockSize:'100vh'}}>
  <p className="fixture-evidence" style={{color:'var(--ds-warning)',fontFamily:'var(--ds-font-mono)',fontSize:'.75rem'}}>MODEL · synthetic match, markets and prices for visual review only <button type="button" className="fixture-replay" onClick={()=>setStrike(value=>({key:String(Number(value?.key??0)+1)}))}>MODEL PREVIEW · Replay goal</button></p>
  <div style={{display:'flex',flexDirection:'column',gap:'1rem'}}>{hub?<>
   <MatchTimeline match={p.match} projection={p} rows={rows} selected={selected} names={['Team 1','Team 2']} display={display} title={null} archive={state==='archive'} linkSelected economics={row=>econ.get(row.market_id)} strike={strike}/>
   <MatchMarkets projection={p} rows={rows} display={display} selectedId={selected.market_id} names={['Team 1','Team 2']} title="Markets in this match" includeSelected defaultOpenId={selected.market_id} economics={row=>econ.get(row.market_id)} archive={state==='archive'} strike={strike}/>
  </>:<>
   <MatchTimeline match={p.match} projection={p} rows={rows} selected={selected} names={['Team 1','Team 2']} display={display} archive={state==='archive'} economics={row=>econ.get(row.market_id)}/>
   <MatchMarkets projection={p} rows={rows} display={display} selectedId={selected.market_id} names={['Team 1','Team 2']} economics={row=>econ.get(row.market_id)} archive={state==='archive'}/>
  </>}</div>
 </main>;}
 createRoot(document.getElementById('root')!).render(<Fixture/>);
}
