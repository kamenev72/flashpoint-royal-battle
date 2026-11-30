import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {canonicalQuestionKey,readShareCard,verifyNativeTerms,type SocialShareMetadata} from '@flashpoint/client';
import {App} from '../src/app';
import {ShareCard,shareSvg,shareVariant} from '../src/social/share-card';
import receiptArt from '/memes/comeback.svg?raw';
import {accounting,formatMoney} from '../src/social/accounting';
import {SocialView} from '../src/social/social-view';
import {ENDPOINT,WALLET,MARKET_ID,financialRow,socialFixture} from './fixtures/social';
import {nativeProjection} from './fixtures/synthetic-wallet';

beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/');});

/** Reuse the native tuple and synthetic financial owner; SDK admission remains in the path. */
async function nativeSocialFixture() {
 const input=nativeProjection.markets.find(row=>row.original_terms.question.predicate===0)!;
 const {market_id,question_key,terms_hash,original_terms}=input;
 const catalogue=[{market_id,question_key,terms_hash,original_terms}];
 const terms=await verifyNativeTerms(catalogue[0]!,{mode:'direct'});
 const f=await socialFixture({marketId:terms.marketId,fixtureId:original_terms.fixture_id});
 return {f,catalogue,marketCandidates:[{marketId:terms.marketId}],
  currentMatch:{sourceId:String(original_terms.source_id),fixtureId:original_terms.fixture_id}};
}
async function prepareHistoryCard() {
 await screen.findByRole('tab',{name:'History'});
 // App's verified match context can reload the profile and reset its tab.
 // Select History after that actual reload; require the same admitted table and Share.
 await waitFor(()=>{
  const history=screen.getByRole('tab',{name:'History'});
  if(history.getAttribute('aria-selected')!=='true')fireEvent.mouseDown(history,{button:0,ctrlKey:false});
  const table=screen.getByRole('table',{name:'Completed positions'});
  expect(within(table).getByRole('button',{name:'Share'}).hasAttribute('disabled')).toBe(false);
 });
 const table=screen.getByRole('table',{name:'Completed positions'});
 fireEvent.click(within(table).getByRole('button',{name:'Share'}));
 return screen.findByRole('img',{name:'Result card'});
}

/** Public synthetic DTOs are admitted through the actual SDK, never a UI hash copy. */
async function admittedReceipt(profit='1000000',selected='0',winner='0') {
 const f=await socialFixture();
 const questionKey=await canonicalQuestionKey({version:1,side:2,period:2,predicate:0,cutoff:0});
 f.setCard(card=>({...card,metadata:{...card.metadata,
  position:{...card.metadata.position!,profit,roi:{numerator:profit,denominator:'1000000'}},
  position_context:{kind:'equalizer',wallet:WALLET,market:f.market,market_id:MARKET_ID,
   period:'7d',source_id:'7',fixture_id:'88',status:'resolved',k:'2',template_id:'1',template_version:'1',
   question_key:questionKey,equalizer_side:'2',equalizer_period:'2',selected_outcome:selected as '0'|'1',winning_outcome:winner as '0'|'1'}}}));
 return {f,metadata:(await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch})).metadata};
}

test.each([
 ['1000000','Called the equalizer.','1.000000 USDC'],
 ['0','Right call. Broke even.','0.000000 USDC'],
 ['-999999','Right call. Expensive entry.','-0.999999 USDC'],
])('canonical_equalizer_yes_uses_truthful_caption_for_profit_%s',async(profit,caption,exact)=>{
 const {metadata}=await admittedReceipt(profit),svg=shareSvg(metadata);
 expect(svg).toContain(caption);expect(svg).toContain(exact);
 expect(svg).toContain('id="equalizer-art"');expect(svg).toContain('viewBox="0 0 360 640"');
 expect(svg).toContain('Payout entitlement');expect(svg).toContain('Already paid');expect(svg).toContain('Claimable');
 expect(svg).toContain('2.000000 USDC');expect(svg).toContain('0.000000 USDC');
 expect(svg).not.toMatch(/Dumb|rare|Argentina|victory|degen/i);
});

test.each([['1','1'],['1','0'],['0','1']])('no_or_losing_position_has_neutral_receipt_%s_%s',async(selected,winner)=>{
 const {metadata}=await admittedReceipt('999999999',selected,winner),svg=shareSvg(metadata);
 expect(svg).toContain('Result receipt');expect(svg).not.toContain('id="equalizer-art"');
 expect(svg).not.toContain('Called the equalizer.');expect(svg).not.toContain('Position finished in profit');
});

