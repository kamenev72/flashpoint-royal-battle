import {cleanup,fireEvent,render,renderHook,screen,within} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {afterEach,expect,test,vi} from 'vitest';
import {SocialApiError,type ApiEndpoint,type AnalyticsActivityRow,type AnalyticsPositionRow,type MarketAnalyticsSnapshot} from '@flashpoint/client';
import {MarketActivity,ReferenceChange} from '../src/markets/market-activity';
import {loadMarketSnapshot,useMarketAnalytics} from '../src/api/market-queries';
import {MarketAnalyticsTabs} from '../src/markets/market-view';
import {PoolSummary} from '../src/markets/pool-summary';
const marketId='a'.repeat(64),termsHash='b'.repeat(64),market='1'.repeat(32),wallet='3'.repeat(26)+'123456',other='4'.repeat(26)+'123456',q64=1n<<64n;
const outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
function position(address=wallet):AnalyticsPositionRow{return {kind:'position',wallet:address,market,market_id:marketId,terms_hash:termsHash,source_id:'0',fixture_id:'0',status:'open',availability:'available',unknown_reasons:[],gross_micro:'3000000',buy_count:'2',outcomes:[{outcome_id:'0',shares_q64:q64.toString(),entry_gross_micro:'1000000',average_entry:{gross_micro:'1000000',shares_q64:q64.toString()},current_price_q64:(2n*q64).toString(),price_as_of_slot:'10',price_as_of_unix:null,indicative_curve_value_micro:'2000000',reference_change_num:'1000000',reference_change_den_micro:'1000000',availability:'available',unknown_reasons:[]},{outcome_id:'1',shares_q64:q64.toString(),entry_gross_micro:'2000000',average_entry:{gross_micro:'2000000',shares_q64:q64.toString()},current_price_q64:q64.toString(),price_as_of_slot:'10',price_as_of_unix:null,indicative_curve_value_micro:'1000000',reference_change_num:'-1000000',reference_change_den_micro:'2000000',availability:'available',unknown_reasons:[]}],indicative_availability:'available',indicative_unknown_reasons:[],indicative_curve_value_micro:'3000000',reference_change_num:'0',reference_change_den_micro:'3000000',terminal_time:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null};}
function collection(rows:AnalyticsPositionRow[],view:'holders'|'positions',outcome:number|null=null){const page:MarketAnalyticsSnapshot={schema_version:1,snapshot_id:'c'.repeat(64),expires_at:'9999999999',binding:{genesis:market,program:market,wallet:null,market,market_id:marketId,terms_hash:termsHash,outcome_ids:['0','1']},view,period:'all-time',metric:null,outcome:outcome===null?null:String(outcome),as_of:'10',as_of_unix:null,commitment:'finalized',availability:'available',coverage:{source:'accounting_projection',complete:true,origin_admitted:true,as_of:'10',census_slot:'10',intervals:[],unknown_reasons:[]},rows,total_rows:String(rows.length),next_cursor:null};return {page,rows};}
afterEach(()=>{cleanup();vi.restoreAllMocks();});
test('holders use per-outcome value/change while identity survives suffix and nickname collisions',()=>{
 render(<MarketActivity collection={collection([position(),position(other)],'holders',1)} view="holders" outcome={1} outcomes={outcomes}/>);
 const links=screen.getAllByRole('link');expect(links[0]!.textContent).not.toBe(links[1]!.textContent);
 expect(links.map(link=>link.getAttribute('href'))).toEqual([`/profiles/${wallet}`,`/profiles/${other}`]);
 const rows=screen.getAllByRole('row').slice(1);for(const row of rows){expect(within(row).getByText('1 USDC / 1K tokens')).toBeTruthy();expect(row.querySelector('td[data-label="Value est."]')?.firstChild?.textContent).toBe('1');expect(within(row).getByText('−50%').className).toContain('change-negative');}
});
test('whole positions show every outcome and a neutral whole change without averaging percentages',()=>{
 render(<MarketActivity collection={collection([position()],'positions')} view="positions" outcomes={outcomes} names={new Map([[wallet,'Nickname']])}/>);
 expect(screen.getByRole('link',{name:'Nickname'}).getAttribute('href')).toBe(`/profiles/${wallet}`);
 expect(screen.getByText('0%').className).toContain('change-neutral');
 const row=screen.getAllByRole('row')[1]!,cell=(label:string)=>row.querySelector(`td[data-label="${label}"]`)?.textContent;
 expect(cell('Value est.')).toBe('3');expect(cell('Total entry')).toBe('3');expect(screen.getByRole('columnheader',{name:'Total entry USDC'})).toBeTruthy();expect(screen.getByRole('columnheader',{name:'Value est. · USDC'})).toBeTruthy();expect(screen.queryByText(/\$/)).toBeNull();
 expect(screen.getByRole('columnheader',{name:'Yes tokens'})).toBeTruthy();expect(screen.getByRole('columnheader',{name:'No tokens'})).toBeTruthy();
 expect(cell('Yes tokens')).toBe('1,000');expect(cell('No tokens')).toBe('1,000');
});

test('DS3 holder mobile cells keep the column label and signed reference estimate',()=>{
 render(<MarketActivity collection={collection([position()],'holders',0)} view="holders" outcome={0} outcomes={outcomes}/>);
 const cells=screen.getAllByRole('row')[1]!.querySelectorAll('td');
 expect([...cells].map(cell=>cell.getAttribute('data-label'))).toEqual(['#','Trader','Outcome','Tokens','Value est.','Change']);
 expect(screen.getByText('+100%').className).toContain('change-positive');
 expect(screen.getByText(/Indicative curve value is a reference estimate/)).toBeTruthy();
});

