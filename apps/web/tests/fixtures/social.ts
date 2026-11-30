/** Synthetic HTTP and wallet ports; the real SDK and auth controller remain in the path. */
import {address, getBase58Decoder, getProgramDerivedAddress} from '@solana/kit';
import {FLASHPOINT_MARKET_PROGRAM_ADDRESS, type FinancialPage, type FinancialRow,
 type SocialPublicProfile, type SocialProfile, type SocialShareCard, type SocialOpenPosition,
 type WalletAnalyticsSnapshot, type WalletAuthClient} from '@flashpoint/client';
import {createAuthController, type SignMessageWallet} from '../../src/wallet/auth-controller';

export const ENDPOINT='http://127.0.0.1:9911';
export const WALLET=address('11111111111111111111111111111111');
export const OTHER=address('So11111111111111111111111111111111111111112');
export const MARKET_ID='a'.repeat(64), SNAPSHOT='b'.repeat(64), HISTORY_SNAPSHOT='c'.repeat(64), SHARE_SNAPSHOT='d'.repeat(64);
export function deferred<T>() {let resolve!:(value:T)=>void; const promise=new Promise<T>(yes=>{resolve=yes;});return {promise,resolve};}
export function financialRow(delta:Partial<FinancialRow>={}):FinancialRow {
 return {kind:'portfolio',wallet:WALLET,market:null,source_id:null,fixture_id:null,status:null,
  terminal_time:null,availability:'available',unknown_reasons:[],gross:'1000000',profit:'1000000',
  roi:{numerator:'1000000',denominator:'1000000'},resolved_count:'1',void_refunded_volume:'3000000',
  buy_count:'2',winnings:'1900000',cashback:'100000',entitlement:'2000000',paid:'0',claimable:'2000000',
  refund:'3000000',referral:{accrued:'9000000',unswept:'1000000',swept:'8000000',claimable:'7000000',paid:'1000000',claimed_total:'1000000'},...delta};
}
export function unknownRow(row:FinancialRow):FinancialRow {
 return {...row,availability:'unavailable',unknown_reasons:['history_gap'],gross:null,profit:null,roi:null,
  resolved_count:null,void_refunded_volume:null,buy_count:null,winnings:null,cashback:null,
  entitlement:null,paid:null,claimable:null,refund:null,referral:null};
}
let nextFixtureSnapshot=0n;
export async function socialFixture(options:Readonly<{marketId?:string;fixtureId?:string}>={}) {
 const legacyAnalyticsSnapshot=(++nextFixtureSnapshot).toString(16).padStart(64,'0'),snapshot=(BigInt('0x'+legacyAnalyticsSnapshot)|(1n<<255n)).toString(16);
 const marketId=options.marketId??MARKET_ID,fixtureId=options.fixtureId??'88';
 const now=Math.floor(Date.now()/1000),token='A'.repeat(43),state='E'.repeat(42)+'A';
 const market=(await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,
  seeds:[new TextEncoder().encode('market'),Uint8Array.from(marketId.match(/../g)!,part=>parseInt(part,16))]}))[0];
 const openMarketId='e'.repeat(64),openMarket=(await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from(openMarketId.match(/../g)!,part=>parseInt(part,16))]}))[0];
 const extraMarketId='f'.repeat(64),extraMarket=(await getProgramDerivedAddress({programAddress:FLASHPOINT_MARKET_PROGRAM_ADDRESS,seeds:[new TextEncoder().encode('market'),Uint8Array.from(extraMarketId.match(/../g)!,part=>parseInt(part,16))]}))[0];
 const open:SocialOpenPosition={market:openMarket,market_id:openMarketId,status:'open',gross:'1000000',buy_count:'1',shares_q64:['100','0'],availability:'available',unknown_reasons:[]};
 let privateProfile:SocialProfile={schema_version:1,wallet:WALLET,version:'0',display_name:null,
  consent:{reveal_open_positions:false,x_public_link:false},x_link:null};
 let profileOverride:Record<string,unknown>|null=null,profileStatus=200;
 let portfolio=financialRow(), history:FinancialRow[]=[financialRow({kind:'history',market,source_id:'7',fixture_id:fixtureId,status:'resolved',terminal_time:String(now),referral:null})];
 let ranking=[financialRow({kind:'leaderboard',referral:null}),financialRow({kind:'leaderboard',wallet:OTHER,profit:'-1',roi:{numerator:'-1',denominator:'1000000'},referral:null})];
 let complete=true,cardOverride:((card:SocialShareCard)=>SocialShareCard)|null=null,sharePinned=false;
 let beforePost:((path:string)=>Promise<void>)|null=null;
 const requests:{path:string;params:URLSearchParams;body:Record<string,unknown>|null;authorization:string|null}[]=[];
 function publicProfile():SocialPublicProfile {
  return {schema_version:2,wallet:privateProfile.wallet,display_name:privateProfile.display_name,version:privateProfile.version,
   x_link:privateProfile.consent.x_public_link?privateProfile.x_link:null};
 }
 function page(rows:FinancialRow[],url:URL):FinancialPage {
  const period=url.searchParams.get('period')??'7d';
  const wirePeriod=period==='match'?`match:${url.searchParams.get('source_id')}:${url.searchParams.get('fixture_id')}`:period;
  const offset=url.searchParams.has('cursor')?100:0,part=rows.slice(offset,offset+100);
  return {version:'1',snapshot_id:url.pathname==='/v1/history'?HISTORY_SNAPSHOT:snapshot,period:wirePeriod,metric:url.searchParams.get('metric')==='roi'?'roi':'profit',
   as_of:'42',as_of_unix:String(now),commitment:'finalized',availability:complete?'available':'unavailable',
   coverage:{source:'committed_snapshot',complete,origin_admitted:complete,as_of:'42',census_slot:'42',intervals:[{from:'0',to:'42'}],unknown_reasons:complete?[]:['history_gap']},
   units:{amount:'usdc_atomic',roi:'ratio',terminal_time:'unix_seconds_utc'},rows:part,total_rows:String(rows.length),excluded_wallets:'0',
   next_cursor:rows.length>offset+100?'c'.repeat(64):null,expires_at:String(now+299)};
 }
 function analyticsRow(row:FinancialRow):WalletAnalyticsSnapshot['rows'][number] {
  return {kind:'position',wallet:row.wallet,market:row.market!,market_id:row.market===market?marketId:extraMarketId,terms_hash:'a'.repeat(64),
   source_id:row.source_id!,fixture_id:row.fixture_id!,status:row.status!,availability:row.availability,unknown_reasons:row.unknown_reasons,
   gross_micro:row.gross,buy_count:row.buy_count,outcomes:[0,1].map(outcome=>({outcome_id:String(outcome),shares_q64:row.availability==='available'?'0':null,entry_gross_micro:row.availability==='available'?(outcome===0?row.gross:'0'):null,average_entry:null,current_price_q64:null,price_as_of_slot:null,price_as_of_unix:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable' as const,unknown_reasons:['terminal_lifecycle']})),indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,
   terminal_time:row.terminal_time,winnings_micro:row.winnings,cashback_micro:row.cashback,entitlement_micro:row.entitlement,profit_micro:row.profit,
   roi:row.roi,result_multiple:row.gross!==null&&row.entitlement!==null&&BigInt(row.gross)>0n&&row.status!=='void'?{numerator:row.entitlement,denominator:row.gross}:null,
   refund_micro:row.refund,paid_micro:row.paid,claimable_micro:row.claimable};
 }
 function analyticsPage(url:URL):WalletAnalyticsSnapshot {
  const view=url.searchParams.get('view')!,legacy=page([],url),period=legacy.period;
  const basis=complete?portfolio:unknownRow(portfolio);
  let rows:WalletAnalyticsSnapshot['rows']=view==='summary'?[{kind:'summary',wallet:WALLET,availability:basis.availability,unknown_reasons:basis.unknown_reasons,
   gross_micro:basis.gross,profit_micro:basis.profit,roi:basis.roi,resolved_count:basis.resolved_count,void_refunded_volume_micro:basis.void_refunded_volume}]:
   view==='history'?history.filter(row=>row.wallet===WALLET).map(row=>analyticsRow(complete?row:unknownRow(row))):
   view==='positions'?[{kind:'position',wallet:WALLET,market:open.market,market_id:open.market_id,terms_hash:'a'.repeat(64),source_id:'7',fixture_id:fixtureId,status:'open',
    availability:complete?'available':'unavailable',unknown_reasons:complete?[]:['history_gap'],gross_micro:complete?open.gross:null,buy_count:complete?open.buy_count:null,
    outcomes:open.shares_q64!.map((shares,outcome)=>({outcome_id:String(outcome),shares_q64:complete?shares:null,entry_gross_micro:complete?(outcome===0?open.gross:'0'):null,average_entry:null,current_price_q64:null,price_as_of_slot:null,price_as_of_unix:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable',unknown_reasons:[complete?'price_unavailable':'history_gap']})),
    indicative_availability:'unavailable',indicative_unknown_reasons:['missing_price'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null}]:[];
  if(period.startsWith('match:')&&period!==`match:7:${fixtureId}`)rows=[];
  const offset=url.searchParams.has('cursor')?100:0,total=rows.length;
  return {schema_version:1,snapshot_id:snapshot,expires_at:String(now+299),binding:{genesis:WALLET,program:FLASHPOINT_MARKET_PROGRAM_ADDRESS,wallet:WALLET,market:null,market_id:null,terms_hash:null,outcome_ids:[]},
   view:view as WalletAnalyticsSnapshot['view'],period,metric:null,outcome:null,as_of:'42',as_of_unix:String(now),commitment:'finalized',availability:complete?'available':'unavailable',coverage:legacy.coverage,
   rows:rows.slice(offset,offset+100),total_rows:String(total),next_cursor:total>offset+100?'c'.repeat(64):null};
 }
 const fetchPort:typeof fetch=async(input,init)=>{
  const url=new URL(String(input)),path=url.pathname,body=init?.body?JSON.parse(String(init.body)):null;
  const authorization=new Headers(init?.headers).get('authorization');requests.push({path,params:url.searchParams,body,authorization});
  if(url.origin!==ENDPOINT)throw Error('Unexpected synthetic endpoint');
  if(init?.method==='POST') {
   if(authorization!=='Bearer '+token)return Response.json({error:'auth_refused'},{status:401});
   await beforePost?.(path);
   if(body?.expected_version!==undefined&&body.expected_version!==privateProfile.version)return Response.json({error:'auth_refused'},{status:409});
   if(path==='/v1/profile/create')return Response.json(privateProfile);
   if(path==='/v1/x/begin'){
    const params=new URLSearchParams({response_type:'code',client_id:'fixture',redirect_uri:'http://127.0.0.1:4173/x/callback',scope:'tweet.read users.read',state,code_challenge:'A'.repeat(43),code_challenge_method:'S256'});
    return Response.json({state,authorization_url:'https://x.com/i/oauth2/authorize?'+params,evidence_class:'simulated'});
   }
   privateProfile={...privateProfile,version:(BigInt(privateProfile.version)+1n).toString()};
   if(path==='/v1/profile')privateProfile.display_name=body.display_name;
   else if(path==='/v1/privacy')privateProfile.consent={reveal_open_positions:body.reveal_open_positions,x_public_link:body.x_public_link};
   else if(path==='/v1/x/callback'){
    privateProfile.consent={...privateProfile.consent,x_public_link:true};
    privateProfile.x_link={x_id:'9',handle:'fixture_handle',observed_at:String(now),method:'oauth2_pkce_s256',evidence_class:'simulated'};
   } else if(path==='/v1/x/unlink')privateProfile.x_link=null;
   else throw Error('Unexpected synthetic POST');
   return Response.json(privateProfile);
  }
  if(path==='/v1/profile'){
   if(authorization!=='Bearer '+token)return Response.json({error:'auth_refused'},{status:401});return Response.json(privateProfile);
  }
  if(path==='/v1/profiles/'+WALLET)return Response.json(profileStatus===404?{error:'unsupported_route'}:profileOverride??publicProfile(),{status:profileStatus});
  if(path==='/v1/wallet-analytics/'+WALLET||path==='/v2/wallet-analytics/'+WALLET){
   const v2=path.startsWith('/v2/'),expected=v2?snapshot:legacyAnalyticsSnapshot,root=url.searchParams.get('snapshot');
   if(root!==null&&root!==expected)return v2?new Response(JSON.stringify({type:'about:blank',title:'Bad Request',status:400,code:'invalid_request'}),{status:400,headers:{'content-type':'application/problem+json'}}):Response.json({error:'invalid_request'},{status:400});
   const value=analyticsPage(url);return Response.json(v2?{...value,schema_version:2,model_version:2}:{...value,snapshot_id:legacyAnalyticsSnapshot});
  }
  if(path==='/v1/wallets/'+WALLET+'/portfolio')return Response.json(page([portfolio],url));
  if(path==='/v1/history')return Response.json(page(history,url));
  if(path==='/v1/leaderboard')return Response.json(page(ranking,url));
  if(path==='/v1/share/'+WALLET){
   const requested=url.searchParams.get('snapshot_id');
   if(requested===null&&url.searchParams.get('financial_snapshot')!==snapshot)return Response.json({error:'share_refused'},{status:400});
   if(requested!==null&&(requested!==SHARE_SNAPSHOT||!sharePinned))return Response.json({error:'share_refused'},{status:400});
   sharePinned=true;
   const p=page([],url);
   const card:SocialShareCard={metadata:{schema_version:2,profile_version:profileStatus===404?null:privateProfile.version,financial_snapshot_id:snapshot,wallet:WALLET,market,market_id:marketId,period:p.period,snapshot_id:SHARE_SNAPSHOT,
    as_of:'42',as_of_unix:String(now),commitment:'finalized',expires_at:String(now+299),
    referrer_target:`/markets/${marketId}?referrer=${WALLET}`,title:'Synthetic receipt',description:'Synthetic finalized receipt',
    stats:portfolio,position:history.find(row=>row.market===market)??null,position_context:null,coverage:p.coverage,
    open_positions:open.market_id===marketId?[open]:[]},html:'<script>private-server-html</script>'};
   return Response.json(cardOverride?cardOverride(card):card);
  }
  throw Error('Unexpected synthetic GET');
 };
 let authTime=BigInt(now),selected:SignMessageWallet|null={address:WALLET,async signMessage(message){return {account:WALLET,signedMessage:message,signature:new Uint8Array(64).fill(7),signatureType:'ed25519'};}};
 const client:WalletAuthClient={
  challenge:async wallet=>({schema_version:1,challenge_id:'f'.repeat(64),wallet,domain:'127.0.0.1:4173',audience:'flashpoint-local-wallet-auth-v1',origin:'http://127.0.0.1:4173',genesis:WALLET,program:WALLET,issued_at:String(now),expires_at:String(now+300),resources:['profile','privacy','x'],message:'Synthetic local ownership only'}),
  verify:async()=>({schema_version:1,token,wallet:WALLET,session_binding:'d'.repeat(64),session_version:'1',expires_at:String(now+3600),resources:['profile','privacy','x']}),
  logout:async()=>({schema_version:1,logged_out:true})
 };
 const auth=createAuthController({client,getWallet:()=>selected,now:()=>authTime});
 return {auth,requests,fetch:fetchPort,market,marketId,fixtureId,now,open,snapshot,
  setPortfolio:(row:FinancialRow)=>{portfolio=row;},setHistory:(rows:FinancialRow[])=>{history=rows;},setRanking:(rows:FinancialRow[])=>{ranking=rows;},
  setCoverage:(value:boolean)=>{complete=value;},setCard:(fn:NonNullable<typeof cardOverride>)=>{cardOverride=fn;},
  setProfile:(raw:Record<string,unknown>)=>{profileOverride=raw;},setProfileStatus:(status:number)=>{profileStatus=status;},profile:publicProfile,privateProfile:()=>privateProfile,
  setBeforePost:(fn:NonNullable<typeof beforePost>)=>{beforePost=fn;},expire:()=>{authTime=BigInt(now+3600);},switchWallet:()=>{selected={...selected!,address:OTHER};},
  paginatedHistory:()=>{history=[history[0]!,...Array.from({length:99},(_,i)=>financialRow({kind:'history',wallet:OTHER,market:getBase58Decoder().decode(new Uint8Array(32).fill(i+1)),source_id:'7',fixture_id:fixtureId,status:'resolved',terminal_time:String(now),referral:null})),financialRow({kind:'history',market:extraMarket,source_id:'7',fixture_id:fixtureId,status:'resolved',terminal_time:String(now),profit:'-500000',winnings:'400000',entitlement:'500000',claimable:'500000',refund:'0',roi:{numerator:'-500000',denominator:'1000000'},referral:null})];}
 };
}
