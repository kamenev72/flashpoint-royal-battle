import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {canonicalQuestionKey,readShareCard} from '@flashpoint/client';
import {ShareCard,shareSvg} from '../src/social/share-card';
import {SocialView} from '../src/social/social-view';
import {ENDPOINT,WALLET,OTHER,MARKET_ID,socialFixture,financialRow,unknownRow,deferred} from './fixtures/social';
// DS3.3-DELTA row 7: the profile's completed positions live in their own History tab.
async function openHistory(){fireEvent.mouseDown(await screen.findByRole('tab',{name:'History'}),{button:0,ctrlKey:false});return screen.findByRole('table',{name:'Completed positions'});}

const candidates=[{marketId:MARKET_ID}],currentMatch={sourceId:'7',fixtureId:'88'};
const display={match:'Team 1 vs Team 2',question:'Who scores next? · 1st half'};
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/');});
async function card(){
 const f=await socialFixture(),card=await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch});
 expect(f.requests.find(request=>request.path==='/v1/share/'+WALLET)?.params.get('financial_snapshot')).toBe(f.snapshot);
 expect(card.metadata.financial_snapshot_id).toBe(f.snapshot);return card.metadata;
}
test('share_svg_has_no_technical_lines',async()=>{
 const metadata=await card(),svg=shareSvg(metadata,display);
 expect(svg).toContain('width="1200" height="630"');expect(svg).toContain('Test USDC');expect(svg).toContain('fill="var(--ds-lava)"');
 expect(svg).toContain('Who scores next?');expect(svg).toContain('Team 1 vs Team 2');expect(svg).toContain('Gross');expect(svg).toContain('Profit');expect(svg).toContain('ROI');
 expect(svg).not.toMatch(/Network|Rent|Snapshot|consent|finalized|RESOLVED|VOID|oauth|\bslot\b/);
 expect(svg).not.toContain(metadata.snapshot_id);expect(svg).not.toContain('Synthetic finalized receipt');
});
test('share_svg_escapes_every_injected_display_field',async()=>{
 const metadata=await card(),svg=shareSvg({...metadata,title:'<script>bad</script>'},{match:'<match&>',question:'<question>',outcome:'<outcome>'});
 expect(svg).not.toContain('<script>');expect(svg).toContain('&lt;match&amp;&gt;');expect(svg).toContain('&lt;question&gt;');expect(svg).toContain('&lt;outcome&gt;');
 const neutral=shareSvg({...metadata,title:'<script>bad</script>'});expect(neutral).not.toContain('<script>');expect(neutral).toContain('Market result');
});
test('x_intent_url_is_encoded',async()=>{
 const metadata=await card();render(<ShareCard metadata={metadata} link={metadata.referrer_target} context={display}/>);
 const url=new URL(screen.getByRole('link',{name:'Post on X'}).getAttribute('href')!);
 expect(url.origin+url.pathname).toBe('https://x.com/intent/post');expect(url.searchParams.get('url')).toBe(new URL(metadata.referrer_target,location.origin).href);
 expect(url.searchParams.get('text')).toContain('Who scores next?');expect(url.searchParams.get('text')).toContain('Test USDC');
 expect(url.href).toContain('%3A');expect(screen.getByRole('link',{name:'Post on X'}).getAttribute('rel')).toContain('noopener');
});
test('pinned_card_link_equals_server_referrer_target',async()=>{
 const metadata=await card();render(<ShareCard metadata={metadata} link={metadata.referrer_target}/>);
 expect(screen.getByRole('link',{name:'Market and referral link'}).getAttribute('href')).toBe(metadata.referrer_target);
 expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();expect(screen.queryByRole('button',{name:'Download PNG'})).toBeNull();
 fireEvent.click(screen.getByLabelText('I want to export this card'));expect(screen.getByRole('link',{name:'Download SVG'})).toBeTruthy();expect(screen.getByRole('button',{name:'Download PNG'})).toBeTruthy();
 fireEvent.click(screen.getByLabelText('I want to export this card'));expect(screen.queryByRole('button',{name:'Download PNG'})).toBeNull();
});
test('copy_link_uses_clipboard_and_keeps_a_selectable_fallback',async()=>{
 const metadata=await card(),writeText=vi.fn(async()=>{});Object.defineProperty(navigator,'clipboard',{value:{writeText},configurable:true});
 render(<ShareCard metadata={metadata} link={metadata.referrer_target}/>);fireEvent.click(screen.getByRole('button',{name:'Copy link'}));
 await waitFor(()=>expect(writeText).toHaveBeenCalledWith(new URL(metadata.referrer_target,location.origin).href));
 Object.defineProperty(navigator,'clipboard',{value:{writeText:async()=>{throw Error('denied');}},configurable:true});
 fireEvent.click(screen.getByRole('button',{name:'Copy link'}));const fallback=await screen.findByRole('textbox',{name:'Copy this link'});
 expect((fallback as HTMLInputElement).value).toBe(new URL(metadata.referrer_target,location.origin).href);expect((fallback as HTMLInputElement).readOnly).toBe(true);
});
test('leaderboard_shows_short_addresses_and_percent_roi',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);render(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} currentMatch={currentMatch}/>);
 const table=await screen.findByRole('table',{name:'Wallet leaderboard'});
 expect(within(table).getByRole('link',{name:'…111111'})).toBeTruthy();expect(within(table).getByRole('link',{name:'…111112'})).toBeTruthy();
 expect(within(table).getByText('+100%').getAttribute('title')).toBe('100% (1000000/1000000)');expect(within(table).getByText('+$1.00')).toBeTruthy();
 expect(screen.getByRole('tab',{name:'7 days'})).toBeTruthy();fireEvent.click(screen.getByRole('tab',{name:'This match'}));
 await waitFor(()=>expect(f.requests.some(r=>r.path==='/v1/leaderboard'&&r.params.get('fixture_id')==='88')).toBe(true));
 expect(document.body.textContent).not.toContain(OTHER);
});
test('profile_resolved_summary_and_closed_position_details_keep_unknown_and_exact_sources',async()=>{
 const f=await socialFixture();vi.stubGlobal('fetch',f.fetch);render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} marketCandidates={candidates}/>);
 const completed=await openHistory(),stats=screen.getByRole('group',{name:'Completed RESOLVED accounting'});
 expect(within(stats).getAllByRole('term').map(node=>node.textContent)).toEqual(['Profit','ROI','Resolved entry','Resolved markets','VOID refunds · excluded from ROI']);
 expect(within(stats).getByText('1')).toBeTruthy();expect(within(stats).getByText('+$1.00').className).toBe('change-positive');
 expect(within(stats).getByText('+100%').getAttribute('title')).toBe('1000000/1000000');
 expect(within(stats).getByText('$1.00')).toBeTruthy();expect(within(stats).getByText('$3.00')).toBeTruthy();
 expect(screen.getByText('Settled accounting · RESOLVED markets only.')).toBeTruthy();
 expect(screen.getByText(new RegExp(`Financial snapshot ${f.snapshot}`)).textContent).toContain('finalized · as of slot 42');
 const breakdown=within(completed).getByText('Position details').closest('details')!;
 expect(breakdown.open).toBe(false);expect(breakdown.textContent).toContain('Gross entry');expect(breakdown.textContent).toContain('1.000000 USDC');
 expect(breakdown.textContent).toContain('100% (1000000/1000000)');
 expect(within(breakdown).getByText('Claimable',{selector:'dt'}).nextElementSibling?.textContent).toBe('2.000000 USDC');
 expect(breakdown.textContent).not.toContain('7.000000 USDC');expect(within(completed).getAllByText('$2.00')).toHaveLength(2);
 cleanup();const unavailable=await socialFixture();unavailable.setPortfolio(unknownRow(financialRow()));unavailable.setCoverage(false);vi.stubGlobal('fetch',unavailable.fetch);render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}}/>);
 await openHistory();const unknown=screen.getByRole('group',{name:'Completed RESOLVED accounting'});
 expect(within(unknown).getAllByText('Unavailable')).toHaveLength(5);expect(unknown.textContent).not.toMatch(/\$0|0%/);
 const unknownDetails=screen.getByText('Position details').closest('details')!;
 expect(within(unknownDetails).getByText('Claimable',{selector:'dt'}).nextElementSibling?.textContent).toBe('Unavailable');
});
test('history_share_uses_only_matching_candidate_and_keeps_late_response_fenced',async()=>{
 const f=await socialFixture(),wait=deferred<void>(),started=deferred<void>();vi.stubGlobal('fetch',async(input:RequestInfo|URL,init?:RequestInit)=>{const response=await f.fetch(input,init);if(new URL(String(input)).pathname.startsWith('/v1/share/')){started.resolve();await wait.promise;}return response;});
 const view=render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} marketCandidates={candidates}/>);
 await openHistory();await waitFor(()=>expect(screen.getByRole('button',{name:'Share'}).hasAttribute('disabled')).toBe(false));
 fireEvent.click(screen.getByRole('button',{name:'Share'}));await started.promise;
 view.rerender(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} marketCandidates={candidates}/>);wait.resolve();await screen.findByRole('table',{name:'Wallet leaderboard'});expect(screen.queryByRole('img',{name:'Result card'})).toBeNull();
 expect(f.requests.find(r=>r.path.startsWith('/v1/share/'))?.params.get('market_id')).toBe(MARKET_ID);
 cleanup();render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}}/>);await openHistory();
 expect(screen.getByRole('button',{name:'Share'}).hasAttribute('disabled')).toBe(true);expect(screen.getByText('Link not ready')).toBeTruthy();expect(screen.queryByLabelText('Market ID for card')).toBeNull();
});

