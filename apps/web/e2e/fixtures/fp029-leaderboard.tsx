/** MODEL-only leaderboard design fixture. Synthetic wallets, loopback-only reads, no provider, signing or money. */
import {createRoot} from 'react-dom/client';
import {getAddressDecoder} from '@solana/kit';
import type {AnalyticsRow,FinancialRow,MarketAnalyticsSnapshot} from '@flashpoint/client';
import {AppShell} from '../../src/components/app-shell';
import {SocialView} from '../../src/social/social-view';
import type {MarketAnalyticsCollection} from '../../src/api/market-queries';
import {ENDPOINT,WALLET,financialRow,socialFixture} from '../../tests/fixtures/social';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';

const decode=getAddressDecoder();
const synthetic=(fill:number)=>decode.decode(new Uint8Array(32).fill(fill));
const usdc=(text:string)=>{const [whole,fraction='']=text.replace('-','').split('.');const micro=BigInt(whole!)*1_000_000n+BigInt((fraction+'000000').slice(0,6));return text.startsWith('-')?-micro:micro;};
// Illustrative MODEL values only (copied layout, not data): profit, entry, resolved count, VOID refunds.
const seed:readonly [string,string,number,string][]=[
 ['405.78','250.78',8,'0'],['354.75','76.60',4,'0'],['343.09','292.55',6,'12.00'],['193.40','977.65',4,'0'],
 ['170.90','429.31',8,'5.00'],['139.74','95.92',3,'0'],['88.20','18.00',1,'0'],['86.55','361.74',6,'0'],
 ['-13.55','115.91',4,'0'],['-13.65','208.59',3,'20.00'],['-14.33','110.18',3,'0'],['-87.60','207.63',4,'0']];
const wallets=seed.map((_,index)=>index===4?WALLET:synthetic(index+1));
function row(wallet:string,profit:bigint,gross:bigint,resolved:number,voids:bigint):FinancialRow {
 const entitlement=gross+profit;
 return financialRow({kind:'leaderboard',wallet,gross:String(gross),profit:String(profit),roi:{numerator:String(profit),denominator:String(gross)},
  resolved_count:String(resolved),void_refunded_volume:String(voids),buy_count:String(resolved*2),winnings:String(entitlement),cashback:'0',
  entitlement:String(entitlement),paid:'0',claimable:String(entitlement),refund:String(voids),referral:null});
}
function rowsFor(period:string,metric:string):FinancialRow[] {
 const rows=seed.flatMap(([profit,gross,resolved,voids],index)=>{
  const p=usdc(profit),g=usdc(gross),v=usdc(voids);
  if(period==='all-time')return [row(wallets[index]!,p*2n+BigInt(index%3)*15_000_000n,g*2n,resolved*2,v)];
  if(period==='match')return index<6?[row(wallets[index]!,p/2n,g/2n,Math.max(1,resolved>>1),0n)]:[];
  return [row(wallets[index]!,p,g,resolved,v)];
 });
 const key=(left:FinancialRow,right:FinancialRow)=>metric==='roi'?BigInt(left.roi!.numerator)*BigInt(right.roi!.denominator):BigInt(left.profit!);
 return rows.sort((a,b)=>{const x=key(a,b),y=key(b,a);return x>y?-1:x<y?1:a.wallet<b.wallet?-1:1;});
}
function multiples():MarketAnalyticsCollection {
 const now=String(Math.floor(Date.now()/1000)),market=synthetic(40);
 // [wallet index, entry, payout]; the 5 USDC entry is below the $10 showcase threshold and must be excluded.
 const wins:readonly [number,string,string][]=[[0,'12.00','280.80'],[1,'25.00','352.50'],[5,'10.40','101.92'],[2,'50.00','360.00'],[6,'18.00','106.20'],[4,'12.50','41.30'],[3,'100.00','290.00'],[7,'5.00','200.00']];
 const rows:AnalyticsRow[]=wins.map(([index,entry,payout],n)=>{const g=usdc(entry),e=usdc(payout),m=synthetic(50+n);return {
  kind:'result',wallet:wallets[index]!,market:m,market_id:(50+n).toString(16).padStart(64,'0'),terms_hash:'a'.repeat(64),source_id:'7',fixture_id:'88',
  status:'resolved',availability:'available',unknown_reasons:[],gross_micro:String(g),buy_count:'1',outcomes:[],
  indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:now,
  winnings_micro:String(e),cashback_micro:'0',entitlement_micro:String(e),profit_micro:String(e-g),roi:{numerator:String(e-g),denominator:String(g)},
  result_multiple:{numerator:String(e),denominator:String(g)},refund_micro:'0',paid_micro:'0',claimable_micro:String(e),
  indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle']} as AnalyticsRow;});
 const page={schema_version:1,snapshot_id:'e'.repeat(64),expires_at:String(BigInt(now)+300n),
  binding:{genesis:WALLET,program:synthetic(41),wallet:null,market,market_id:'e'.repeat(64),terms_hash:'a'.repeat(64),outcome_ids:['0','1']},
  view:'results',period:'all-time',metric:'multiple',as_of:'42',as_of_unix:now,commitment:'finalized',availability:'available',
  coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:[]},
  rows,total_rows:String(rows.length),next_cursor:null,outcome:null} as unknown as MarketAnalyticsSnapshot;
 return {page,rows};
}
export async function mount() {
 const params=new URLSearchParams(location.search),scene=params.get('scene'),fixture=await socialFixture();
 const nativeFetch=window.fetch.bind(window);
 window.fetch=(request,init)=>{
  const url=new URL(request instanceof Request?request.url:String(request),location.origin);
  if(url.origin===ENDPOINT){
   if(url.pathname==='/v1/leaderboard'){
    if(scene==='loading')return new Promise<Response>(()=>{});
    if(scene==='error')return Promise.resolve(new Response('{}',{status:500}));
    fixture.setCoverage(scene!=='incomplete');fixture.setRanking(rowsFor(url.searchParams.get('period')??'7d',url.searchParams.get('metric')??'profit'));
   }
   return fixture.fetch(url.href,init);
  }
  if(url.origin===location.origin)return nativeFetch(request,init);
  return Promise.reject(Error('Nonlocal fixture request refused'));
 };
 if(params.get('viewer')!=='none')await fixture.auth.login();
 const side=params.get('multiples')==='unavailable'?null:multiples();
 createRoot(document.getElementById('root')!).render(<>
  <p className="fixture-evidence">MODEL · Illustrative wallets and results on a loopback fixture. No live data, signing or money.</p>
  <AppShell walletSlot={<span>Design fixture</span>} activeSection="leaderboard" profileHref={`/profiles/${WALLET}`} demoMode="local-rehearsal">
   <SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} auth={fixture.auth} currentMatch={{sourceId:'7',fixtureId:'88'}} multiples={side} navigate={()=>{}}/>
  </AppShell>
 </>);
}