test('DS3 pool stakes keep canonical binary roles and exact verified allocations without probability semantics',()=>{
 const {container}=render(<PoolSummary economics={{reserveR:3n,totalGross:3n,buyCount:2n,outcomes:[{r:1n,s:1n,p:1n},{r:2n,s:1n,p:1n}]}} outcomeLabels={['Yes','No']}/>);
 const allocations=[...container.querySelectorAll('.pool-outcome')];
 expect(allocations.map(row=>row.getAttribute('data-outcome-role'))).toEqual(['yes','no']);
 expect(allocations.map(row=>row.textContent)).toEqual(['Yes$0.000001','No$0.000002']);
 expect(screen.getByText('Pool $0.000003')).toBeTruthy();expect(screen.getByText('2 buys')).toBeTruthy();
 expect(screen.queryByRole('progressbar')).toBeNull();expect(container.textContent).not.toContain('%');
 expect(screen.getByText('Stakes are not a probability. Winners split the final pool by tokens held.')).toBeTruthy();
});
test('terminal or missing indicative basis stays unavailable rather than zero or payout',()=>{
 const row=position();row.indicative_availability='unavailable';row.indicative_unknown_reasons=['terminal_lifecycle'];row.indicative_curve_value_micro=null;row.reference_change_num=null;row.reference_change_den_micro=null;row.status='resolved';
 render(<MarketActivity collection={collection([row],'positions')} view="positions" outcomes={outcomes}/>);
 expect(screen.getAllByText('Unavailable').length).toBeGreaterThan(0);expect(screen.queryByText('0%')).toBeNull();expect(screen.queryByText('$0')).toBeNull();expect(screen.queryByText('0')).toBeNull();
});
test('market query pins all views and rejects a mixed fence without changing financial identity',async()=>{
 const base={...collection([],'positions').page,schema_version:2,model_version:2,rows:[]},reads:any[]=[],read=vi.fn(async(_endpoint:ApiEndpoint,_id:string,options:any)=>{
  reads.push(options);return {page:{...base,view:options.view,metric:options.metric??null,outcome:options.outcome===undefined?null:String(options.outcome),rows:[],total_rows:'0'},next:null};
 });
 const controller=new AbortController();const data=await loadMarketSnapshot({endpoint:'http://127.0.0.1:8080',marketId,termsHash,outcomes,outcome:0,signal:controller.signal,read,profile:async()=>null});
 expect(reads[0].snapshot).toBeUndefined();expect(reads.slice(1).every(options=>options.snapshot===base.snapshot_id)).toBe(true);
 expect([...data.holdersByOutcome.keys()]).toEqual([0,1]);
 read.mockImplementation(async(_endpoint,_id,options)=>({page:{...base,view:options.view,metric:options.metric??null,outcome:options.outcome===undefined?null:String(options.outcome),as_of:options.view==='activity'?'11':base.as_of,rows:[],total_rows:'0'},next:null}));
 await expect(loadMarketSnapshot({endpoint:'http://127.0.0.1:8080',marketId,termsHash,outcomes,outcome:0,signal:controller.signal,read,profile:async()=>null})).rejects.toThrow(/snapshot|fence/i);
});
test('late responses after a route abort cannot launch another view or publish stale data',async()=>{
 const controller=new AbortController(),base={...collection([],'positions').page,schema_version:2,model_version:2,rows:[]};
 const read=vi.fn(async(_endpoint:ApiEndpoint,_id:string,options:any)=>{controller.abort();return {page:{...base,view:options.view},next:null};});
 await expect(loadMarketSnapshot({endpoint:'http://127.0.0.1:8080',marketId,termsHash,outcomes,outcome:0,signal:controller.signal,read,profile:async()=>null})).rejects.toThrow();
 expect(read).toHaveBeenCalledTimes(1);
});
test('market tabs default to positions and comments stay read-only under keyboard selection',async()=>{
 render(<MarketAnalyticsTabs data={null} outcomes={outcomes} outcome={0} status="open"/>);
 expect(screen.getByRole('tab',{name:'Positions'}).getAttribute('aria-selected')).toBe('true');
 const comments=screen.getByRole('tab',{name:'Comments'});comments.focus();comments.click();
 await vi.waitFor(()=>expect(comments.getAttribute('aria-selected')).toBe('true'));
 expect(screen.getByText('Comments are not available yet.')).toBeTruthy();expect(screen.queryByRole('textbox')).toBeNull();
});
test('bounded metadata404 is absence while malformed/service failure stays unavailable without hiding rows',async()=>{
 const base={...collection([],'positions').page,schema_version:2,model_version:2,rows:[]},rows=[position(wallet),position(other)];
 const read=vi.fn(async(_endpoint:ApiEndpoint,_id:string,options:any)=>({page:{...base,view:options.view,metric:options.metric??null,outcome:options.outcome===undefined?null:String(options.outcome),rows:['positions','holders'].includes(options.view)?rows:[],total_rows:['positions','holders'].includes(options.view)?'2':'0'},next:null}));
 const data=await loadMarketSnapshot({endpoint:'http://127.0.0.1:8080',marketId,termsHash,outcomes,outcome:0,signal:new AbortController().signal,read,profile:async(_endpoint,address)=>{throw address===wallet?new SocialApiError(404):Error('Malformed or service unavailable');}});
 expect(data.positions.rows).toHaveLength(2);expect(data.metadataUnavailable).toEqual([other]);expect(data.names.has(wallet)).toBe(false);
});

import * as queryOwner from '@tanstack/react-query';
vi.mock('@tanstack/react-query',async(importOriginal)=>{const actual=await importOriginal<typeof import('@tanstack/react-query')>();return {...actual,useQuery:vi.fn(actual.useQuery)};});
test('market readiness reports partial child rows while retaining proven rows in one root',()=>{
 const valid=position(),unknown=position(other);unknown.indicative_availability='unavailable';unknown.indicative_unknown_reasons=['missing_price'];unknown.indicative_curve_value_micro=null;unknown.reference_change_num=null;unknown.reference_change_den_micro=null;
 const positions=collection([valid,unknown],'positions'),empty={...collection([],'positions'),page:{...collection([],'positions').page,view:'history' as const}};
 const data={history:empty,positions,activity:empty,multiples:empty,profits:empty,holdersByOutcome:new Map([[0,collection([valid],'holders',0)],[1,collection([unknown],'holders',1)]]),names:new Map<string,string|null>(),metadataUnavailable:[],metadataLimited:false};
 const query=vi.mocked(queryOwner.useQuery).mockReturnValue({data,isFetching:false,isError:false} as ReturnType<typeof queryOwner.useQuery>);
 const context={endpoint:'http://127.0.0.1:8080',marketId,termsHash,outcomes,outcome:0};
 const view=renderHook(()=>useMarketAnalytics(context));expect(view.result.current.state).toBe('partial');expect(view.result.current.data?.positions.rows[0]).toBe(valid);expect(view.result.current.reason).toContain('unavailable values remain unknown');
 unknown.indicative_availability='available';unknown.indicative_unknown_reasons=[];query.mockReturnValue({data,isFetching:false,isError:false} as ReturnType<typeof queryOwner.useQuery>);view.rerender();expect(view.result.current.state).toBe('ready');
});