/** Regression bridge: presentation context cannot replace the SDK-admitted receipt tuple. */
async function nativeCard(profit='1000000'){
 const f=await socialFixture(),questionKey=await canonicalQuestionKey({version:1,side:2,period:2,predicate:0,cutoff:0});
 f.setCard(card=>({...card,metadata:{...card.metadata,position:{...card.metadata.position!,profit,roi:{numerator:profit,denominator:'1000000'}},
  position_context:{kind:'equalizer',wallet:WALLET,market:f.market,market_id:MARKET_ID,period:'7d',source_id:'7',fixture_id:'88',status:'resolved',k:'2',template_id:'1',template_version:'1',question_key:questionKey,equalizer_side:'2',equalizer_period:'2',selected_outcome:'0',winning_outcome:'0'}}}));
 return (await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch})).metadata;
}
test.each([['1000000','Called the equalizer.'],['0','Right call. Broke even.'],['-1','Right call. Expensive entry.']])('native_receipt_wins_over_display_context_without_profit_inference_%s',async(profit,caption)=>{
 const metadata=await nativeCard(profit),svg=shareSvg(metadata,{match:'Injected victory',question:'Injected victory',outcome:'Injected victory'});
 expect(svg).toContain('viewBox="0 0 360 640"');expect(svg).toContain(caption);expect(svg).not.toContain('Injected victory');
 const exported=JSON.parse(new DOMParser().parseFromString(svg,'image/svg+xml').querySelector('metadata')!.textContent!);
 expect(exported.position.profit).toBe(profit);expect(exported.position_context).toEqual(metadata.position_context);expect(exported.snapshot_id).toBe(metadata.snapshot_id);expect(exported.open_positions).toBeUndefined();
 const explicit=shareSvg({...metadata,position_context:null},display,'devnet');expect(explicit).toContain('viewBox="0 0 360 640"');expect(explicit).toContain('tUSDC · devnet');expect(explicit).not.toContain('id="equalizer-art"');
});
test('generic_context_uses_neutral_modern_display_and_exact_selected_money',async()=>{
 const metadata=await card(),selected={...metadata,stats:financialRow({profit:'999999999'}),position:{...metadata.position!,profit:'999999',roi:{numerator:'999999',denominator:'1000000'}}};
 const svg=shareSvg(selected,display);expect(svg).toContain('width="1200" height="630"');expect(svg).toContain('Market result');expect(svg).toContain('+$0.999999');expect(svg).toContain('999999/10000% (999999/1000000)');
 expect(svg).not.toMatch(/What a result|Called the equalizer|Dumb|rare|999.999999/);
 const unknown=shareSvg({...selected,coverage:{...selected.coverage,complete:false}},display);expect(unknown).toContain('Result receipt');expect(unknown).toContain('Unavailable');expect(unknown).not.toContain('id="equalizer-art"');
});
test('modern_export_consent_remains_bound_to_selected_receipt_when_visible_svg_is_unchanged',async()=>{
 const metadata=await card(),changed={...metadata,position:{...metadata.position!,paid:'1',claimable:'1999999'}};
 expect(shareSvg(changed,display)).toBe(shareSvg(metadata,display));
 const view=render(<ShareCard metadata={metadata} link={metadata.referrer_target} context={display}/>);
 fireEvent.click(screen.getByRole('checkbox',{name:'I want to export this card'}));expect(screen.getByRole('link',{name:'Download SVG'})).toBeTruthy();
 view.rerender(<ShareCard metadata={changed} link={metadata.referrer_target} context={display}/>);expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();
});
test('png_layout_and_late_export_follow_the_same_receipt_scope',async()=>{
 const metadata=await card(),decode=deferred<void>();let images=0;
 vi.stubGlobal('Image',class {src='';async decode(){if(images++===0)await decode.promise;}});
 const NativeURL=URL;vi.stubGlobal('URL',class extends NativeURL {static createObjectURL(){return 'blob:synthetic';}static revokeObjectURL(){}});
 const sizes:number[][]=[],context=vi.spyOn(HTMLCanvasElement.prototype,'getContext').mockReturnValue({drawImage:vi.fn()} as unknown as CanvasRenderingContext2D);
 const blob=vi.spyOn(HTMLCanvasElement.prototype,'toBlob').mockImplementation(function(this:HTMLCanvasElement,callback:BlobCallback){sizes.push([this.width,this.height]);callback(new Blob());});
 const click=vi.spyOn(HTMLAnchorElement.prototype,'click').mockImplementation(()=>{});
 try{
  const view=render(<ShareCard metadata={metadata} link={metadata.referrer_target} context={display}/>);
  fireEvent.click(screen.getByRole('checkbox',{name:'I want to export this card'}));fireEvent.click(screen.getByRole('button',{name:'Download PNG'}));
  view.rerender(<ShareCard metadata={metadata} link={metadata.referrer_target} context={display} demoMode="devnet"/>);
  expect(screen.queryByRole('button',{name:'Download PNG'})).toBeNull();await act(async()=>{decode.resolve();});expect(click).not.toHaveBeenCalled();expect(sizes).toEqual([]);
  fireEvent.click(screen.getByRole('checkbox',{name:'I want to export this card'}));fireEvent.click(screen.getByRole('button',{name:'Download PNG'}));
  await waitFor(()=>expect(click).toHaveBeenCalledTimes(1));expect(sizes).toEqual([[360,640]]);
  view.rerender(<ShareCard metadata={metadata} link={metadata.referrer_target} context={display}/>);fireEvent.click(screen.getByRole('checkbox',{name:'I want to export this card'}));fireEvent.click(screen.getByRole('button',{name:'Download PNG'}));
  await waitFor(()=>expect(click).toHaveBeenCalledTimes(2));expect(sizes).toEqual([[360,640],[1200,630]]);
 }finally{context.mockRestore();blob.mockRestore();click.mockRestore();}
});

