/** MODEL-only visual acceptance for the wallet profile. Synthetic wallets, no network, no provider, no signing. */
import {createRoot} from 'react-dom/client';
import {useState,type MouseEvent} from 'react';
import {getAddressDecoder} from '@solana/kit';
import type {AnalyticsActivityRow,AnalyticsPositionRow,AnalyticsResultRow,AnalyticsSummaryRow,FinancialPeriod,WalletAnalyticsSnapshot} from '@flashpoint/client';
import {WalletProfile,type WalletProfileFinancial} from '../../src/social/wallet-profile';
import {AppShell} from '../../src/components/app-shell';
import '../../src/social/social.css';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';

const Q64=1n<<64n,MICRO=1_000_000n;
const decode=(byte:number)=>getAddressDecoder().decode(new Uint8Array(32).fill(byte));
const own=decode(21),visitor=decode(22),genesis=decode(23),program=decode(24);
const MATCH={sourceId:'7',fixtureId:'2026-10-12-nh-riv'};
const usd=(value:string):bigint=>{if(value.startsWith('-'))return -usd(value.slice(1));const [whole,fraction='']=value.split('.');return BigInt(whole!)*MICRO+BigInt((fraction+'000000').slice(0,6));};
declare global{interface Window{fp029Profile:{ready:boolean;network:number};}}