test('nullable_context_mixed_unknown_and_void_never_promote_portfolio_profit',async()=>{
 const {metadata}=await admittedReceipt();
 const neutral:SocialShareMetadata[]=[
  {...metadata,position_context:null}, // Native mixed holdings have no admitted context.
  {...metadata,position:null,position_context:null},
  {...metadata,coverage:{...metadata.coverage,complete:false}},
  {...metadata,coverage:{...metadata.coverage,origin_admitted:null}},
  {...metadata,position:{...metadata.position!,status:'void'},position_context:null},
  {...metadata,position:{...metadata.position!,availability:'unavailable'},position_context:null},
  {...metadata,commitment:'confirmed' as SocialShareMetadata['commitment']},
  {...metadata,position_context:{...metadata.position_context!,wallet:'So11111111111111111111111111111111111111112'}},
 ];
 for(const value of neutral){const svg=shareSvg({...value,stats:financialRow({profit:'999999999'})});
  expect(svg).toContain('Result receipt');expect(svg).not.toContain('id="equalizer-art"');}
 expect(shareVariant(metadata)).toBe('high-profit');
 expect(shareSvg({...metadata,position_context:null})).not.toContain('Called the equalizer.');
});

test.each(['question_key','template_version'])('unsupported_%s_is_refused_by_existing_sdk_owner',async field=>{
 const {f}=await admittedReceipt();
 f.setCard(card=>({...card,metadata:{...card.metadata,position_context:{kind:'equalizer',wallet:WALLET,
  market:f.market,market_id:MARKET_ID,period:'7d',source_id:'7',fixture_id:'88',status:'resolved',k:'2',
  template_id:'1',template_version:'1',question_key:'a'.repeat(64),equalizer_side:'2',equalizer_period:'2',
  selected_outcome:'0',winning_outcome:'0',[field]:field==='question_key'?'f'.repeat(64):'2'} as SocialShareMetadata['position_context']}}));
 await expect(readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch})).rejects.toThrow();
});

test('exact_roi_does_not_select_rare_tier_or_change_zero_and_negative_money',async()=>{
 const {metadata}=await admittedReceipt('999999');
 expect(shareVariant(metadata)).toBe('neutral');expect(shareSvg(metadata)).toContain('Called the equalizer.');
 expect(shareSvg(metadata)).toContain('999999/10000% (999999/1000000)');
 const extreme=await admittedReceipt('340282366920938463463374607431768211455');
 const svg=shareSvg(extreme.metadata);
 expect(svg).not.toMatch(/Dumb|rare/i);
 expect(svg).toContain('340282366920938463463374607431768.211455 USDC');
});

test('display_mode_is_closed_optional_and_exact_formatter_keeps_default_usdc',async()=>{
 expect(formatMoney('-1')).toBe('-0.000001 USDC');
 expect(formatMoney('0','local-rehearsal')).toBe('0.000000 tUSDC · local rehearsal');
 expect(formatMoney('-1','devnet')).toBe('-0.000001 tUSDC · devnet');
 expect(formatMoney('1','mainnet' as 'devnet')).toBe('0.000001 USDC');
 expect(accounting(financialRow(),true,'devnet').paid).toBe('0.000000 tUSDC · devnet');
 const {metadata}=await admittedReceipt();
 expect(shareSvg(metadata,'local-rehearsal')).toContain('tUSDC · local rehearsal');
 expect(shareSvg(metadata,'devnet')).toContain('tUSDC · devnet');
 expect(shareSvg(metadata)).not.toContain('tUSDC');
});

test('export_escapes_native_text_retains_exact_selected_receipt_and_omits_open_positions',async()=>{
 const {metadata}=await admittedReceipt('-1');
 const title='<script>alert("one")</script> & <svg onload="bad">';
 const svg=shareSvg({...metadata,title,description:'</desc><script>two</script>',
  open_positions:[{market:'So11111111111111111111111111111111111111112',market_id:'e'.repeat(64),
   status:'open',gross:'123456789',buy_count:'1',shares_q64:['1','0'],availability:'available',unknown_reasons:[]}]});
 expect(svg).not.toContain('<script>');expect(svg).not.toContain('<svg onload');
 expect(svg).toContain('&lt;script&gt;');expect(svg).toContain(metadata.snapshot_id);
 expect(svg).toContain(metadata.market_id);expect(svg).toContain('-0.000001 USDC');
 expect(svg).not.toContain('123456789');expect(svg).not.toContain('e'.repeat(64));
 expect(svg).toContain('Payout entitlement');expect(svg).toContain('Referral');expect(svg).toContain('VOID');
 expect(svg).toContain('Network: Unavailable');expect(svg).toContain('Rent: Unavailable');
 expect(svg).toContain('Finalized entitlement is separate from paid delivery.');
});

test('voluntary_export_is_reset_by_same_market_snapshot_consent_or_display_mode_change',async()=>{
 const {metadata}=await admittedReceipt();
 const view=render(<ShareCard metadata={metadata} link="/markets/original"/>);
 const optIn=()=>fireEvent.click(screen.getByRole('checkbox',{name:'I want to export this card'}));
 expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();optIn();
 expect(screen.getByRole('link',{name:'Download SVG'})).toBeTruthy();
 view.rerender(<ShareCard metadata={{...metadata,snapshot_id:'f'.repeat(64)}} link="/markets/original"/>);
 expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();optIn();
 view.rerender(<ShareCard metadata={{...metadata,snapshot_id:'f'.repeat(64),profile_version:'1'}} link="/markets/original"/>);
 expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();optIn();
 view.rerender(<ShareCard metadata={{...metadata,snapshot_id:'f'.repeat(64),profile_version:'1'}} link="/markets/original" demoMode="devnet"/>);
 expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();
 view.rerender(<ShareCard metadata={{...metadata,snapshot_id:'f'.repeat(64),profile_version:'1'}} link="/markets/original"/>);
 expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();
});

