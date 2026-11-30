/** Synthetic read-owner inputs only: the accordion shows verified terms, observed status and supplied economics, nothing else. */
import {afterEach,expect,test} from 'vitest';
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import raw from '../../../clients/ts/tests/fixtures/market-projection.json';
import {MatchMarkets,type MatchMarketsProps} from '../src/markets/match-markets';
import type {MarketEconomics} from '../src/markets/market-economics';
import {marketDisplay} from '../src/display/teams';
afterEach(cleanup);
const Q64=1n<<64n;
function fixture(){
 const p=structuredClone(raw) as MarketsProjection;p.freshness='fresh';p.finalized_current=true;
 p.match={period:'second_half',clock_ms:'3300000',score:[1,1],timeline:[{side:1,period:1,clock_ms:'600000',confirmed:true,valid:true},{side:2,period:2,clock_ms:'3240000',confirmed:true,valid:true}],healthy:true,var_active:false};
 for(const row of p.markets){row.original_terms.question.period=2;row.original_terms.opening_clock_ms='3000000';row.observed!.status='open';}
 return p;
}
const verified=(row:NativeTermsInput)=>marketDisplay(row,{marketId:row.market_id,termsHash:row.terms_hash} as Parameters<typeof marketDisplay>[1]);
function view(p:MarketsProjection,extra:Partial<MatchMarketsProps>={}){return <MatchMarkets projection={p} rows={p.markets} display={verified} selectedId={p.markets[0]!.market_id} names={['Team 1','Team 2']} archive={false} {...extra}/>;}
const economics:MarketEconomics={reserveR:18_420_550_000n,totalGross:0n,buyCount:3n,outcomes:[{r:0n,s:0n,p:1842n*Q64/1000n+1n},{r:0n,s:0n,p:1214n*Q64/1000n+1n}]};
test('market page lists the other markets of the match, never its own, as ds-panel accordion cards',()=>{
 const p=fixture();render(view(p));const list=screen.getByRole('region',{name:'Markets in this match'});
 const cards=list.querySelectorAll('details.ds3-mm-card');expect(cards).toHaveLength(1);
 expect(list.textContent).not.toContain(p.markets[0]!.market_id);expect(within(list).getByText('Will Team 2 equalize before full-time?')).toBeTruthy();
 expect(within(list).getByText('Opened 50′ at 1–0 · closes FT')).toBeTruthy();expect(cards[0]!.hasAttribute('open')).toBe(false);
});
test('without a verified price source the card shows outcome chips without prices; with economics it shows stored prices and pool',()=>{
 const p=fixture();const ui=render(view(p));const list=screen.getByRole('region',{name:'Markets in this match'});
 const chips=list.querySelectorAll('.ds3-mm-chip');expect(chips).toHaveLength(2);expect([...chips].map(chip=>chip.textContent)).toEqual(['Yes','No']);expect([...chips].map(chip=>[chip.getAttribute('title'),chip.getAttribute('aria-label')])).toEqual([['Yes','Yes'],['No','No']]);
 expect(list.textContent).not.toMatch(/\d\.\d{3}/);expect(list.textContent).not.toContain('Pool');
 ui.rerender(view(p,{economics:row=>row.market_id===p.markets[1]!.market_id?economics:undefined}));
 expect([...list.querySelectorAll('.ds3-mm-chip')].map(chip=>chip.textContent)).toEqual(['Yes1.842','No1.214']);expect(within(list).getByText('$18,420.55')).toBeTruthy();expect(within(list).queryByText('$18,420.550000')).toBeNull();
 expect(list.querySelector('.ds3-mm-chip')!.getAttribute('aria-label')).toBe('Yes · stored price 1.842 USDC / 1K tokens');
 ui.rerender(view(p,{economics:()=>({...economics,outcomes:[economics.outcomes[0]!]})}));expect(list.textContent).not.toMatch(/\d\.\d{3}/);
});
test('hub lists every market, featured first and open by default; one card open at a time',()=>{
 const p=fixture();render(view(p,{includeSelected:true,defaultOpenId:p.markets[0]!.market_id,title:'Markets in this match'}));
 const list=screen.getByRole('region',{name:'Markets in this match'});expect(within(list).getByRole('heading',{name:'Markets in this match'})).toBeTruthy();expect(within(list).getByText('2 markets · 2 live')).toBeTruthy();
 const cards=[...list.querySelectorAll('details.ds3-mm-card')] as HTMLDetailsElement[];expect(cards).toHaveLength(2);
 expect(cards[0]!.textContent).toContain('Who scores next?');expect(cards[0]!.open).toBe(true);expect(cards[1]!.open).toBe(false);
 cards[1]!.open=true;fireEvent(cards[1]!,new Event('toggle'));expect(cards[1]!.open).toBe(true);expect(cards[0]!.open).toBe(false);
 const cta=within(cards[1]!).getByRole('link',{name:/Open market/});expect(cta.getAttribute('href')).toBe(`/markets/${p.markets[1]!.market_id}`);
});
test('status badges come from observed status and freshness; resolved shows the winner with ✓ won and View results',()=>{
 const p=fixture();p.markets[1]!.observed!.status='resolved';p.markets[1]!.observed!.winning_outcome=0;const ui=render(view(p));
 const list=screen.getByRole('region',{name:'Markets in this match'});expect(within(list).getByText('RESOLVED')).toBeTruthy();
 expect(list.querySelector('.ds3-mm-chip')!.textContent).toBe('Yes✓ won');expect(within(list).getByRole('link',{name:/View results/})).toBeTruthy();
 expect(within(list).getByText('Opened 50′ at 1–0 · resolved 54′')).toBeTruthy();
 p.markets[1]!.observed!.status='open';ui.rerender(view(p,{archive:true}));expect(within(list).getByText('Archive')).toBeTruthy();expect(within(list).queryByText('LIVE')).toBeNull();
 p.freshness='stale';ui.rerender(view(p));expect(within(list).getByText('Stale')).toBeTruthy();
 p.markets[1]!.observed=null;ui.rerender(view(p));expect(within(list).getByText('Unknown')).toBeTruthy();expect(within(list).getByRole('link',{name:/Open market/})).toBeTruthy();
 p.markets[1]!.observed={...structuredClone(raw).markets[1]!.observed!,status:'void'} as MarketsProjection['markets'][number]['observed'];ui.rerender(view(p));expect(within(list).getByText('VOID')).toBeTruthy();expect(list.querySelectorAll('.ds3-mm-chip')).toHaveLength(0);
 const voided=within(list).getByText('Cancelled — full refund');expect(voided.getAttribute('title')).toContain('refunded in full');
 const card=list.querySelector('details.ds3-mm-card') as HTMLDetailsElement;card.open=true;fireEvent(card,new Event('toggle'));expect(within(card).getByText(/every entry is refunded in full/)).toBeTruthy();expect(within(card).getByRole('link',{name:/View results/})).toBeTruthy();
});
test('unverified or unbound rows are never listed and an empty list renders nothing',()=>{
 const p=fixture();const ui=render(view(p,{display:row=>row.market_id===p.markets[0]!.market_id?verified(row):undefined}));expect(screen.queryByRole('region',{name:'Markets in this match'})).toBeNull();
 p.markets[1]!.original_terms.fixture_id='92';ui.rerender(view(p));expect(screen.queryByRole('region',{name:'Markets in this match'})).toBeNull();
});
test('motion: MODEL strike gives only the markets opened by the replayed goal a lava-edge entrance',()=>{
 const p=fixture();p.markets[1]!.original_terms.opening_clock_ms='3240000';
 const ui=render(view(p,{includeSelected:true}));const list=screen.getByRole('region',{name:'Markets in this match'});expect(list.querySelector('[data-strike]')).toBeNull();
 ui.rerender(view(p,{includeSelected:true,strike:{key:'x'}}));
 const marked=[...list.querySelectorAll('details.ds3-mm-card')].filter(card=>card.hasAttribute('data-strike'));
 expect(marked).toHaveLength(1);expect(marked[0]!.textContent).toContain('Will Team 2 equalize');expect(marked[0]!.getAttribute('data-strike')).toBe('a');
});
