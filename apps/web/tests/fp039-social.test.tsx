/** operator 2026-10-14 round 2: MODEL SocialFi is filled with fictional traders, Follow toggles and a pre-filled UberDegen72 profile. */
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {getAddressDecoder} from '@solana/kit';
import {readWalletAnalytics,type AnalyticsPositionRow,type AnalyticsSummaryRow} from '@flashpoint/client';
import {SocialView,installSocialModel} from '../src/social/social-view';
import {modelRoi} from '../src/social/leaderboard-view';
import {settledProfitCurve} from '../src/social/wallet-profile';
import {loadProfileSnapshot,loadSocialRanking} from '../src/api/social-queries';
import {createModelSocial,MODEL_PROFILE_NAME,MODEL_SOCIAL_NOTICE} from '../e2e/fixtures/fp039-social';
import {ENDPOINT,WALLET,socialFixture} from './fixtures/social';

const GENESIS=getAddressDecoder().decode(new Uint8Array(32).fill(11));
beforeEach(()=>vi.stubGlobal('crypto',webcrypto));
afterEach(()=>{cleanup();installSocialModel(null);vi.restoreAllMocks();vi.unstubAllGlobals();});
async function model(){
 const fixture=await socialFixture();await fixture.auth.login();
 const social=await createModelSocial({wallet:WALLET,endpoint:ENDPOINT,genesis:GENESIS,base:fixture.fetch});
 vi.stubGlobal('fetch',social.fetch);installSocialModel(social.model);return {fixture,social};
}

test('model_leaderboard_renders_fictional_rows_follow_toggles_and_survives_the_old_5_minute_expiry',async()=>{
 const {fixture}=await model();
 // Root cause regression: the shared fixture froze its snapshot clock at load; 10 minutes later reads must still admit.
 const real=Date.now.bind(Date);vi.spyOn(Date,'now').mockImplementation(()=>real()+600_000);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'leaderboard'}} auth={fixture.auth}/>);
 const table=await screen.findByRole('table');
 expect(screen.queryByText('Could not load these results. Refresh and try again.')).toBeNull();
 expect(screen.getByText(MODEL_SOCIAL_NOTICE)).toBeTruthy();
 const rows=within(table).getAllByRole('row').slice(1);
 expect(rows.length).toBeGreaterThanOrEqual(30);
 expect(within(table).getAllByText('UberDegen69').length).toBeGreaterThan(0);
 expect(within(table).getByText('Kekius Maximus')).toBeTruthy();
 expect(within(table).getByText('Harry Bölz')).toBeTruthy();
 const own=within(table).getByText(MODEL_PROFILE_NAME).closest('tr')!;
 expect(within(own).getByText('You')).toBeTruthy();
 expect((within(own).getByRole('button',{name:'You cannot follow yourself'}) as HTMLButtonElement).disabled).toBe(true);
 const follow=within(table).getByRole('button',{name:'Follow Kekius Maximus'});
 expect(follow.getAttribute('aria-pressed')).toBe('false');
 fireEvent.click(follow);
 const following=within(table).getByRole('button',{name:'Unfollow Kekius Maximus'});
 expect(following.textContent).toBe('Following');expect(following.getAttribute('aria-pressed')).toBe('true');
 fireEvent.click(following);
 expect(within(table).getByRole('button',{name:'Follow Kekius Maximus'}).textContent).toBe('Follow');
 // Top-3 cards carry Follow too; Biggest multiples is filled (no "Unavailable").
 const podium=screen.getByRole('region',{name:'Top three'});
 expect(within(podium.parentElement!).getAllByRole('button',{name:/^Follow /}).length).toBeGreaterThanOrEqual(3);
 const side=screen.getByRole('complementary',{name:'Biggest multiples'});
 expect(within(side).queryByText(/Unavailable/)).toBeNull();
 expect(within(side).getAllByRole('listitem').length).toBeGreaterThanOrEqual(4);
 expect(within(side).getByText(/Will Saint Ives Town equalize/)).toBeTruthy();
 // operator 2026-10-14 round 3: no 'This match' period; ROI > +100% reads as ×(1 + ROI); Volume ≫ Profit.
 expect(screen.getAllByRole('tab').map(tab=>tab.textContent)).toEqual(['7 days','All time']);
 expect(screen.queryByRole('tab',{name:'This match'})).toBeNull();
 const top=within(table).getAllByText('UberDegen69')[0]!.closest('tr')!;
 expect(within(top).getByText('×2.21')).toBeTruthy();
 const volume=Number(top.querySelectorAll('td.lb-c-num')[3]!.textContent!.replace(/[^\d]/g,''));
 expect(volume).toBeGreaterThan(600_000);expect(volume).toBeLessThan(625_000);
 expect(within(within(table).getByText('Wen Lambo').closest('tr')!).getByText('+96%')).toBeTruthy();
 for(const row of rows.filter(row=>row.querySelector('.lb-name'))){
  const cells=[...row.querySelectorAll('td.lb-c-num')].map(cell=>cell.textContent??'');
  const profit=Math.abs(Number(cells[0]!.replace(/[^\d.]/g,''))),vol=Number(cells[3]!.replace(/[^\d]/g,''));
  expect(vol).toBeGreaterThan(profit*5);
 }
 // All time carries the deck's headline numbers.
 fireEvent.click(screen.getByRole('tab',{name:'All time'}));
 await waitFor(()=>expect(screen.getAllByText('+$241,086.00').length).toBeGreaterThan(0));
});

