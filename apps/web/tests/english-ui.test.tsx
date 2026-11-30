import {webcrypto} from 'node:crypto';
import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {readShareCard,verifyNativeTerms,type MarketsProjection} from '@flashpoint/client';
import html from '../index.html?raw';
import nativeProjection from '../../../clients/ts/tests/fixtures/market-projection.json';
import {AppShell} from '../src/components/app-shell';
import {MoneyValue} from '../src/components/money-value';
import {TradePanel} from '../src/purchases/trade-panel';
import {ShareCard,shareSvg} from '../src/social/share-card';
import {formatMoney} from '../src/social/accounting';
import {socialFixture,ENDPOINT,WALLET,MARKET_ID} from './fixtures/social';
const projection=()=>structuredClone(nativeProjection) as MarketsProjection;
afterEach(()=>{cleanup();vi.unstubAllGlobals();localStorage.clear();});

test('English document and navigation identify the default product language',()=>{
 const document=new DOMParser().parseFromString(html,'text/html');
 expect(document.documentElement.lang).toBe('en');
 expect(document.title).toBe('Flashpoint — live football prediction markets');
 render(<AppShell walletSlot={<span>Wallet</span>}><p>Content</p></AppShell>);
 expect(screen.getByRole('navigation',{name:'Main navigation'})).toBeTruthy();
 expect(screen.getByRole('link',{name:'Live'})).toBeTruthy();
 expect(screen.getByRole('link',{name:'Skip to content'}).getAttribute('href')).toBe('#main-content');
});

test('English ticket accepts dot decimals exactly and rejects commas with a correction',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 const terms=await verifyNativeTerms(projection().markets[0]),quoted=vi.fn(async()=>{});
 render(<TradePanel review={null} currentFingerprint={null} onSign={async()=>{}} pending={false} terms={terms} disabledReason={null} onQuote={quoted} onChange={()=>{}}/>);
 fireEvent.change(screen.getAllByRole('textbox')[0]!,{target:{value:'0.400001'}});

 await waitFor(()=>expect(quoted).toHaveBeenCalledWith({outcome:0,gross:400001n,toleranceBps:1000,referrer:null}));
 expect(screen.getByRole('textbox',{name:'Amount USDC'})).toBeTruthy();
 fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0,400001'}});

 await waitFor(()=>expect(screen.getByRole('alert').textContent).toContain('Use a dot'));
 expect(quoted).toHaveBeenCalledTimes(1);
});

test('English amounts keep exact integers and unknown distinct from zero',()=>{
 render(<><MoneyValue amount={9_007_199_254_740_993n} unit="USDC" label="Amount"/><MoneyValue amount={1_000_000_001n} unit="SOL"/><MoneyValue amount={1n} unit="shares"/><MoneyValue amount={null} unit="USDC" label="Unknown fee"/><MoneyValue amount={0n} unit="USDC" label="Zero"/></>);
 expect(screen.getByLabelText('Amount').textContent).toBe('9,007,199,254.740993 USDC');
 expect(screen.getByText('1.000000001 SOL')).toBeTruthy();
 expect(screen.getByText('0.0000000000000000000542101086242752217003726400434970855712890625 shares')).toBeTruthy();
 expect(screen.getByLabelText('Unknown fee').textContent).toBe('unknown USDC');
 expect(screen.getByLabelText('Zero').textContent).toBe('0.000000 USDC');
 expect(formatMoney('-9007199254740993')).toBe('-9007199254.740993 USDC');
 expect(formatMoney(null)).toBe('Unavailable');
});

test('English ticket shows and captures the attributed wallet before quote',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 const terms=await verifyNativeTerms(projection().markets[0]),quoted=vi.fn(async()=>{});
 render(<TradePanel review={null} currentFingerprint={null} onSign={async()=>{}} pending={false} terms={terms} referrer={WALLET} disabledReason={null} onQuote={quoted} onChange={()=>{}}/>);
 expect(screen.getByText(`Referrer: ${WALLET}`)).toBeTruthy();
 fireEvent.change(screen.getByRole('textbox',{name:'Amount USDC'}),{target:{value:'0.400001'}});
 await waitFor(()=>expect(quoted).toHaveBeenCalledWith({outcome:0,gross:400001n,toleranceBps:1000,referrer:WALLET}));
});