/** Complete exact ratios must survive SDK admission and visible SVG line wrapping. */
test.each([
 {gross:'18446744073709551614',profit:'340282366920938463444927863358058659841',entitlement:'340282366920938463463374607431768211455',grossShown:'$18,446,744,073,709.551614',profitShown:'+$340,282,366,920,938,463,444,927,863,358,058.659841',exact:'17014118346046923172246393167902932992050/9223372036854775807% (340282366920938463444927863358058659841/18446744073709551614)'},
 {gross:'340282366920938463463374607431768211455',profit:'-340282366920938463463374607431768211454',entitlement:'1',grossShown:'$340,282,366,920,938,463,463,374,607,431,768.211455',profitShown:'-$340,282,366,920,938,463,463,374,607,431,768.211454',exact:'-6805647338418769269267492148635364229080/68056473384187692692674921486353642291% (-340282366920938463463374607431768211454/340282366920938463463374607431768211455)'}
])('modern_svg_keeps_complete_sdk_admitted_long_roi_$profit',async({gross,profit,entitlement,grossShown,profitShown,exact})=>{
 const f=await socialFixture(),amounts={gross,profit,roi:{numerator:profit,denominator:gross},winnings:entitlement,cashback:'0',entitlement,paid:'0',claimable:entitlement,refund:'0',void_refunded_volume:'0',buy_count:'1',resolved_count:'1'};
 f.setCard(card=>({...card,metadata:{...card.metadata,stats:financialRow({...amounts,referral:null}),position:{...card.metadata.position!,...amounts}}}));
 const metadata=(await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch})).metadata;
 expect(metadata.position!.roi).toEqual({numerator:profit,denominator:gross});
 expect(BigInt(metadata.position!.entitlement!)-BigInt(metadata.position!.gross!)).toBe(BigInt(profit));
 const svg=shareSvg(metadata,display),image=new DOMParser().parseFromString(svg,'image/svg+xml');
 expect(image.querySelector('parsererror')).toBeNull();expect(image.documentElement.getAttribute('viewBox')).toBe('0 0 1200 630');
 const visible=Array.from(image.querySelectorAll('text'));expect(visible.map(node=>node.textContent)).toContain(exact);
 const label=visible.find(node=>node.getAttribute('y')==='374'&&node.textContent?.startsWith('ROI'));expect(label).toBeTruthy();expect(label!.textContent!.length).toBeLessThanOrEqual(16);
 const roi=visible.find(node=>node.textContent===exact);expect(roi!.getAttribute('aria-label')).toBe(`ROI: ${exact}`);expect(roi!.textContent).toBe(exact);
 const rows=Array.from(roi!.querySelectorAll('tspan'));
 expect(rows.length).toBeGreaterThan(1);expect(rows.length).toBeLessThanOrEqual(4);
 expect(Number(roi!.getAttribute('font-size'))).toBeGreaterThanOrEqual(18);
 for(const row of rows)expect(row.textContent!.length).toBeLessThanOrEqual(44);
 const lastBaseline=Number(roi!.getAttribute('y'))+rows.reduce((sum,row)=>sum+Number(row.getAttribute('dy')),0);
 expect(lastBaseline).toBeLessThan(480);
 for(const [label,shown] of [['Gross',grossShown],['Profit',profitShown]]){
  const value=visible.find(node=>node.getAttribute('aria-label')===`${label}: ${shown}`);
  expect(value).toBeTruthy();expect(value!.textContent).toBe(shown);
 }
});


test.each(['1','-1'])('modern_roi_summary_preserves_tiny_nonzero_sign_%s',async profit=>{
 const f=await socialFixture(),gross='1000000',entitlement=(1000000n+BigInt(profit)).toString();
 const amounts={gross,profit,roi:{numerator:profit,denominator:gross},winnings:entitlement,cashback:'0',entitlement,paid:'0',claimable:entitlement,refund:'0',void_refunded_volume:'0',buy_count:'1',resolved_count:'1'};
 f.setCard(card=>({...card,metadata:{...card.metadata,stats:financialRow({...amounts,referral:null}),position:{...card.metadata.position!,...amounts}}}));
 const metadata=(await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch})).metadata;
 const image=new DOMParser().parseFromString(shareSvg(metadata,display),'image/svg+xml');
 const label=Array.from(image.querySelectorAll('text')).find(node=>node.getAttribute('y')==='374'&&node.textContent?.startsWith('ROI'));
 expect(label?.textContent).toContain(profit==='1'?'Gain':'Loss');expect(label?.textContent).toContain('<0.1%');
 expect(image.querySelector('[aria-label^="ROI:"]')?.textContent).toContain(profit+'/1000000');
});