test('model_roi_display_rule_percent_up_to_100_then_multiplier (operator 2026-10-14 round 3)',()=>{
 const r=(numerator:number,denominator:number)=>modelRoi({numerator:String(numerator),denominator:String(denominator)});
 expect(r(96,100)).toBe('+96%');expect(r(100,100)).toBe('+100%');expect(r(1193,1000)).toBe('×2.19');
 expect(r(512,100)).toBe('×6.12');expect(r(1150,100)).toBe('×12.5');expect(r(2417,100)).toBe('×25.2');
 expect(r(-38,100)).toBe('\u221238%');expect(r(-55,100)).toBe('\u221255%');expect(r(0,100)).toBe('0%');
 expect(r(1,0)).toBeNull();expect(modelRoi(null)).toBeNull();
});

test('model_profile_defaults_to_a_filled_UberDegen72_with_resolved_history',async()=>{
 const {fixture}=await model();
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={fixture.auth}/>);
 expect(await screen.findByRole('heading',{level:2,name:MODEL_PROFILE_NAME})).toBeTruthy();
 // operator 2026-10-14 round 3: no page title block (Profile / Leaderboard / address / Log out); a small notice sits by the name.
 expect(screen.queryByRole('heading',{level:1})).toBeNull();
 expect(screen.queryByRole('button',{name:/log out/i})).toBeNull();
 expect(screen.queryByText(MODEL_SOCIAL_NOTICE)).toBeNull();
 const note=screen.getByText('Prototype data · fictional traders');
 expect(note.className).toBe('wallet-model-note');expect(note.closest('.wallet-name-row')).toBeTruthy();
 expect(screen.queryByRole('button',{name:'This match'})).toBeNull();
 expect(screen.getByRole('button',{name:'1W · Last 7 days'})).toBeTruthy();
 expect(document.querySelector('.wallet-profile--model')).toBeTruthy();
 const settled=await screen.findByRole('region',{name:'Settled profit'});
 expect(within(settled).getByText('+$3,937.00')).toBeTruthy();
 const history=await screen.findByRole('table');
 expect(within(history).getAllByText('Won').length).toBeGreaterThanOrEqual(3);
 expect(within(history).getAllByText('Lost').length).toBeGreaterThanOrEqual(1);
 expect(within(history).getByText('Who takes the lead? · OMR 2–1 KES')).toBeTruthy();
 expect(within(history).getByText('+$2,875.00')).toBeTruthy();
 // ROI rule: 250 → 3,125 is ×12.5 (not +1150%); the 7-day summary ROI 119.3% is ×2.19.
 expect(within(history).getByText('×12.5')).toBeTruthy();
 expect(within(settled).getByText('×2.19')).toBeTruthy();
 expect(screen.queryByText('Public financial data unavailable.')).toBeNull();
});