type Settled=Readonly<{days:number;gross:string;payout:string;outcome:0|1;voided?:boolean}>;
// Illustrative MODEL settlements (gross entry → payout, USDC); values are synthetic, not product data.
const SETTLED:readonly Settled[]=[
 {days:40,gross:'20',payout:'0',outcome:0},{days:38,gross:'33.15',payout:'47.65',outcome:1},{days:36,gross:'35',payout:'0',outcome:0},
 {days:34,gross:'86.05',payout:'108.45',outcome:0},{days:31,gross:'25',payout:'61.3',outcome:1},{days:29,gross:'40',payout:'0',outcome:1},
 {days:27,gross:'18.5',payout:'52.1',outcome:0},{days:24,gross:'60',payout:'118.2',outcome:1},{days:22,gross:'20',payout:'20',outcome:0,voided:true},
 {days:20,gross:'12.5',payout:'41.3',outcome:0},{days:17,gross:'30',payout:'0',outcome:1},{days:15,gross:'45',payout:'96.4',outcome:0},
 {days:12,gross:'22',payout:'0',outcome:1},{days:10,gross:'50',payout:'93.6',outcome:0},{days:8,gross:'25',payout:'0',outcome:0},
 {days:6,gross:'15',payout:'38.75',outcome:1},{days:4,gross:'55',payout:'112.4',outcome:0},{days:2.5,gross:'28',payout:'0',outcome:1},
 {days:1,gross:'40',payout:'93.6',outcome:0},{days:.2,gross:'40',payout:'93.6',outcome:1},
];
const hex=(index:number)=>(index+1).toString(16).padStart(2,'0').repeat(32);
export function mount(){
 const params=new URLSearchParams(location.search),noHistory=params.get('history')==='none';
 const now=BigInt(Math.floor(Date.now()/1000)),snapshot='e'.repeat(64);
 const coverage={source:'committed_snapshot' as const,complete:true,origin_admitted:true,as_of:'420',census_slot:'420',intervals:[{from:'0',to:'420'}],unknown_reasons:[]};
 // Terminal rows carry no current reference; open rows carry an owner-shaped indicative value for the held outcome only.
 const outcomes=(gross:bigint,held:0|1,terminal:boolean,open?:Readonly<{shares:string;value:string}>):AnalyticsPositionRow['outcomes']=>[0,1].map(index=>{
  const mine=index===held,entry=mine?gross:0n,shares=mine?(open?(usd(open.shares)*Q64+MICRO-1n)/MICRO:gross*2n*Q64/(3n*MICRO)):0n,value=open&&mine?usd(open.value):0n;
  return {outcome_id:String(index),shares_q64:shares.toString(),entry_gross_micro:entry.toString(),average_entry:mine?{gross_micro:entry.toString(),shares_q64:shares.toString()}:null,
   current_price_q64:terminal?null:shares===0n?(Q64/2n).toString():(value*Q64*Q64/(shares*MICRO)).toString(),price_as_of_slot:terminal?null:'420',price_as_of_unix:terminal?null:now.toString(),
   indicative_curve_value_micro:terminal?null:value.toString(),reference_change_num:terminal?null:(value-entry).toString(),reference_change_den_micro:terminal||entry===0n?null:entry.toString(),
   availability:terminal?'unavailable':'available',unknown_reasons:terminal?['terminal_lifecycle']:[]};
 });
 const base=(wallet:string,index:number,fixture:string)=>({wallet,market:decode(40+index),market_id:hex(index),terms_hash:hex(index+60),source_id:MATCH.sourceId,fixture_id:fixture,availability:'available' as const,unknown_reasons:[] as string[],buy_count:'2'});
 // Newest settlement first, as a history read would list it.
 const history=(wallet:string):AnalyticsResultRow[]=>noHistory?[]:SETTLED.map((item,index)=>{
  const gross=usd(item.gross),payout=usd(item.payout),profit=item.voided?0n:payout-gross;
  return {...base(wallet,index,`2026-09-${String(10+index).padStart(2,'0')}`),kind:'result',status:item.voided?'void':'resolved',gross_micro:gross.toString(),outcomes:outcomes(gross,item.outcome,true),
   indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,
   terminal_time:(now-BigInt(Math.round(item.days*86400))).toString(),winnings_micro:item.voided?'0':payout.toString(),cashback_micro:'0',entitlement_micro:payout.toString(),profit_micro:profit.toString(),
   roi:item.voided?null:{numerator:profit.toString(),denominator:gross.toString()},result_multiple:item.voided||payout===0n?null:{numerator:payout.toString(),denominator:gross.toString()},
   refund_micro:item.voided?gross.toString():'0',paid_micro:index<SETTLED.length-1?payout.toString():'0',claimable_micro:index<SETTLED.length-1?'0':payout.toString()};
 }).reverse();
 const open=(wallet:string):AnalyticsPositionRow[]=>([['34.79','52.40','47.44',0],['24.56','18.10','24.22',1]] as const).map(([entry,shares,value,held],index)=>{
  const gross=usd(entry),rows=outcomes(gross,held,false,{shares,value}),indicative=usd(value);
  return {...base(wallet,30+index,MATCH.fixtureId),kind:'position',status:'open',gross_micro:gross.toString(),outcomes:rows,indicative_availability:'available',indicative_unknown_reasons:[],
   indicative_curve_value_micro:indicative.toString(),reference_change_num:(indicative-gross).toString(),reference_change_den_micro:gross.toString(),terminal_time:null,winnings_micro:null,cashback_micro:null,
   entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};
 });
 const activity=(wallet:string,positions:readonly AnalyticsPositionRow[]):AnalyticsActivityRow[]=>positions.flatMap((row,index)=>row.outcomes.filter(outcome=>outcome.entry_gross_micro!=='0').map(outcome=>({
  kind:'activity' as const,market:row.market,market_id:row.market_id,terms_hash:row.terms_hash,causal_id:{slot:String(400+index*7),block_ordinal:'1',outer_index:'0',inner_ordinal:'0'},event_kind:'Bought' as const,
  block_time:(now-BigInt(120+index*480)).toString(),authority:wallet,gross_micro:outcome.entry_gross_micro,shares_q64:outcome.shares_q64,stored_p_q64:outcome.current_price_q64,outcome_id:outcome.outcome_id,availability:'available' as const,unknown_reasons:[]})));
 // MODEL leaderboard rows shaped like the existing leaderboard read (FinancialCollection, metric profit, owner order).
 const ownProfit=SETTLED.filter(item=>!item.voided).reduce((sum,item)=>sum+usd(item.payout)-usd(item.gross),0n);
 const board:readonly (readonly [string,bigint])[]=[[decode(61),usd('405.78')],[decode(62),usd('354.75')],[decode(63),usd('343.09')],[own,ownProfit],[decode(64),usd('193.40')],[decode(65),usd('170.90')],[visitor,usd('139.74')],[decode(66),usd('88.20')],[decode(67),usd('86.55')],[decode(68),usd('-13.55')],[decode(69),usd('-13.65')],[decode(70),usd('-87.60')]];
 const rankingRows=board.map(([who,profit])=>({kind:'leaderboard' as const,wallet:who,market:null,source_id:null,fixture_id:null,status:null,terminal_time:null,availability:'available' as const,unknown_reasons:[],
  gross:usd('500'),profit:profit.toString(),roi:{numerator:profit.toString(),denominator:usd('500').toString()},resolved_count:'12',void_refunded_volume:'0',buy_count:'20',winnings:null,cashback:null,entitlement:null,paid:null,claimable:null,refund:null,referral:null}));
 const ranking={rows:rankingRows,page:{version:'1',snapshot_id:'d'.repeat(64),period:'all-time',metric:'profit' as const,as_of:'420',as_of_unix:now.toString(),commitment:'finalized' as const,availability:'available' as const,coverage,units:{amount:'usdc_atomic',roi:'ratio',terminal_time:'unix_seconds_utc'},rows:rankingRows,total_rows:String(rankingRows.length),excluded_wallets:'0',next_cursor:null,expires_at:String(now+3600n)}};
 window.fp029Profile={ready:true,network:0};
 function Fixture(){
  const initial=params.get('wallet')==='visitor'?visitor:own;
  const [wallet,setWallet]=useState(initial),[period,setPeriod]=useState<FinancialPeriod>('all-time');
  const completed=period==='match'?`match:${MATCH.sourceId}:${MATCH.fixtureId}`:period,lifetime=period==='match'?completed:'all-time';
  const cutoff=period==='7d'?now-7n*86400n:null;
  const settled=history(wallet).filter(row=>period==='match'?row.fixture_id===MATCH.fixtureId:cutoff===null||BigInt(row.terminal_time!)>=cutoff);
  const resolved=settled.filter(row=>row.status==='resolved'),gross=resolved.reduce((sum,row)=>sum+BigInt(row.gross_micro!),0n),profit=resolved.reduce((sum,row)=>sum+BigInt(row.profit_micro!),0n);
  const summary:AnalyticsSummaryRow={kind:'summary',wallet,availability:'available',unknown_reasons:[],gross_micro:gross.toString(),profit_micro:profit.toString(),roi:gross===0n?null:{numerator:profit.toString(),denominator:gross.toString()},
   resolved_count:String(resolved.length),void_refunded_volume_micro:settled.filter(row=>row.status==='void').reduce((sum,row)=>sum+BigInt(row.refund_micro!),0n).toString()};
  const positions=open(wallet).filter(row=>period!=='match'||row.fixture_id===MATCH.fixtureId);
  const collection=(view:WalletAnalyticsSnapshot['view'],rows:WalletAnalyticsSnapshot['rows'],rowPeriod:string)=>({rows,page:{schema_version:1,snapshot_id:snapshot,expires_at:String(now+3600n),
   binding:{genesis,program,wallet,market:null,market_id:null,terms_hash:null,outcome_ids:[]},view,period:rowPeriod,metric:null,outcome:null,as_of:'420',as_of_unix:now.toString(),commitment:'finalized',availability:'available',coverage,rows,total_rows:String(rows.length),next_cursor:null} as WalletAnalyticsSnapshot});
  const financial:WalletProfileFinancial={summary:collection('summary',[summary],completed),history:collection('history',settled,completed),positions:collection('positions',positions,lifetime),activity:collection('activity',activity(wallet,positions),lifetime)};
  const isOwn=wallet===own;
  function navigate(path:string){const match=path.match(/^\/profiles\/([^/?]+)$/);if(match&&(match[1]===own||match[1]===visitor)){setWallet(match[1]!);const url=new URL(location.href);url.searchParams.set('wallet',match[1]===own?'own':'visitor');window.history.pushState(null,'',url);}}
  function follow(event:MouseEvent<HTMLDivElement>){const link=(event.target as Element).closest('a');if(link&&/^\/(profiles|markets)\//.test(link.getAttribute('href')??'')&&event.button===0&&!event.ctrlKey&&!event.metaKey&&!event.shiftKey&&!event.altKey){event.preventDefault();navigate(link.getAttribute('href')!);}}
  return <div onClick={follow}><p className="fixture-evidence">MODEL · Synthetic wallet, settlements and positions{noHistory?' · no settled history':''}. No network, no signing.</p>
   <AppShell walletSlot={<span>Design fixture</span>} activeSection="profile" profileHref={`/profiles/${own}`} demoMode="local-rehearsal">
    <div className="social-view"><h1 className="ui-visually-hidden">Profile</h1><WalletProfile wallet={wallet} profile={isOwn?{wallet:own,display_name:'TopCorner',version:'3',x_link:{x_id:'1',handle:'topcorner_model',observed_at:now.toString(),method:'oauth2_pkce_s256',evidence_class:'simulated'}}:null}
     metadataState={isOwn?'available':'absent'} financial={financial} period={period} onPeriodChange={setPeriod} currentMatch={MATCH} navigate={navigate} rank={isOwn&&!noHistory?{position:'4',scope:'all-time'}:null} rail={noHistory?null:{ranking:ranking as never,period:'all-time',viewer:own}}/></div>
   </AppShell></div>;
 }
 createRoot(document.getElementById('root')!).render(<Fixture/>);
}
