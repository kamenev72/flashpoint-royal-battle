import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import {MarketActivity} from '../src/markets/market-activity';
import {WalletProfile} from '../src/social/wallet-profile';

// Synthetic presentation controls; native Rust wire conformance is separate.
const wallet='11111111111111111111111111111111',sponsor='So11111111111111111111111111111111111111112',beneficiary='Vote111111111111111111111111111111111111111';
const marketId='a'.repeat(64),market=sponsor,termsHash='b'.repeat(64),outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
const receipt=()=>({signature:'1'.repeat(64),slot:'21',block_ordinal:'2',block_hash:wallet,block_time:null,finality:'confirmed',fee_payer:sponsor,network_fee_lamports:'5000',network_fee_unknown_reason:null});
const buy=()=>({outer_index:'2',market,market_id:marketId,buyer:wallet,position:wallet,outcome_id:'0',reached:'after_failure'});
const failed=()=>({kind:'failed_attempt',availability:'available',unknown_reasons:[],receipt:receipt(),requested_buys:[buy()],error:{reason:'instruction_failure',instruction_index:1,custom_code:null}});
const opening=()=>({kind:'successful_effects',availability:'available',unknown_reasons:[],payload:{kind:'eventless_opening',receipt:{...receipt(),slot:'19',finality:'finalized',signature:'2'.repeat(64),network_fee_lamports:'0'},opening:{outer_index:'0',opening_type:'position',requestor:wallet,beneficiary,subject:beneficiary,market,market_id:marketId}}});
const incomplete=()=>({kind:'incomplete_evidence',availability:'unavailable',unknown_reasons:['insufficient_finality'],receipt:{...receipt(),signature:'3'.repeat(64),network_fee_lamports:null,network_fee_unknown_reason:'missing'},requested_buys:[{...buy(),reached:'successful'}],requested_openings:[],reason:'insufficient_finality'});
function collection(view:string,rows:any[],root:'market'|'wallet'='market'):any {
 const page={schema_version:2,model_version:2,snapshot_id:'c'.repeat(64),expires_at:String(Math.floor(Date.now()/1000)+300),binding:{genesis:wallet,program:wallet,wallet:root==='wallet'?wallet:null,market:root==='market'?market:null,market_id:root==='market'?marketId:null,terms_hash:root==='market'?termsHash:null,outcome_ids:root==='market'?['0','1']:[]},view,period:'all-time',metric:null,outcome:null,as_of:'20',as_of_unix:null,commitment:'finalized',availability:'available',coverage:{source:'committed_snapshot',complete:true,origin_admitted:true,as_of:'20',census_slot:'20',intervals:[{from:'0',to:'20'}],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};
 return {page,rows};
}
afterEach(()=>{cleanup();vi.unstubAllGlobals();});
test('market v2 activity displays failed requested Buy without money effects or retry authority',()=>{
 const row=failed(),fetch=vi.fn();vi.stubGlobal('fetch',fetch);
 render(<MarketActivity collection={collection('activity',[row])} view="activity" outcomes={outcomes}/>);
 expect(screen.getByText('Transaction failed')).toBeTruthy();expect(screen.getByText(/Requested Buy.*not reached/i)).toBeTruthy();
 expect(screen.getByText('0.000005 SOL')).toBeTruthy();expect(screen.getByText(/Fee payer/)).toBeTruthy();expect(screen.getByText('Confirmed')).toBeTruthy();
 expect(screen.queryByRole('button',{name:/Buy|Retry|Share/i})).toBeNull();expect(fetch).toHaveBeenCalledTimes(0);
 expect(screen.getAllByRole('row')).toHaveLength(2);
});
test('market v2 distinguishes incomplete evidence and requestor from unsigned beneficiary',()=>{
 render(<MarketActivity collection={collection('activity',[opening(),incomplete()])} view="activity" outcomes={outcomes}/>);
 expect(screen.getByText('Opened position')).toBeTruthy();expect(screen.getByText(/Beneficiary/)).toBeTruthy();expect(screen.getByText('Evidence incomplete')).toBeTruthy();
 expect(screen.getByText('Network fee unavailable')).toBeTruthy();expect(screen.getByText('0 SOL')).toBeTruthy();
 expect(screen.queryByText(/Purchase complete|Profit|Retry/i)).toBeNull();
});
test('market v2 rejects nested foreign identity for the whole activity view',()=>{
 const row=failed();row.requested_buys[0]!.market_id='d'.repeat(64);
 render(<MarketActivity collection={collection('activity',[row])} view="activity" outcomes={outcomes}/>);
 expect(screen.getByText('Market data identity changed. Refresh the market.')).toBeTruthy();expect(screen.queryByText('Transaction failed')).toBeNull();
});
test('wallet failed-only activity remains public and never creates purchase Share or local retry',()=>{
 const summary={kind:'summary',wallet,availability:'available',unknown_reasons:[],gross_micro:'0',profit_micro:'0',roi:null,resolved_count:'0',void_refunded_volume_micro:'0'};
 const data={summary:collection('summary',[summary],'wallet'),positions:collection('positions',[],'wallet'),history:collection('history',[],'wallet'),activity:collection('activity',[failed()],'wallet')};
 const share=vi.fn(),fetch=vi.fn();vi.stubGlobal('fetch',fetch);
 render(<WalletProfile wallet={wallet} profile={null} metadataState="absent" financial={data} period="all-time" onPeriodChange={()=>{}} onShareMarket={share}/>);
 fireEvent.mouseDown(screen.getByRole('tab',{name:/Activity/}),{button:0,ctrlKey:false});
 const panel=screen.getByRole('tabpanel',{name:/Activity/});expect(within(panel).getByText('Transaction failed')).toBeTruthy();
 expect(within(panel).queryByRole('button',{name:/Buy|Retry|Share/i})).toBeNull();expect(share).toHaveBeenCalledTimes(0);expect(fetch).toHaveBeenCalledTimes(0);
});