test.each([0,29])('foreign_model_profile_%i_has_a_chart_and_mixed_resolved_history_in_both_periods',async(index)=>{
 const {fixture,social}=await model(),subject=social.wallets[index]!;
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:subject}} auth={fixture.auth}/>);
 expect(await screen.findByRole('heading',{level:2,name:social.model.names.get(subject)!})).toBeTruthy();
 for(const period of ['7d','all-time']){
  if(period==='all-time')fireEvent.click(screen.getByRole('button',{name:'All time'}));
  await waitFor(()=>expect(screen.getByRole('slider',{name:'Cumulative settled profit by resolution time'}).getAttribute('aria-valuemax')).toBe(String(index===0?(period==='7d'?31:212):(period==='7d'?3:13))));
  const chart=screen.getByRole('slider',{name:'Cumulative settled profit by resolution time'});
  const history=await screen.findByRole('table',{name:'Completed positions'});
  expect(within(history).getAllByText('Won').length).toBeGreaterThan(0);
  expect(within(history).getAllByText('Lost').length).toBeGreaterThan(0);
  expect(chart.className).toContain(index===0?'wallet-curve--positive':'wallet-curve--negative');
  expect(screen.queryByText(/No verified settlement history/)).toBeNull();
  // FP-060 1c: main's money disclosure stays in the MODEL profile too (W39 had removed it).
  expect(screen.getByText(/VOID refunds/).closest('dt')?.textContent).toBe('VOID refunds · excluded from ROI');
 }
});

test('fictional_top_trader_curve_keeps_material_losses_and_irregular_settlement_sessions',async()=>{
 vi.spyOn(Date,'now').mockReturnValue(1_800_000_000_000);
 const {social}=await model(),signal=new AbortController().signal;
 for(const period of ['7d','all-time'] as const){
  const {financial}=await loadProfileSnapshot(ENDPOINT,social.wallets[0]!,{period},signal);
  const summary=financial.summary.rows[0] as AnalyticsSummaryRow,rows=financial.history.rows as AnalyticsPositionRow[];
  const curve=settledProfitCurve(financial.history,summary,true)!;
  const chronological=[...rows].sort((a,b)=>BigInt(a.terminal_time!)<BigInt(b.terminal_time!)?-1:1);
  let previous=0n;
  for(const [index,point] of curve.entries()){
   // A losing completed trade must move the actual plotted cumulative series down by its exact loss.
   expect(point.cumulative-previous).toBe(BigInt(chronological[index]!.profit_micro!));previous=point.cumulative;
  }
  const losses=rows.filter(row=>BigInt(row.profit_micro!)<0n).map(row=>-BigInt(row.profit_micro!));
  const scale=BigInt(summary.profit_micro!);
  let peak=0n,drawdown=0n;
  for(const point of curve){peak=point.cumulative>peak?point.cumulative:peak;drawdown=peak-point.cumulative>drawdown?peak-point.cumulative:drawdown;}
  // MODEL shape must visibly fall relative to its plotted profit, with several signed losses.
  expect(drawdown*10n).toBeGreaterThanOrEqual(scale);
  expect(losses.filter(loss=>loss*100n>=scale).length).toBeGreaterThanOrEqual(3);
  const gains=rows.filter(row=>BigInt(row.profit_micro!)>0n).map(row=>BigInt(row.profit_micro!));
  expect(gains.reduce((largest,gain)=>gain>largest?gain:largest,0n)).toBeGreaterThan(gains.reduce((smallest,gain)=>gain<smallest?gain:smallest,gains[0]!)*20n);
  const gaps=curve.slice(1).map((point,index)=>point.time-curve[index]!.time);
  expect(gaps.reduce((largest,gap)=>gap>largest?gap:largest,0n)).toBeGreaterThan(gaps.reduce((smallest,gap)=>gap<smallest?gap:smallest,gaps[0]!)*4n);
  expect(previous.toString()).toBe(summary.profit_micro);
 }
});