function tabsData(){
 const base=collection([],'positions').page,empty={page:{...base,view:'history' as const},rows:[]},activity={page:{...base,view:'activity' as const,total_rows:'1082'},rows:[]};
 return {history:empty,positions:collection([position(),position(other)],'positions'),activity,multiples:empty,profits:empty,holdersByOutcome:new Map([[0,collection([position()],'holders',0)],[1,collection([position(),position(other)],'holders',1)]]),names:new Map<string,string|null>(),metadataUnavailable:[],metadataLimited:false};
}
// FP-060 step 4: real data uses the DS3.5 order — Positions first and selected.
test('DS3.5 tab strip orders positions first and draws counters only from complete verified totals, outside the tab name',()=>{
 const data=tabsData(),ui=render(<MarketAnalyticsTabs data={data} outcomes={outcomes} outcome={0} status="open"/>);
 expect(screen.getAllByRole('tab').map(tab=>tab.textContent)).toEqual(['Positions2','Top Holders1','Activity1,082','Comments']);
 expect(screen.getByRole('tab',{name:'Positions'}).getAttribute('aria-selected')).toBe('true');expect(screen.getByRole('tab',{name:'Activity'})).toBeTruthy();
 const partial={...data,positions:{...data.positions,page:{...data.positions.page,coverage:{...data.positions.page.coverage,complete:false}}},activity:{...data.activity,page:{...data.activity.page,total_rows:'not-a-count'}}};
 ui.rerender(<MarketAnalyticsTabs data={partial} outcomes={outcomes} outcome={0} status="open"/>);
 expect(screen.getAllByRole('tab').map(tab=>tab.textContent)).toEqual(['Positions','Top Holders1','Activity','Comments']);
 ui.rerender(<MarketAnalyticsTabs data={null} outcomes={outcomes} outcome={0} status="open"/>);
 expect(screen.getAllByRole('tab').map(tab=>tab.textContent)).toEqual(['Positions','Top Holders','Activity','Comments']);
});
test('holder outcome is a compact keyboard radio group that switches the per-outcome table and counter',async()=>{
 const user=userEvent.setup();render(<MarketAnalyticsTabs data={tabsData()} outcomes={outcomes} outcome={0} status="open"/>);
 await user.click(screen.getByRole('tab',{name:'Top Holders'}));
 expect(screen.queryByRole('combobox')).toBeNull();
 const group=screen.getByRole('radiogroup',{name:'Holders of outcome'}),yes=within(group).getByRole('radio',{name:'Yes holders'});
 expect(yes.getAttribute('aria-checked')).toBe('true');expect(screen.getByRole('table',{name:'Top holders · Yes'})).toBeTruthy();
 // Radix defers roving focus; keep the real key held until that focus arrives.
 await user.click(yes);await user.keyboard('{ArrowRight>}');
 await vi.waitFor(()=>expect(within(group).getByRole('radio',{name:'No holders'}).getAttribute('aria-checked')).toBe('true'));await user.keyboard('{/ArrowRight}');
 expect(screen.getByRole('table',{name:'Top holders · No'})).toBeTruthy();expect(screen.getAllByRole('tab')[1]!.textContent).toBe('Top Holders2');
 await user.click(screen.getByRole('tab',{name:'Positions'}));expect(screen.queryByRole('radiogroup',{name:'Holders of outcome'})).toBeNull();
});
test('connected wallet row carries a You tag while the full address is linked and copied, never printed',async()=>{
 const writeText=vi.fn(async()=>{throw Error('denied');});Object.defineProperty(navigator,'clipboard',{value:{writeText},configurable:true});
 render(<MarketActivity collection={collection([position(),position(other)],'holders',0)} view="holders" outcome={0} outcomes={outcomes} wallet={other}/>);
 const rows=screen.getAllByRole('row').slice(1);
 expect(rows[1]!.className).toContain('is-you');expect(within(rows[1]!).getByText('You')).toBeTruthy();expect(within(rows[0]!).queryByText('You')).toBeNull();
 expect(rows[0]!.querySelector('td.dt-rank')?.textContent).toBe('1');expect(within(rows[0]!).getByText('Yes')).toBeTruthy();
 expect(screen.queryByText(wallet)).toBeNull();expect(screen.queryByText(other)).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:`Copy address ${wallet}`}));
 const status=await screen.findByRole('status');expect(writeText).toHaveBeenCalledWith(wallet);expect(status.textContent).toContain(wallet);
 Object.defineProperty(navigator,'clipboard',{value:undefined,configurable:true});
});
test('reference change keeps the sign of tiny moves, uses a true minus and keeps the exact ratio off the visible text',()=>{
 render(<><ReferenceChange numerator="1" denominator="10000" available/><ReferenceChange numerator="-1" denominator="10000" available/><ReferenceChange numerator="-14" denominator="1000" available/><ReferenceChange numerator={null} denominator={null} available={false}/></>);
 expect(screen.getByText('+<0.1%').className).toContain('change-positive');expect(screen.getByText('−<0.1%').className).toContain('change-negative');
 const loss=screen.getByText('−1.4%');expect(loss.className).toContain('change-negative');expect(loss.getAttribute('title')).toBe('Exact change vs entry -14/1000');
 expect(screen.getByText('Unavailable').className).toContain('change-unavailable');expect(screen.queryByText(/^Gain|^Loss/)).toBeNull();
});
test('activity rows show UTC time, the verified event with its outcome, exact amount and average price without a fabricated tx link',()=>{
 const row:AnalyticsActivityRow={kind:'activity',market,market_id:marketId,terms_hash:termsHash,outcome_id:'1',causal_id:{slot:'10',block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:'Bought',block_time:'0',authority:wallet,gross_micro:'2000000',shares_q64:(2n*q64).toString(),stored_p_q64:q64.toString(),availability:'available',unknown_reasons:[]};
 const base=collection([],'positions').page;
 render(<MarketActivity collection={{page:{...base,view:'activity',rows:[row],total_rows:'1'},rows:[row]}} view="activity" outcomes={outcomes} wallet={wallet}/>);
 const body=screen.getAllByRole('row')[1]!,cell=(label:string)=>body.querySelector(`td[data-label="${label}"]`)?.textContent;
 expect(cell('Time UTC')).toBe('00:00:00');expect(cell('Action')).toBe('BoughtNo');expect(cell('Amount USDC')).toBe('2');expect(cell('Tokens')).toBe('2,000');expect(cell('Avg price')).toBe('1');
 expect(within(body).getAllByRole('link')).toHaveLength(1);expect(body.className).toContain('is-you');
 expect(screen.getAllByRole('columnheader').map(head=>head.textContent)).toEqual(['Time UTC','Trader','Action','Amount USDC','Tokens','Avg price']);
});

test('Q64 prices outside the formatter range stay unavailable instead of throwing',()=>{
 const huge=((1n<<128n)).toString();
 const row:AnalyticsActivityRow={kind:'activity',market,market_id:marketId,terms_hash:termsHash,outcome_id:'0',causal_id:{slot:'10',block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:'Bought',block_time:'0',authority:wallet,gross_micro:'18446744073709551615',shares_q64:'1',stored_p_q64:q64.toString(),availability:'available',unknown_reasons:[]};
 const base=collection([],'positions').page;
 const ui=render(<MarketActivity collection={{page:{...base,view:'activity',rows:[row],total_rows:'1'},rows:[row]}} view="activity" outcomes={outcomes}/>);
 const avg=screen.getAllByRole('row')[1]!.querySelector('td[data-label="Avg price"]')!;
 expect(avg.textContent).toBe('—');expect(avg.getAttribute('title')).toContain('unavailable');
 const holder=position();holder.outcomes[0]!.current_price_q64=huge;
 ui.rerender(<MarketActivity collection={collection([holder],'holders',0)} view="holders" outcome={0} outcomes={outcomes}/>);
 const cell=screen.getAllByRole('row')[1]!.querySelector('td[data-label="Value est."]')!;
 expect(cell.getAttribute('title')).toBe('Indicative curve value · curve price unavailable');expect(cell.textContent).not.toContain('USDC / 1K tokens');
});
test('Top Holders shows one visible curve price for the selected outcome and a dash when unavailable or terminal',async()=>{
 const user=userEvent.setup(),data=tabsData(),ui=render(<MarketAnalyticsTabs data={data} outcomes={outcomes} outcome={0} status="open"/>);
 await user.click(screen.getByRole('tab',{name:'Top Holders'}));
 const price=()=>document.querySelector('.market-holder-price-value')?.textContent;
 expect(screen.getByText('Curve price')).toBeTruthy();expect(price()).toBe('2 USDC / 1K tokens');
 await user.click(screen.getByRole('radio',{name:'No holders'}));await vi.waitFor(()=>expect(price()).toBe('1 USDC / 1K tokens'));
 ui.rerender(<MarketAnalyticsTabs data={data} outcomes={outcomes} outcome={1} status="resolved"/>);await user.click(screen.getByRole('tab',{name:'Top Holders'}));expect(price()).toBe('—');
 const split=position(other);split.outcomes[1]!.current_price_q64=(3n*q64).toString();
 ui.rerender(<MarketAnalyticsTabs data={{...data,holdersByOutcome:new Map([[0,collection([position()],'holders',0)],[1,collection([position(),split],'holders',1)]])}} outcomes={outcomes} outcome={1} status="open"/>);
 await user.click(screen.getByRole('tab',{name:'Top Holders'}));expect(price()).toBe('—');
 await user.click(screen.getByRole('tab',{name:'Positions'}));expect(document.querySelector('.market-holder-price')).toBeNull();
});

test('market-level terminal status hides every estimate even when rows still say open',async()=>{
 const rows=[position(),position(other)];expect(rows.every(row=>row.status==='open'&&row.indicative_availability==='available')).toBe(true);
 const ui=render(<MarketActivity collection={collection(rows,'holders',0)} view="holders" outcome={0} outcomes={outcomes} terminal/>);
 const check=(value='Value est.',change='Change',changeText='Unavailable')=>{const table=screen.getByRole('table');
  for(const row of within(table).getAllByRole('row').slice(1)){expect(row.querySelector(`td[data-label="${value}"]`)?.textContent).toBe('Unavailable');expect(row.querySelector(`td[data-label="${change}"] [class^=change-]`)?.textContent).toBe(changeText);}
  expect(table.textContent).not.toMatch(/USDC\/share|[+−]\d|%/);};
 check();
 ui.rerender(<MarketActivity collection={collection(rows,'positions')} view="positions" outcomes={outcomes} terminal/>);check();
 // Settled market, rows without native winnings/refund: payout and refund stay unavailable, never estimated; VOID is excluded from ROI.
 ui.rerender(<MarketAnalyticsTabs data={tabsData()} outcomes={outcomes} outcome={0} status="resolved"/>);check('Payout','ROI');
 ui.rerender(<MarketAnalyticsTabs data={tabsData()} outcomes={outcomes} outcome={0} status="void"/>);check('Refund','ROI','Excluded');
 for(const status of ['resolved','void']){ui.rerender(<MarketAnalyticsTabs data={tabsData()} outcomes={outcomes} outcome={0} status={status}/>);fireEvent.mouseDown(screen.getByRole('tab',{name:'Top Holders'}),{button:0,ctrlKey:false});expect(document.querySelector('.market-holder-price-value')?.textContent).toBe('—');}
 ui.rerender(<MarketAnalyticsTabs data={tabsData()} outcomes={outcomes} outcome={0} status="open"/>);
 expect(screen.getAllByRole('table')[0]!.querySelector('td[data-label="Value est."]')?.textContent).not.toBe('Unavailable');
});
// FP-039 demo fix (operator, 2026-10-14): MODEL compact lists show 10 rows first, split into two columns, with "Show all N"; production markup is unchanged.
test('compact MODEL holders show the top 10 in two tables with continuous ranks and expand to all rows',()=>{
 const rows=[...'abcdefghijkm'].map(c=>position('5'.repeat(26)+c+'23456'));
 const ui=render(<MarketActivity collection={collection(rows,'holders',0)} view="holders" outcome={0} outcomes={outcomes} compact/>);
 expect(document.querySelectorAll('.dt-split[data-columns="2"] table')).toHaveLength(2);expect(document.querySelectorAll('tbody tr')).toHaveLength(10);
 expect([...document.querySelectorAll('td.dt-rank')].map(td=>td.textContent)).toEqual(['1','2','3','4','5','6','7','8','9','10']);
 fireEvent.click(screen.getByRole('button',{name:'Show all 12'}));expect(document.querySelectorAll('tbody tr')).toHaveLength(12);expect(screen.getByRole('button',{name:'Show top 10'})).toBeTruthy();
 ui.rerender(<MarketActivity collection={collection(rows,'holders',0)} view="holders" outcome={0} outcomes={outcomes}/>);expect(document.querySelector('.dt-split')).toBeNull();expect(document.querySelectorAll('tbody tr')).toHaveLength(12);expect(screen.queryByRole('button',{name:/Show all/})).toBeNull();
});
// operator 2026-10-14 round 2: MODEL tables are compact (# | Trader | Shares | Value | ROI), "Change" is "ROI", Positions is the first tab,
// the long indicative footnote is replaced by one muted line shown only before settlement, and settled ROI has real signs.
function settledRow(address:string,status:'resolved'|'void',shares:readonly [bigint,bigint],winnings:string|null):AnalyticsPositionRow {
 const row=position(address);
 return {...row,status,outcomes:row.outcomes.map((item,index)=>({...item,shares_q64:String(shares[index]),current_price_q64:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,availability:'unavailable' as const,unknown_reasons:['terminal_lifecycle']})),indicative_availability:'unavailable',indicative_unknown_reasons:['terminal_lifecycle'],indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null,winnings_micro:status==='void'?'0':winnings,refund_micro:status==='void'?row.gross_micro:'0',
  // Keeper accounting: entitlement = winnings + cashback, profit = entitlement − gross (accounting.rs); VOID refunds the gross
  // with profit '0' (read-api.ts VOID rule); nothing is paid yet, so the whole entitlement is claimable.
  cashback_micro:'0',entitlement_micro:status==='void'?row.gross_micro:winnings,profit_micro:status==='void'?'0':winnings===null?null:String(BigInt(winnings)-BigInt(row.gross_micro!)),
  paid_micro:status==='void'||winnings!==null?'0':null,claimable_micro:status==='void'?row.gross_micro:winnings};
}
const cellText=(row:Element,label:string)=>row.querySelector(`td[data-label="${label}"]`)?.textContent;
const roiClass=(row:Element)=>row.querySelector('td[data-label="ROI"] [class^=change-]')?.className;
test('operator 2026-10-14 round 2: compact MODEL holders use # | Trader | Shares | Value est. | ROI, short mono names, 2-decimal numbers and a one-line note',()=>{
 const names=new Map<string,string|null>([[wallet,'MODEL trader 417'],[other,'MODEL trader 5']]);
 render(<MarketActivity collection={collection([position(),position(other)],'holders',0)} view="holders" outcome={0} outcomes={outcomes} names={names} compact/>);
 const table=screen.getByRole('table',{name:'Top holders · Yes'});
 /* operator 2026-10-14 round 4: TOKENS, never shares */expect([...table.querySelectorAll('th')].map(th=>th.textContent)).toEqual(['#','Trader','Tokens','Value est.','ROI']);
 const row=within(table).getAllByRole('row')[1]!;
 expect([...row.querySelectorAll('td')].map(cell=>cell.getAttribute('data-label'))).toEqual(['#','Trader','Tokens','Value est.','ROI']);
 expect(within(row).getByRole('link').textContent).toBe('T-417');expect(within(row).getByRole('link').getAttribute('title')).toBe(`MODEL trader 417 · ${wallet}`);
 expect(row.querySelector('.dt-avatar')?.textContent).toBe('M');
 expect(cellText(row,'Tokens')).toBe('1,000');expect(cellText(row,'Value est.')).toBe('2.00');expect(roiClass(row)).toBe('change-positive');
 expect(document.querySelector('td[data-label="Change"]')).toBeNull();
 expect(screen.queryByText(/Indicative curve value is a reference estimate/)).toBeNull();
 expect(screen.getByText('Value est. (USDC) = tokens ÷ 1,000 × curve price (USDC / 1K tokens) until settlement')).toBeTruthy();
});
test('operator 2026-10-14 round 2: settled MODEL holders — winner gets the native payout and positive ROI, loser 0.00 and −100%, void refunds at 0%',()=>{
 const both=settledRow(wallet,'resolved',[q64,q64],'5000000'),noOnly=settledRow(other,'resolved',[0n,q64],'0');
 const ui=render(<MarketActivity collection={collection([both],'holders',0)} view="holders" outcome={0} outcomes={outcomes} terminal compact settled="resolved" winner={0}/>);
 let row=screen.getAllByRole('row')[1]!;
 expect([...document.querySelectorAll('th')].map(th=>th.textContent)).toEqual(['#','Trader','Tokens','Payout','ROI']);
 expect(cellText(row,'Payout')).toBe('5.00');expect(roiClass(row)).toBe('change-positive');expect(cellText(row,'ROI')).toMatch(/^×5\.00$//* operator 2026-10-14 round 3: ROI > +100% shows the payout multiple */);
 ui.rerender(<MarketActivity collection={collection([both,noOnly],'holders',1)} view="holders" outcome={1} outcomes={outcomes} terminal compact settled="resolved" winner={0}/>);
 for(row of screen.getAllByRole('row').slice(1)){expect(cellText(row,'Payout')).toBe('0.00');expect(roiClass(row)).toBe('change-negative');expect(cellText(row,'ROI')).toMatch(/^−100(\.0)?%/);}
 // Whole wallet-market positions: payout = native winnings vs whole entry.
 ui.rerender(<MarketActivity collection={collection([both,noOnly],'positions')} view="positions" outcomes={outcomes} terminal compact settled="resolved" winner={0}/>);
 const [winnerRow,loserRow]=screen.getAllByRole('row').slice(1);
 expect(cellText(winnerRow!,'Payout')).toBe('5.00');expect(roiClass(winnerRow!)).toBe('change-positive');
 expect(cellText(loserRow!,'Payout')).toBe('0.00');expect(roiClass(loserRow!)).toBe('change-negative');
 // Unknown winner never guesses: unavailable, no sign.
 ui.rerender(<MarketActivity collection={collection([both],'holders',0)} view="holders" outcome={0} outcomes={outcomes} terminal compact settled="resolved" winner={null}/>);
 row=screen.getAllByRole('row')[1]!;expect(cellText(row,'Payout')).toBe('—');expect(roiClass(row)).toBe('change-unavailable');
 // Void: that outcome's own entry is refunded, ROI 0%.
 ui.rerender(<MarketActivity collection={collection([settledRow(wallet,'void',[q64,q64],null)],'holders',0)} view="holders" outcome={0} outcomes={outcomes} terminal compact settled="void"/>);
 row=screen.getAllByRole('row')[1]!;expect(cellText(row,'Refund')).toBe('1.00');expect(roiClass(row)).toBe('change-neutral');
 expect(screen.queryByText(/until settlement/)).toBeNull();
});
test('operator 2026-10-14 round 2: MODEL tabs open on Positions first, show one MODEL traders note and derive the winner from native winnings',()=>{
 const yesOnly=settledRow('6'.repeat(26)+'123456','resolved',[q64,0n],'4000000'),both=settledRow(wallet,'resolved',[q64,q64],'5000000'),noOnly=settledRow(other,'resolved',[0n,q64],'0');
 const data=tabsData(),ui=render(<MarketAnalyticsTabs data={data} outcomes={outcomes} outcome={0} status="open" evidence="model"/>);
 expect(screen.getAllByRole('tab').map(tab=>tab.textContent)).toEqual(['Positions2','Top Holders1','Activity1,082','Comments']);
 expect(screen.getByRole('tab',{name:'Positions'}).getAttribute('aria-selected')).toBe('true');
 expect(screen.getAllByText('MODEL traders')).toHaveLength(1);
 const settled={...data,positions:collection([yesOnly,both,noOnly],'positions'),holdersByOutcome:new Map([[0,collection([yesOnly,both],'holders',0)],[1,collection([both,noOnly],'holders',1)]])};
 ui.rerender(<MarketAnalyticsTabs data={settled} outcomes={outcomes} outcome={0} status="resolved" evidence="model"/>);
 expect([...document.querySelectorAll('tbody tr')].map(row=>roiClass(row))).toEqual(['change-positive','change-positive','change-negative']);
 // Real data (FP-060 step 4) uses the same order, without the MODEL note.
 ui.rerender(<MarketAnalyticsTabs data={data} outcomes={outcomes} outcome={0} status="open"/>);
 expect(screen.getAllByRole('tab').map(tab=>tab.textContent)).toEqual(['Positions2','Top Holders1','Activity1,082','Comments']);expect(screen.queryByText('MODEL traders')).toBeNull();
});
test('operator 2026-10-14 round 2: compact MODEL tables use a grid column template and never a horizontal scroller',async()=>{
 const rows=[...'abcdefghijkm'].map(c=>position('5'.repeat(26)+c+'23456'));
 render(<MarketActivity collection={collection(rows,'holders',0)} view="holders" outcome={0} outcomes={outcomes} compact/>);
 for(const table of document.querySelectorAll('table')){expect(table.classList.contains('dt-compact')).toBe(true);expect(table.getAttribute('style')).toContain('--dt-cols: minmax(1.5rem,auto) minmax(5.5rem,1fr) auto auto auto');}
 expect(document.querySelector('.dt-split-host>.dt-split')).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'Show all 12'}));expect(document.querySelector('.dt-split')?.getAttribute('data-expanded')).toBe('true');
 const {readFileSync}=await import('node:fs'),{resolve}=await import('node:path');const css=readFileSync(resolve(import.meta.dirname,'../src/styles/ds33-tabs.css'),'utf8');
 const compactRules=css.slice(css.indexOf('.dt-split-host {'));
 expect(compactRules).toContain('.dt-split-host .dt-wrap {overflow:visible;}');
 expect(compactRules).toContain('.dt-split .dt.dt-compact {display:grid;grid-template-columns:var(--dt-cols);');
 expect(compactRules).toContain('grid-template-columns:subgrid');
 expect(compactRules).toContain('@container (min-width:54rem)');
 expect(compactRules).toContain('.dt-split[data-expanded=true] {max-height:25rem;overflow-y:auto;overflow-x:hidden;');
 expect(compactRules).toContain('.dt.dt-compact :is(th,td) {display:block;width:auto;min-width:0;overflow:hidden;');
 expect(compactRules).not.toMatch(/overflow-x:\s*auto/);
});
test('operator 2026-10-14 round 2: compact MODEL activity rows are time · trader · side · USDC · shares with short names',()=>{
 const row:AnalyticsActivityRow={kind:'activity',market,market_id:marketId,terms_hash:termsHash,outcome_id:'1',causal_id:{slot:'10',block_ordinal:'0',outer_index:'0',inner_ordinal:'0'},event_kind:'Bought',block_time:'0',authority:wallet,gross_micro:'1234567890',shares_q64:(2n*q64).toString(),stored_p_q64:q64.toString(),availability:'available',unknown_reasons:[]};
 const base=collection([],'positions').page;
 render(<MarketActivity collection={{page:{...base,view:'activity',total_rows:'1'},rows:[row]}} view="activity" outcomes={outcomes} names={new Map([[wallet,'MODEL trader 9']])} compact/>);
 expect([...document.querySelectorAll('th')].map(th=>th.textContent)).toEqual(['Time UTC','Trader','Side','USDC','Tokens']);
 const cells=[...document.querySelectorAll('tbody td')].map(td=>td.querySelector('a')?.textContent??td.textContent);
 expect(cells).toEqual(['00:00:00','T-9','No','1,234.57','2,000']);expect(document.querySelector('tbody .dt-avatar')?.textContent).toBe('M');
 expect(document.querySelector('table')?.getAttribute('style')).toContain('--dt-cols: auto minmax(5.5rem,1fr) auto auto auto');
});
test('operator 2026-10-14 round 2: answer known before settlement (pool frozen) — winner shows the frozen pool payout, loser 0.00 and −100%, never both plus',()=>{
 const paused=(address:string,shares:readonly [bigint,bigint]):AnalyticsPositionRow=>{const row=position(address);return {...row,status:'paused',outcomes:row.outcomes.map((item,index)=>({...item,shares_q64:String(shares[index])}))};};
 const both=paused(wallet,[q64,q64]),noOnly=paused(other,[0n,q64]),decided={winner:0,payoutPerShareQ64:3n*q64};
 const data={...tabsData(),positions:collection([both,noOnly],'positions'),holdersByOutcome:new Map([[0,collection([both],'holders',0)],[1,collection([both,noOnly],'holders',1)]])};
 render(<MarketAnalyticsTabs data={data} outcomes={outcomes} outcome={0} status="paused" evidence="model" decided={decided}/>);
 // Positions (first tab): whole wallet — 1 winning share × 3.00 vs 3.00 entry = 0%; NO-only wallet = 0.00, −100%.
 const [a,b]=screen.getAllByRole('row').slice(1);
 expect(cellText(a!,'Payout')).toBe('3.00');expect(roiClass(a!)).toBe('change-neutral');
 expect(cellText(b!,'Payout')).toBe('0.00');expect(roiClass(b!)).toBe('change-negative');
 expect(screen.queryByText(/until settlement/)).toBeNull();
 const ui=render(<MarketActivity collection={collection([both],'holders',0)} view="holders" outcome={0} outcomes={outcomes} compact settled="decided" winner={0} payoutPerShareQ64={3n*q64}/>);
 let row=within(ui.container).getAllByRole('row')[1]!;expect(cellText(row,'Payout')).toBe('3.00');expect(roiClass(row)).toBe('change-positive');expect(cellText(row,'ROI')).toMatch(/^×3\.00$//* operator 2026-10-14 round 3: ROI > +100% shows the payout multiple */);
 ui.rerender(<MarketActivity collection={collection([both,noOnly],'holders',1)} view="holders" outcome={1} outcomes={outcomes} compact settled="decided" winner={0} payoutPerShareQ64={3n*q64}/>);
 for(row of within(ui.container).getAllByRole('row').slice(1)){expect(cellText(row,'Payout')).toBe('0.00');expect(roiClass(row)).toBe('change-negative');}
});

// FP-060 step 4: real-data tabs — 10 rows + "Show all N" without the MODEL split, ROI only for RESOLVED from native
// winnings, VOID refunds shown from the native refund and excluded from ROI, open positions keep the indicative change.
test('real-data tables page 10 rows with Show all N and keep production columns',()=>{
 const rows=[...'abcdefghijkm'].map(c=>position('5'.repeat(26)+c+'23456'));
 render(<MarketActivity collection={collection(rows,'holders',0)} view="holders" outcome={0} outcomes={outcomes} paged/>);
 expect(document.querySelector('.dt-split')).toBeNull();expect(document.querySelectorAll('table')).toHaveLength(1);expect(document.querySelectorAll('tbody tr')).toHaveLength(10);
 expect([...document.querySelectorAll('thead th')].map(th=>th.textContent)).toEqual(['#','Trader','Outcome','Tokens','Value est. · USDC','Change']);
 fireEvent.click(screen.getByRole('button',{name:'Show all 12'}));expect(document.querySelectorAll('tbody tr')).toHaveLength(12);
 expect([...document.querySelectorAll('td.dt-rank')].map(td=>td.textContent).at(-1)).toBe('12');
 fireEvent.click(screen.getByRole('button',{name:'Show top 10'}));expect(document.querySelectorAll('tbody tr')).toHaveLength(10);
});
test('real-data RESOLVED rows show the native payout and ROI; losers pay 0; unknown winnings stay unavailable',()=>{
 const both=settledRow(wallet,'resolved',[q64,q64],'5000000'),noOnly=settledRow(other,'resolved',[0n,q64],'0'),unknown=settledRow('6'.repeat(26)+'123456','resolved',[q64,0n],null);
 const ui=render(<MarketActivity collection={collection([both,noOnly,unknown],'positions')} view="positions" outcomes={outcomes} terminal settled="resolved" winner={0} paged/>);
 expect([...document.querySelectorAll('thead th')].map(th=>th.textContent).slice(-3)).toEqual(['Total entry USDC','Payout USDC','ROI']);
 const [a,b,c]=screen.getAllByRole('row').slice(1);
 expect(cellText(a!,'Payout')).toBe('5');expect(cellText(a!,'ROI')).toMatch(/^\+66\.\d%/);expect(roiClass(a!)).toBe('change-positive');
 expect(cellText(b!,'Payout')).toBe('0');expect(cellText(b!,'ROI')).toMatch(/^−100(\.0)?%/);
 // Winner held but no native winnings: no estimate.
 expect(cellText(c!,'Payout')).toBe('Unavailable');expect(roiClass(c!)).toBe('change-unavailable');
 expect(screen.getByText('Payout from native accounting (winnings plus cashback); ROI vs entry incl. Flashpoint fee. VOID refunds · excluded from ROI.')).toBeTruthy();
 // Holders of the winning outcome: native winnings vs that outcome's entry; the losing outcome pays 0.
 ui.rerender(<MarketActivity collection={collection([both],'holders',0)} view="holders" outcome={0} outcomes={outcomes} terminal settled="resolved" winner={0} paged/>);
 let row=screen.getAllByRole('row')[1]!;expect(cellText(row,'Payout')).toBe('5');expect(cellText(row,'ROI')).toMatch(/^\+400(\.0)?%/);
 ui.rerender(<MarketActivity collection={collection([both],'holders',1)} view="holders" outcome={1} outcomes={outcomes} terminal settled="resolved" winner={null} paged/>);
 row=screen.getAllByRole('row')[1]!;expect(cellText(row,'Payout')).toBe('Unavailable');expect(roiClass(row)).toBe('change-unavailable');
});
// FP-060 Done-when 6 audit: the settled payout and ROI are the keeper's own numbers, so creator-link cashback counts exactly as in
// the keeper and Your position; a result the keeper has not fixed (profit null) shows no ROI.
test('real-data RESOLVED payout and ROI include cashback from keeper accounting; an unfixed profit stays unavailable',()=>{
 const winner={...settledRow(wallet,'resolved',[q64,0n],'5000000'),cashback_micro:'15000',entitlement_micro:'5015000',profit_micro:'2015000'};
 const loser={...settledRow(other,'resolved',[0n,q64],'0'),cashback_micro:'15000',entitlement_micro:'15000',profit_micro:'-2985000'};
 // BonusPending as the keeper serves it: an unavailable row with every money field null (read_api.rs gates them on availability).
 const base=settledRow('6'.repeat(26)+'123456','resolved',[q64,0n],null);
 const pending:AnalyticsPositionRow={...base,availability:'unavailable',unknown_reasons:['bonus_pending'],gross_micro:null,buy_count:null,winnings_micro:null,cashback_micro:null,entitlement_micro:null,profit_micro:null,roi:null,result_multiple:null,refund_micro:null,paid_micro:null,claimable_micro:null,
  outcomes:base.outcomes.map(item=>({...item,shares_q64:null,entry_gross_micro:null,average_entry:null,current_price_q64:null,indicative_curve_value_micro:null,reference_change_num:null,reference_change_den_micro:null}))};
 render(<MarketActivity collection={collection([winner,loser,pending],'positions')} view="positions" outcomes={outcomes} terminal settled="resolved" winner={0} paged/>);
 const [a,b,c]=screen.getAllByRole('row').slice(1);
 expect(cellText(a!,'Payout')).toBe('5.015');expect(cellText(a!,'ROI')).toMatch(/^\+67\.\d/);
 expect(cellText(b!,'Payout')).toBe('0.015');expect(cellText(b!,'ROI')).toMatch(/^−99\.5/);
 expect(cellText(c!,'Payout')).toBe('Unavailable');expect(roiClass(c!)).toBe('change-unavailable');
});
// Review of 7cd4f07: the analytics snapshot can lag the 10 s /markets status, so a resolved market may still list paused rows.
// Those rows carry no terminal money: Positions shows Unavailable, never a derived 0 / −100% that ignores cashback.
test('real-data rows still paused under a RESOLVED market show no derived payout or ROI',()=>{
 const lagging=(address:string,shares:readonly [bigint,bigint])=>({...settledRow(address,'resolved',shares,null),status:'paused' as const,winnings_micro:null,refund_micro:null,entitlement_micro:null,profit_micro:null,cashback_micro:null});
 const ui=render(<MarketActivity collection={collection([lagging(wallet,[q64,0n]),lagging(other,[0n,q64])],'positions')} view="positions" outcomes={outcomes} terminal settled="resolved" winner={0} paged/>);
 for(const row of screen.getAllByRole('row').slice(1)){expect(cellText(row,'Payout')).toBe('Unavailable');expect(roiClass(row)).toBe('change-unavailable');expect(row.textContent).not.toMatch(/−100/);}
 // Top Holders states its own payout rule: winnings per outcome, cashback counted in Positions.
 ui.rerender(<MarketActivity collection={collection([settledRow(wallet,'resolved',[q64,0n],'5000000')],'holders',0)} view="holders" outcome={0} outcomes={outcomes} terminal settled="resolved" winner={0} paged/>);
 expect(screen.getByText('Payout from native winnings per outcome; cashback is counted in Positions. ROI vs entry incl. Flashpoint fee. VOID refunds · excluded from ROI.')).toBeTruthy();
 expect(screen.queryByText(/winnings plus cashback/)).toBeNull();
});
test('real-data VOID rows show the native refund, exclude it from ROI and keep the VOID disclosure',()=>{
 const refunded={...settledRow(wallet,'void',[q64,q64],null),refund_micro:'3000000'},missing={...settledRow(other,'void',[q64,0n],null),refund_micro:null};
 const ui=render(<MarketActivity collection={collection([refunded,missing],'positions')} view="positions" outcomes={outcomes} terminal settled="void" paged/>);
 expect([...document.querySelectorAll('thead th')].map(th=>th.textContent).slice(-2)).toEqual(['Refund USDC','ROI']);
 const [a,b]=screen.getAllByRole('row').slice(1);
 expect(cellText(a!,'Refund')).toBe('3');expect(cellText(b!,'Refund')).toBe('Unavailable');
 for(const row of [a!,b!]){expect(cellText(row,'ROI')).toBe('ExcludedVOID refund');expect(row.textContent).not.toMatch(/%|×/);}
 expect(screen.getByText('VOID refunds · excluded from ROI')).toBeTruthy();
 // Per-outcome holders have no native refund field: unavailable, never the entry.
 ui.rerender(<MarketActivity collection={collection([refunded],'holders',0)} view="holders" outcome={0} outcomes={outcomes} terminal settled="void" paged/>);
 expect(cellText(screen.getAllByRole('row')[1]!,'Refund')).toBe('Unavailable');
});
test('real-data open positions keep the indicative change and never call it ROI',()=>{
 render(<MarketActivity collection={collection([position()],'positions')} view="positions" outcomes={outcomes} paged/>);
 expect(screen.queryByRole('columnheader',{name:'ROI'})).toBeNull();expect(screen.getByRole('columnheader',{name:'Change'})).toBeTruthy();
 expect(screen.getByText(/Indicative curve value is a reference estimate/)).toBeTruthy();
});
