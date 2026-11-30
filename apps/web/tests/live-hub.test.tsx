/** Pure display fixtures are simulated; canonical SDK proof stays in actual App tests. */
import {afterEach,expect,test} from 'vitest';
import {cleanup,render,screen,within} from '@testing-library/react';
import type {ImmutableTerms,MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import {LiveHub} from '../src/home/live-hub';
import {marketDisplay} from '../src/display/teams';
import {nativeProjection} from './fixtures/synthetic-wallet';
afterEach(cleanup);
function fixture(source=7,id='9223372036854775808'){
 const p=structuredClone(nativeProjection);p.source_id=source;p.fixture_id=id;
 p.match={period:'second_half',clock_ms:'3300000',score:[1,0],timeline:[{side:1,period:2,clock_ms:'3240000',confirmed:true,valid:true},{side:2,period:2,clock_ms:'3260000',confirmed:true,valid:false}],var_active:false,healthy:true};
 p.markets=p.markets.map(row=>({...row,original_terms:{...row.original_terms,source_id:source,fixture_id:id}}));
 return p;
}
function view(p:MarketsProjection){
 const displays=new Map<string,ReturnType<typeof marketDisplay>>();
 for(const row of p.markets){const t={marketId:row.market_id,termsHash:row.terms_hash} as ImmutableTerms;displays.set(JSON.stringify([row.market_id,row.terms_hash,row.question_key,row.original_terms]),marketDisplay(row,t));}
 return <LiveHub projection={p} rows={p.markets} displays={displays} selectedId={p.markets[0]?.market_id??null} panel={<div>Panel owner</div>}/>;
}
test('public_reconstruction_shows_team_names',()=>{render(view(fixture()));expect(screen.getAllByText('England').length).toBeGreaterThan(0);expect(screen.getAllByText('Argentina').length).toBeGreaterThan(0);expect(screen.getByText('REPLAY')).toBeTruthy();expect(screen.getByText('Replay of a real 2026 match')).toBeTruthy();expect(document.body.textContent).not.toContain('Participant');});
test.each([91,1000])('synthetic_fixture_never_shows_real_team_names_%s',id=>{render(view(fixture(7,String(id))));expect(screen.getAllByText('Team 1').length).toBeGreaterThan(0);expect(screen.getAllByText('Team 2').length).toBeGreaterThan(0);expect(screen.getByText('Local test data')).toBeTruthy();expect(screen.queryByText('England')).toBeNull();expect(screen.queryByText('Argentina')).toBeNull();expect(document.body.textContent).not.toContain('Participant');});
// FP-060 step 3: the read-only DS3.5 time bar replaces the DS3.3 lane timeline; it follows the projection minute.
test('score_and_time_bar_update_on_projection_tick',()=>{const p=fixture();p.freshness='fresh';const ui=render(view(p));expect(screen.getByLabelText('Current score').textContent).toBe('1 – 0');expect(screen.getByLabelText('Current minute').textContent).toBe('55′');expect(screen.getByRole('meter',{name:'Match minute'}).getAttribute('aria-valuenow')).toBe('55');const next=structuredClone(p);next.cursor.seq=String(BigInt(p.cursor.seq)+1n);next.match!.score=[2,0];next.match!.clock_ms='3360000';ui.rerender(view(next));expect(screen.getByLabelText('Current score').textContent).toBe('2 – 0');expect(screen.getByLabelText('Current minute').textContent).toBe('56′');expect(screen.getByRole('meter',{name:'Match minute'}).getAttribute('aria-valuenow')).toBe('56');expect(screen.getAllByText('Panel owner')).toHaveLength(1);});
// DS3.3 migration (DELTA #1/#5): the market screen drops the hub "Up next/Finished" footer; the pool piece is omitted without verified economics.
test('readonly_hub_shows_no_pool_not_zero',()=>{render(view(fixture()));expect(screen.queryByLabelText('Pool summary')).toBeNull();expect(document.body.textContent).not.toContain('$0');expect(screen.queryByText(/^Pool/)).toBeNull();expect(screen.queryByText('No buys yet')).toBeNull();});
test('question_meta_shows_verified_pool_or_no_buys_never_zero',()=>{
 const p=fixture(),economics={reserveR:18_420_550_000n,totalGross:18_420_550_000n,buyCount:1214n,outcomes:[]};
 const ui=render(<LiveHub {...view(p).props} economics={economics}/>);
 const question=screen.getByRole('article',{name:'Who scores next? · 1st half'});
 expect(within(question).getByText('18,420.55')).toBeTruthy();expect(within(question).getByText('18,420.55').parentElement?.textContent).toBe('Pool 18,420.55 USDC');expect(within(question).getByText('1,214 buys')).toBeTruthy();expect(within(question).getByText('closes at HT')).toBeTruthy();
 ui.rerender(<LiveHub {...view(p).props} economics={{...economics,reserveR:0n,buyCount:0n}}/>);
 expect(within(screen.getByRole('article',{name:'Who scores next? · 1st half'})).getByText('No buys yet')).toBeTruthy();expect(document.body.textContent).not.toContain('$0');
});
test.each(['paused','resolved','void'] as const)('readonly_observed_%s_has_distinct_state',status=>{const p=fixture();p.markets[0]!.observed={...p.markets[0]!.observed!,status,epoch:'4294967295',winning_outcome:0};render(view(p));const selected=within(screen.getByRole('article',{name:'Who scores next? · 1st half'}));expect(selected.getByText('Round 4,294,967,295')).toBeTruthy();expect(selected.getByText(status==='paused'?'Goal under review — buying paused. Your amount is kept.':status==='resolved'?'Settled: England won':'Cancelled — full refund')).toBeTruthy();});
// DS3 source migration: the wire owner only proves local_archive. Fresh/finalized
// history remains replay; standalone clock freshness/finality guards stay tested.
test.each([['fresh',true],['fresh',false],['stale',true],['unknown',true]] as const)('archive_never_claims_LIVE_%s_%s', (freshness,finalized_current)=>{const p=fixture(7,'91');p.freshness=freshness;p.finalized_current=finalized_current;render(view(p));expect(screen.queryByText('LIVE')).toBeNull();expect(within(screen.getByRole('group',{name:'Match clock'})).getByText('Replay')).toBeTruthy();});
// FP-060 step 3 (DS3.5): one read-only time bar under the scoreboard, rows of "Markets in this match" under the chart.
test('score uses source-as-of minute, time bar is read-only and rows render once under chart',()=>{const p=fixture();p.freshness='fresh';render(<LiveHub {...view(p).props} chartSlot={<div>Chart owner</div>}/>);expect(screen.getByText('REPLAY · AS OF 55′ · SOURCE AGE UNKNOWN')).toBeTruthy();
 const bar=screen.getByRole('region',{name:'Match time'});expect(screen.getAllByRole('region',{name:'Match time'})).toHaveLength(1);expect(within(bar).queryAllByRole('button')).toHaveLength(0);expect(within(bar).queryByRole('slider')).toBeNull();expect(bar.hasAttribute('data-readonly')).toBe(true);
 expect(bar.compareDocumentPosition(screen.getByRole('heading',{level:1}))&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
 const rows=screen.getByRole('region',{name:'Markets in this match'});expect(rows.closest('section.market-in-match')).toBe(screen.getByRole('region',{name:'In this match'}));expect(screen.getByText('Chart owner').compareDocumentPosition(rows)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();});
test('absent_current_match_does_not_reuse_opening_score',()=>{const p=fixture();delete p.match;render(view(p));expect(screen.queryByLabelText('Current score')).toBeNull();expect(screen.getByText('Current match details are not available yet.')).toBeTruthy();});
// DS3.3 migration (DELTA #4): the ticket owns outcome choice, so the question has no Buy links; every market of the
// match keeps its canonical link in the DS3.5 rows (the selected one marked as viewed) and the h1 keeps its canonical id.
test('question_has_no_buy_links_and_rows_keep_canonical_links',()=>{const p=fixture();render(view(p));const question=screen.getByRole('article',{name:'Who scores next? · 1st half'});expect(within(question).queryByRole('link',{name:/^Buy /})).toBeNull();expect(screen.getByRole('heading',{level:1}).id).toBe(`question-${p.markets[0]!.market_id}`);expect(document.querySelector(`.market-in-match a.ds35-mm-q[href="/markets/${p.markets[1]!.market_id}"]`)).toBeTruthy();const current=document.querySelector(`.market-in-match a.ds35-mm-q[href="/markets/${p.markets[0]!.market_id}"]`)!.closest('li')!;expect(current.getAttribute('aria-current')).toBe('true');expect(current.textContent).toContain('Viewing');});
test('market_composition_keeps_mobile_reading_order_and_slots',()=>{
 const p=fixture();render(<LiveHub {...view(p).props} chartSlot={<div>Chart owner</div>} dataSlot={<div>Tabs owner</div>} shareSlot={<button>Share owner</button>} positionSlot={<div>Position owner</div>} rules={<details><summary>Resolution rules</summary><p>Rule text</p></details>}/>);
 const order=['Who scores next? · 1st half','Panel owner','Position owner','Chart owner','Tabs owner','Resolution rules'].map(text=>text==='Who scores next? · 1st half'?screen.getByRole('heading',{level:1}):screen.getByText(text));
 for(let i=1;i<order.length;i++)expect(order[i-1]!.compareDocumentPosition(order[i]!)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
 expect(screen.getAllByRole('heading',{level:1})).toHaveLength(1);
 expect(within(screen.getByRole('article',{name:'Who scores next? · 1st half'})).getByRole('button',{name:'Share owner'})).toBeTruthy();
 const rules=screen.getByRole('region',{name:'Rules and demo controls'});expect(within(rules).getByRole('heading',{level:2,name:'Rules'})).toBeTruthy();
 expect(screen.getByRole('link',{name:'Back to live'}).getAttribute('href')).toBe('/markets');
});
test('question_origin_label_uses_only_verified_terms',()=>{
 const p=fixture(),row=p.markets[0]!;render(view(p));
 const minute=row.original_terms.question.period===1?'0′':'';
 expect(screen.getByText(`Opened at ${row.original_terms.observed_birth_score.join('–')} · ${minute}`)).toBeTruthy();
 cleanup();
 const unverified=new Map<string,ReturnType<typeof marketDisplay>>();for(const item of p.markets){const t={marketId:item.market_id,termsHash:item.terms_hash} as ImmutableTerms;unverified.set(JSON.stringify([item.market_id,item.terms_hash,item.question_key,item.original_terms]),{...marketDisplay(item,t),verified:false});}
 render(<LiveHub projection={p} rows={p.markets} displays={unverified} selectedId={row.market_id} panel={<div>Panel owner</div>}/>);
 expect(screen.queryByText(/^Opened at/)).toBeNull();
});
test('archive_projection_is_labelled_in_question_meta',()=>{const p=fixture(7,'91');p.markets[0]!.observed={...p.markets[0]!.observed!,status:'open'};render(view(p));const question=within(screen.getByRole('article',{name:'Who scores next? · 1st half'}));expect(question.getByText('Archive')).toBeTruthy();expect(question.queryByText('Open')).toBeNull();});

import {vi} from 'vitest';
import {webcrypto} from 'node:crypto';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {App} from '../src/app';
afterEach(()=>{vi.unstubAllGlobals();history.replaceState(null,'','/');});
test('error_has_one_card_no_accessible_hub_or_market_skeleton_and_keeps_activity',()=>{
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});render(<QueryClientProvider client={client}><App endpoint={null}/></QueryClientProvider>);
 expect(screen.getAllByRole('alert')).toHaveLength(1);expect(screen.getByRole('alert').textContent).toBe("ERROR · Can't load markets right now. Your activity is kept.");expect(screen.queryByRole('region',{name:'Live hub'})).toBeNull();expect(screen.queryByRole('textbox',{name:'Amount USDC'})).toBeNull();expect(screen.getByRole('region',{name:'Activity'})).toBeTruthy();
});
test.each([['1',1],['01',0],['8',0],['3',0],['-1',0],['1&o=2',0]])('deeplink_outcome_is_single_canonical_bounded_digit_%s',async(query,index)=>{
 vi.stubGlobal('crypto',webcrypto);history.replaceState(null,'',`/markets/${nativeProjection.markets[0]!.market_id}?o=${query}`);
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});render(<QueryClientProvider client={client}><App endpoint={null} catalogue={nativeProjection.markets.map(({market_id,terms_hash,question_key,original_terms})=>({market_id,terms_hash,question_key,original_terms}))}/></QueryClientProvider>);
 const radio=await screen.findByRole('radio',{name:`Team ${index+1}`});expect(radio.getAttribute('aria-checked')).toBe('true');expect(screen.getAllByRole('region',{name:'Purchase'})).toHaveLength(1);
});