test.each(['7d','all-time'] as const)('own_%s_curve_reflects_each_existing_win_and_loss_without_rewriting_history',async(period)=>{
 const {fixture}=await model(),{financial}=await loadProfileSnapshot(ENDPOINT,WALLET,{period},new AbortController().signal);
 const summary=financial.summary.rows[0] as AnalyticsSummaryRow,rows=financial.history.rows as AnalyticsPositionRow[];
 const curve=settledProfitCurve(financial.history,summary,true)!;
 const chronological=[...rows].sort((a,b)=>BigInt(a.terminal_time!)<BigInt(b.terminal_time!)?-1:1);
 expect(chronological.map(row=>BigInt(row.profit_micro!))).toEqual((period==='7d'?[-600,1488,-450,624,2875]:[1560,-900,1240,810,-600,1488,-450,624,2875]).map(usd=>BigInt(usd)*1_000_000n));
 let previous=0n,up=0,down=0;
 for(const [index,point] of curve.entries()){
  const delta=point.cumulative-previous;
  expect(delta).toBe(BigInt(chronological[index]!.profit_micro!));previous=point.cumulative;
  if(delta>0n)up++;else if(delta<0n)down++;
 }
 expect(up).toBeGreaterThan(0);expect(down).toBeGreaterThan(0);expect(previous.toString()).toBe(summary.profit_micro);
 render(<SocialView endpoint={ENDPOINT} route={{kind:'profile',wallet:WALLET}} auth={fixture.auth}/>);
 if(period==='all-time')fireEvent.click(await screen.findByRole('button',{name:'All time'}));
 const chart=await screen.findByRole('slider',{name:'Cumulative settled profit by resolution time'});
 await waitFor(()=>expect(chart.getAttribute('aria-valuemax')).toBe(String(curve.length)));
 fireEvent.keyDown(chart,{key:'Home'});
 expect(chart.getAttribute('aria-valuetext')).toContain(period==='7d'?'−$600.00':'+$1,560.00');
 fireEvent.keyDown(chart,{key:'ArrowRight'});
 expect(chart.getAttribute('aria-valuetext')).toContain(period==='7d'?'+$888.00':'+$660.00');
 fireEvent.keyDown(chart,{key:'ArrowRight'});
 expect(chart.getAttribute('aria-valuetext')).toContain(period==='7d'?'+$438.00':'+$1,900.00');
});

