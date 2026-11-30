import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {cleanup,render,screen} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {HONESTY,PNL_TIER_HIGH_BPS,PNL_TIER_ULTRA_BPS,SharePnlButton,drawPnlCard,isShareable,multipleText,pnlFigures,pnlSummary,pnlTier,roiText,truncUsd,type PnlResult} from '../src/purchases/pnl-card';

beforeEach(()=>{vi.spyOn(HTMLCanvasElement.prototype,'getContext').mockReturnValue(null);});
afterEach(()=>{cleanup();vi.restoreAllMocks();});
const usdc=(units:number)=>BigInt(Math.round(units*1_000_000));
const result=(paid:bigint,payout:bigint,extra:Partial<PnlResult>={}):PnlResult=>({question:'Will England score next?',match:'England 2–2 Argentina',side:'Yes',paidMicro:paid,payoutMicro:payout,entries:[{minute:'61′',paidMicro:paid}],settledLabel:'FT',...extra});

test('tier thresholds: <3× normal, 3–10× high, ≥10× ultra (bps and plain multiples)',()=>{
 expect(PNL_TIER_HIGH_BPS).toBe(30_000n);expect(PNL_TIER_ULTRA_BPS).toBe(100_000n);
 expect(pnlTier(29_999n)).toBe('normal');expect(pnlTier(30_000n)).toBe('high');expect(pnlTier(99_999n)).toBe('high');expect(pnlTier(100_000n)).toBe('ultra');
 expect(pnlTier(1.01)).toBe('normal');expect(pnlTier(2.999)).toBe('normal');expect(pnlTier(3)).toBe('high');expect(pnlTier(9.99)).toBe('high');expect(pnlTier(10)).toBe('ultra');expect(pnlTier(142)).toBe('ultra');
 expect(pnlTier(Number.NaN)).toBe('normal');
});
test('exact BigInt math: USDC half-up to 2 decimals, labels by the shared roi-display rule (FP-060 step 5)',()=>{
 const f=pnlFigures(result(usdc(10),usdc(142)));
 expect(f).toMatchObject({multipleBps:142_000n,profitMicro:132_000_000n,roiBps:132_000n,tier:'ultra',multipleLabel:'×14.2',roiLabel:'+1,320%',paid:'10.00',payout:'142.00',profit:'+132.00'});
 // operator 2026-10-14 MVP-DEMO: USDC amounts round half-up like the position card; FP-060 step 5: the multiple and ROI too
 // (`formatMultiple`/`formatRoiPercent`, the decided card's rule): 3.3333… → ×3.33, +233%.
 const g=pnlFigures(result(3_000_000n,9_999_999n));
 expect(g).toMatchObject({multipleLabel:'×3.33',payout:'10.00',profit:'+7.00',roiLabel:'+233%',tier:'high'});
 expect(truncUsd(1_234_567_891n)).toBe('1,234.57');expect(truncUsd(-5_009_999n)).toBe('−5.01');expect(truncUsd(4_999n,true)).toBe('+0.00');
 expect(multipleText(12_599n)).toBe('×1.26');expect(multipleText(12_549n)).toBe('×1.25');expect(multipleText(999_999n)).toBe('×100');expect(multipleText(994_999n)).toBe('×99.5');expect(multipleText(12_345_678n)).toBe('×1,235');
 expect(roiText(250n)).toBe('+3%');expect(roiText(49n)).toBe('+<1%');expect(roiText(-10_000n)).toBe('−100%');
 // Values beyond Number precision stay exact.
 const huge=pnlFigures(result(1n,10n**18n));expect(huge.multipleLabel).toBe(`×${(10n**18n).toString().replace(/\B(?=(\d{3})+(?!\d))/g,',')}`);
});
test('only WON with profit > 0 is shareable: lost, void, refund and break-even get no button',()=>{
 expect(isShareable(result(usdc(10),usdc(12.5)))).toBe(true);
 for(const item of [result(usdc(10),0n),result(usdc(10),usdc(10)),result(usdc(10),usdc(9)),result(0n,usdc(5)),result(usdc(10),usdc(30),{kind:'lost'}),result(usdc(10),usdc(30),{kind:'void'}),null,undefined]){
  expect(isShareable(item)).toBe(false);
  const ui=render(<SharePnlButton result={item}/>);expect(ui.container.innerHTML).toBe('');expect(screen.queryByRole('button',{name:/share p&l/i})).toBeNull();cleanup();
 }
});
test('button opens a titled dialog with an img canvas, download/copy actions and copy fallback',async()=>{
 const user=userEvent.setup();
 render(<SharePnlButton result={result(usdc(10),usdc(142))}/>);
 const trigger=screen.getByRole('button',{name:/share p&l card, ×14\.2 \+1,320%/i});
 expect(trigger.textContent).toContain('Share P&L');expect(trigger.getAttribute('data-tier')).toBe('ultra');
 await user.click(trigger);
 const dialog=screen.getByRole('dialog',{name:'Share your P&L'});
 const card=screen.getByRole('img');
 expect(card.tagName).toBe('CANVAS');expect(card.getAttribute('aria-label')).toContain('×14.2');expect(card.getAttribute('aria-label')).toContain(HONESTY);
 expect(dialog.textContent).toContain(HONESTY);
 expect(screen.getByRole('button',{name:'Download PNG'})).toBeTruthy();
 await user.click(screen.getByRole('button',{name:'Copy image'}));
 expect((await screen.findByRole('status')).textContent).toBe('Copy not supported — use Download');
});
test('normal and high tiers label the trigger; summary carries match, side, entries and settle',()=>{
 render(<><SharePnlButton result={result(usdc(10),usdc(12.5))}/><SharePnlButton result={result(usdc(4),usdc(20))}/></>);
 const [normal,high]=screen.getAllByRole('button');
 expect(normal!.getAttribute('data-tier')).toBe('normal');expect(high!.getAttribute('data-tier')).toBe('high');
 const text=pnlSummary(result(usdc(10),usdc(12.5),{entries:[{minute:'12′',paidMicro:usdc(4)},{minute:'61′',paidMicro:usdc(6)}]}));
 expect(text).toContain('England 2–2 Argentina');expect(text).toContain('Yes won ×1.25 (+25%)');expect(text).toContain('Entries 12′, 61′');expect(text).toContain('Settled FT');
});
test('drawing is a guarded no-op without a 2D context (jsdom)',()=>{
 expect(drawPnlCard(document.createElement('canvas'),result(usdc(10),usdc(142)),2)).toBe(false);
});