test('known native captions are English after canonical verification without identity changes',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 for(const row of projection().markets){
  const before=JSON.stringify(row),terms=await verifyNativeTerms(row),binary=row.original_terms.question.predicate===0;
  expect(terms.question).toBe(binary?'Will Participant 2 equalize before the end of the current half?':'Who will score the next goal before the end of the current half?');
  expect(terms.period).toBe('Half 1');
  expect(terms.outcomes).toEqual(binary?[{index:0,label:'Yes'},{index:1,label:'No'}]:[{index:0,label:'Participant 1'},{index:1,label:'Participant 2'},{index:2,label:'No goal'}]);
  expect(terms.marketId).toBe(row.market_id);expect(terms.termsHash).toBe(row.terms_hash);
  expect(JSON.stringify(row)).toBe(before);
  await expect(verifyNativeTerms({...row,terms_hash:'00'.repeat(32)})).rejects.toThrow('Immutable terms identity mismatch');
 }
});

test('English voluntary export preserves source content and exact finalized amounts',async()=>{
 vi.stubGlobal('crypto',webcrypto);const f=await socialFixture();
 const card=await readShareCard(ENDPOINT,WALLET,{marketId:MARKET_ID,financialSnapshot:f.snapshot},{fetch:f.fetch});
 expect(f.requests.find(request=>request.path==='/v1/share/'+WALLET)?.params.get('financial_snapshot')).toBe(f.snapshot);
 expect(card.metadata.financial_snapshot_id).toBe(f.snapshot);
 const metadata={...card.metadata,title:'Имя автора <&>'};
 const svg=shareSvg(metadata,{question:metadata.title});
 expect(svg).toContain('Имя автора &lt;&amp;&gt;');
 expect(svg).toContain('Profit');expect(svg).toContain('+$1');
 render(<ShareCard metadata={metadata} link="/markets/test"/>);const breakdown=screen.getByText('Card breakdown').closest('details')!;expect(breakdown.open).toBe(false);fireEvent.click(screen.getByText('Card breakdown'));expect(breakdown.textContent).toContain(metadata.title);expect(breakdown.textContent).toContain('1.000000 USDC');
 expect(screen.queryByRole('link',{name:'Download SVG'})).toBeNull();
 fireEvent.click(screen.getByRole('checkbox',{name:'I want to export this card'}));
 expect(screen.getByRole('link',{name:'Download SVG'}).getAttribute('download')).toBe(`flashpoint-${MARKET_ID}.svg`);
});

test('one primary navigation exposes existing sections with an explicit active page',()=>{
 render(<AppShell walletSlot={<span>Wallet</span>} activeSection="leaderboard" profileHref="/profile/11111111111111111111111111111111"><p>Content</p></AppShell>);
 const navigation=screen.getByRole('navigation',{name:'Main navigation'});
 expect(navigation.querySelectorAll('a').length).toBe(3);
 expect(screen.getByRole('link',{name:'Live'}).getAttribute('href')).toBe('/markets');
 expect(screen.getByRole('link',{name:'Leaderboard'}).getAttribute('aria-current')).toBe('page');
 expect(screen.getByRole('link',{name:'Profile'}).getAttribute('href')).toBe('/profile/11111111111111111111111111111111');
});

test('buy-only disclosure is available in the ticket before requesting a quote',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 const terms=await verifyNativeTerms(projection().markets[0]);
 render(<TradePanel review={null} currentFingerprint={null} onSign={async()=>{}} pending={false} terms={terms} disabledReason={null} onQuote={async()=>{}} onChange={()=>{}}/>);
 expect(screen.getByText('No selling before resolution · payout comes from the resolved pool')).toBeTruthy();
});