test('every_fictional_trader_history_exactly_reproduces_ranking_totals_and_the_all_time_subset',async()=>{
 vi.spyOn(Date,'now').mockReturnValue(1_800_000_000_000);
 const {social}=await model(),signal=new AbortController().signal;
 const recent=await loadSocialRanking(ENDPOINT,{period:'7d'},'profit',signal),lifetime=await loadSocialRanking(ENDPOINT,{period:'all-time'},'profit',signal);
 const seenMarkets=new Set<string>();
 for(const subject of social.wallets){
  const periods=[];
  for(const [period,ranking] of [['7d',recent],['all-time',lifetime]] as const){
   // Exercise the existing SDK's amount, proof, PDA, ordering and paginated-read admission, not a fixture-only shortcut.
   const profile=await loadProfileSnapshot(ENDPOINT,subject,{period},signal),financial=profile.financial;
   const summary=financial.summary.rows[0] as AnalyticsSummaryRow,rows=financial.history.rows as AnalyticsPositionRow[];
   const headline=ranking!.rows.find(row=>row.wallet===subject)!;
   expect(rows.length).toBe(Number(headline.resolved_count));expect(summary.resolved_count).toBe(headline.resolved_count);
   const sum=(key:'gross_micro'|'profit_micro'|'entitlement_micro'|'winnings_micro'|'cashback_micro')=>rows.reduce((total,row)=>total+BigInt(row[key]!),0n).toString();
   expect(sum('gross_micro')).toBe(headline.gross);expect(sum('profit_micro')).toBe(headline.profit);
   expect(sum('entitlement_micro')).toBe(headline.entitlement);expect(sum('winnings_micro')).toBe(headline.winnings);expect(sum('cashback_micro')).toBe(headline.cashback);
   expect(summary.gross_micro).toBe(headline.gross);expect(summary.profit_micro).toBe(headline.profit);expect(summary.roi).toEqual(headline.roi);
   expect(rows.some(row=>BigInt(row.profit_micro!)>0n)).toBe(true);expect(rows.some(row=>BigInt(row.profit_micro!)<0n)).toBe(true);
   for(const row of rows){
    expect(row.status).toBe('resolved');expect(row.wallet).toBe(subject);expect(row.market_id).toMatch(/^[0-9a-f]{64}$/);
    expect(social.model.marketLabel(row.market_id)).not.toBeNull();
    const gross=BigInt(row.gross_micro!),profit=BigInt(row.profit_micro!),payout=BigInt(row.entitlement_micro!);
    expect(gross).toBeGreaterThan(0n);expect(payout).toBeGreaterThanOrEqual(0n);expect(profit).toBe(payout-gross);
    expect(row.roi).toEqual({numerator:profit.toString(),denominator:gross.toString()});
    expect(row.result_multiple).toEqual({numerator:payout.toString(),denominator:gross.toString()});
    expect(row.paid_micro).toBe(row.entitlement_micro);expect(row.claimable_micro).toBe('0');expect(row.refund_micro).toBe('0');
    expect(row.outcomes.reduce((total,outcome)=>total+BigInt(outcome.entry_gross_micro!),0n)).toBe(gross);
    const terminal=BigInt(row.terminal_time!),asOf=BigInt(financial.summary.page.as_of_unix!);
    expect(terminal).toBeLessThanOrEqual(asOf);if(period==='7d')expect(terminal).toBeGreaterThanOrEqual(asOf-604800n);
   }
   const curve=settledProfitCurve(financial.history,summary,true);
   const chronological=[...rows].sort((a,b)=>BigInt(a.terminal_time!)<BigInt(b.terminal_time!)?-1:1);
   expect(curve).toHaveLength(rows.length);
   let previous=0n;
   for(const [index,point] of curve!.entries()){
    expect(point.cumulative-previous).toBe(BigInt(chronological[index]!.profit_micro!));previous=point.cumulative;
   }
   expect(curve?.at(-1)?.cumulative.toString()).toBe(summary.profit_micro);
   expect(financial.positions.rows).toHaveLength(0);
   periods.push({rows,asOf:BigInt(financial.summary.page.as_of_unix!)});
  }
  const [week,all]=periods as [typeof periods[number],typeof periods[number]];
  expect(all.rows.filter(row=>BigInt(row.terminal_time!)>=all.asOf-604800n)).toEqual(week.rows);
  for(const row of all.rows){expect(seenMarkets.has(row.market_id)).toBe(false);seenMarkets.add(row.market_id);}
 }
},30_000);

test('model_snapshot_expiry_is_refused_and_refresh_issues_fresh_bound_history',async()=>{
 const start=Date.now(),time=vi.spyOn(Date,'now').mockReturnValue(start),{social}=await model(),subject=social.wallets[0]!;
 const summary=await readWalletAnalytics(ENDPOINT,subject,{view:'summary',period:'7d',limit:100});
 time.mockReturnValue(start+600_000);
 await expect(readWalletAnalytics(ENDPOINT,subject,{view:'history',period:'7d',snapshot:summary.page.snapshot_id})).rejects.toThrow(/expiry/);
 const fresh=await loadProfileSnapshot(ENDPOINT,subject,{period:'7d'},new AbortController().signal);
 expect(fresh.financial.summary.page.snapshot_id).not.toBe(summary.page.snapshot_id);
 expect(fresh.financial.history.rows.length).toBe(31);
});

test('model_port_passes_unowned_wallets_origins_and_writes_to_the_existing_owner',async()=>{
 const base=vi.fn(async()=>Response.json({owner:'base'})),social=await createModelSocial({wallet:WALLET,endpoint:ENDPOINT,genesis:GENESIS,base});
 const other=getAddressDecoder().decode(new Uint8Array(32).fill(66));
 for(const [url,init] of [
  [ENDPOINT+'/v1/wallet-analytics/'+other,undefined],
  ['http://127.0.0.1:19999/v1/wallet-analytics/'+social.wallets[0],undefined],
  [ENDPOINT+'/v1/profiles/'+social.wallets[0],{method:'POST',body:'{}'}],
 ] as const){expect(await (await social.fetch(url,init)).json()).toEqual({owner:'base'});}
 expect(base).toHaveBeenCalledTimes(3);
});