test('actual_App_forwards_admitted_display_mode_without_reading_url_mode',async()=>{
 const {f,catalogue}=await nativeSocialFixture();vi.stubGlobal('fetch',f.fetch);
 history.replaceState(null,'',`/profile/${WALLET}?demoMode=devnet`);
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 const view=render(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} socialEndpoint={ENDPOINT}/></QueryClientProvider>);
 let image=await prepareHistoryCard();
 expect(screen.queryByLabelText('Market ID for card')).toBeNull();
 expect(decodeURIComponent(image.getAttribute('src')!)).not.toContain('tUSDC');
 expect(decodeURIComponent(image.getAttribute('src')!)).toContain(f.marketId);
 expect(screen.getByRole('link',{name:'Market and referral link'}).getAttribute('href')).toBe(`/markets/${f.marketId}?referrer=${WALLET}`);
 view.rerender(<QueryClientProvider client={client}><App endpoint={null} catalogue={catalogue} socialEndpoint={ENDPOINT} demoMode="local-rehearsal"/></QueryClientProvider>);
 await prepareHistoryCard();
 await waitFor(()=>{image=screen.getByRole('img',{name:'Result card'});expect(decodeURIComponent(image.getAttribute('src')!)).toContain('tUSDC · local rehearsal');});
 expect(f.requests.filter(r=>r.path.startsWith('/v1/share/')).every(r=>r.params.get('market_id')===f.marketId)).toBe(true);
 cleanup();client.clear();
});

test('social_period_and_profile_version_changes_remove_opted_in_receipt',async()=>{
 const {f,marketCandidates,currentMatch}=await nativeSocialFixture();await f.auth.login();vi.stubGlobal('fetch',f.fetch);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={f.auth} marketCandidates={marketCandidates} currentMatch={currentMatch}/>);
 const prepare=async()=>{const image=await prepareHistoryCard();
  fireEvent.click(screen.getByRole('checkbox',{name:'I want to export this card'}));
  expect(screen.getByRole('link',{name:'Download SVG'}).getAttribute('href')).toBe(image.getAttribute('src'));};
 await prepare();fireEvent.click(screen.getByRole('button',{name:'All time'}));
 await waitFor(()=>expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull());
 await prepare();fireEvent.click(screen.getByRole('button',{name:'This match'}));
 await waitFor(()=>expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull());
 await prepare();
 const request=f.requests.filter(r=>r.path.startsWith('/v1/share/')).at(-1)!;
 expect(request.params.get('period')).toBe('match');
 expect(request.params.get('source_id')).toBe(currentMatch.sourceId);
 expect(request.params.get('fixture_id')).toBe(currentMatch.fixtureId);
 expect(request.params.get('market_id')).toBe(f.marketId);
 const version=f.privateProfile().version;fireEvent.click(screen.getByLabelText('Allow public X link'));fireEvent.click(screen.getByRole('button',{name:'Save choices'}));
 await waitFor(()=>expect(f.privateProfile().version).not.toBe(version));
 expect(f.requests.filter(row=>row.path==='/v1/privacy').at(-1)?.body).toEqual({expected_version:version,reveal_open_positions:false,x_public_link:true});
 await waitFor(()=>expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull());
});

test('receipt_paper_spans_the_text_columns_to_its_left_margin',()=>{
 // The torn bottom edge walks from the right margin back to x=8; a short edge left text off the paper.
 const d=/<path d="(M8 8h296[^"]*)"/.exec(receiptArt)![1]!;
 const points:[number,number][]=[];let x=0,y=0;
 for(const [,op,args] of d.matchAll(/([MhlvHVZ])([^MhlvHVZ]*)/g)){
  const n=(args!.match(/-?\d+(?:\.\d+)?/g)??[]).map(Number);
  if(op==='M'){[x,y]=[n[0]!,n[1]!];}
  else if(op==='h')x+=n[0]!;else if(op==='v')y+=n[0]!;else if(op==='H')x=n[0]!;else if(op==='V')y=n[0]!;
  else if(op==='l')for(let i=0;i<n.length;i+=2){x+=n[i]!;y+=n[i+1]!;points.push([x,y]);}
  if(op!=='l'&&op!=='Z')points.push([x,y]);
 }
 const bottom=points.filter(([,py])=>py>=624);
 expect(Math.min(...bottom.map(([px])=>px))).toBe(8);
 expect(Math.max(...bottom.map(([px])=>px))).toBe(352);
 expect(points.at(-1)).toEqual([8,8]);
 const columns=[...receiptArt.matchAll(/M(\d+) \d+h312/g)].map(m=>Number(m[1]));
 expect(columns.length).toBeGreaterThan(0);
 for(const column of columns)expect(column).toBeGreaterThanOrEqual(8);
});