test.each([['pre_match','Pre-match'],['half_time','Half-time'],['full_time','Full-time']] as const)('non_playing_period_%s_is_human_without_fabricated_minute',(period,label)=>{const p=fixture();p.match!.period=period;render(view(p));expect(screen.getByText(new RegExp(label))).toBeTruthy();expect(screen.getByLabelText('Current minute').textContent).toBe(period==='pre_match'?'Waiting for match clock':label);expect(document.body.textContent).not.toContain(period);});
test('null_clock_has_no_fabricated_minute',()=>{const p=fixture();p.match!.clock_ms=null;render(view(p));expect(screen.getByLabelText('Current minute').textContent).toBe('Waiting for match clock');expect(screen.queryByText('55′')).toBeNull();});
test('stale archive scoreboard states each honesty fact once in one as-of line',()=>{
 const p=fixture(7,'91');p.freshness='stale';p.match!.var_active=true;render(view(p));
 const board=document.querySelector('.featured-match')!,text=board.textContent!;
 expect(board.querySelector('.score-label')?.textContent).toBe('ARCHIVE · STALE · AS OF 55′ · SOURCE AGE UNKNOWN');
 expect(text.match(/stale/gi)).toHaveLength(1);expect(text.match(/source age unknown/gi)).toHaveLength(1);expect(text.match(/AS OF/g)).toHaveLength(1);
 expect(board.querySelector('.match-clock-indicators')).toBeNull();expect(within(board as HTMLElement).getByText('Paused · VAR')).toBeTruthy();expect(within(board as HTMLElement).getByText('Replay')).toBeTruthy();expect(screen.queryByText('LIVE')).toBeNull();
});
// FP-060 step 3: a stale projection never moves the read-only bar; the clock stands at the minute seen before.
test('stale projection keeps the time bar standing and says so',()=>{const p=fixture();p.freshness='fresh';const ui=render(view(p));const next=structuredClone(p);next.cursor.seq=String(BigInt(p.cursor.seq)+1n);next.freshness='stale';next.match!.clock_ms='3600000';ui.rerender(view(next));
 const meter=screen.getByRole('meter',{name:'Match minute'});expect(meter.getAttribute('aria-valuenow')).toBe('55');expect(meter.getAttribute('aria-valuetext')).toBe('Stale · as of 55′');});
function liveFixture(clockMs:string,freshness:MarketsProjection['freshness']='fresh'){
 const p=fixture(7,'91');p.freshness=freshness;p.match={...p.match!,period:'first_half',clock_ms:clockMs,timeline:[]};
 p.markets=p.markets.map(row=>({...row,observed:{...row.observed!,status:'open'}}));return p;
}
// NEW cue from real births: verified opening minute within 5′ of the source minute, open, not selected, fresh clock only.
test.each([['180000','fresh',true],['300000','fresh',false],['180000','stale',false],['180000','unknown',false]] as const)('new market cue at %s ms (%s) shown=%s',(clock,freshness,shown)=>{
 const p=liveFixture(clock,freshness);render(view(p));
 const cue=screen.queryByRole('link',{name:/^New market: /});
 if(!shown){expect(cue).toBeNull();return;}
 expect(cue!.getAttribute('href')).toBe(`/markets/${p.markets[1]!.market_id}`);expect(cue!.textContent).toContain('0′');
});
test('selected market never cues and a visited market stops cueing',()=>{
 const p=liveFixture('180000'),ui=render(view(p));expect(screen.getByRole('link',{name:/^New market: /})).toBeTruthy();
 ui.rerender(<LiveHub {...view(p).props} selectedId={p.markets[1]!.market_id}/>);expect(screen.queryByRole('link',{name:/^New market: /})).toBeNull();
 ui.rerender(view(p));expect(screen.queryByRole('link',{name:/^New market: /})).toBeNull();
});
// Pool share only from verified economics bound to that exact row (the selected one); siblings show no share, never a price.
test('pool share shows only on the selected row with verified reserves and is never a price',()=>{
 const p=liveFixture('180000'),economics={reserveR:10n,totalGross:10n,buyCount:2n,outcomes:[{r:6n,s:1n,p:1n},{r:3n,s:1n,p:1n},{r:1n,s:1n,p:1n}]};
 render(<LiveHub {...view(p).props} economics={economics}/>);
 const rows=[...document.querySelectorAll<HTMLElement>('.ds35-mm-row')],selected=rows.find(row=>row.getAttribute('aria-current')==='true')!,sibling=rows.find(row=>row!==selected)!;
 expect(within(selected).getByRole('img',{name:/^Pool split now: /}).getAttribute('aria-label')).toBe('Pool split now: Team 1 60% · Team 2 30% · No goal 10%');
 expect(within(selected).getAllByRole('link',{name:/% share of pool now$/})).toHaveLength(3);
 expect(sibling.textContent).not.toMatch(/%|share of pool/);expect(within(sibling).queryByRole('img')).toBeNull();
});
// FP-060 step 3: real routes carry no MODEL feature or label (replay-goal preview, Follow, replay transport, scrubbing).
test('real-data hub has no MODEL label, replay preview, Follow or replay controls',()=>{
 const p=fixture(7,'91');render(<LiveHub {...view(p).props} economics={{reserveR:10n,totalGross:10n,buyCount:1n,outcomes:[{r:5n,s:0n,p:0n},{r:3n,s:0n,p:0n},{r:2n,s:0n,p:0n}]}}/>);
 expect(document.body.textContent).not.toMatch(/MODEL|Model preview|scripted|fictional|Follow new markets/i);
 expect(screen.queryByRole('button',{name:/replay goal|Play|Pause/i})).toBeNull();expect(screen.queryByRole('slider')).toBeNull();expect(screen.queryByRole('switch')).toBeNull();
 expect(document.querySelector('[data-time-control]')).toBeNull();expect(document.querySelector('[data-live-layout]')).toBeTruthy();
});
test('void question keeps a keyboard-reachable cancellation explanation',()=>{
 const p=fixture();p.markets[0]!.observed={...p.markets[0]!.observed!,status:'void'};render(view(p));
 const question=within(screen.getByRole('article',{name:'Who scores next? · 1st half'}));
 const info=question.getByRole('button',{name:'About cancelled markets'});
 expect(info.getAttribute('title')).toContain('refunded in full');expect(info.tabIndex).toBe(0);
 expect(document.getElementById(info.getAttribute('aria-describedby')!)?.textContent).toBe('The market was cancelled (VOID): every entry is refunded in full. Refunds are separate from winning profit and multiples.');
 expect(question.getByText('Cancelled — full refund')).toBeTruthy();
});
