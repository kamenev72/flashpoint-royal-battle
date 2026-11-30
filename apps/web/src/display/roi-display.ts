/** Operator 2026-10-14 round 3: one ROI display rule for every MODEL surface.
 *  ROI ≤ +100% → whole percent ("+67%"); ROI > +100% → payout multiple payout ÷ paid (`formatMultiple`: "×4.72", "×14.2", "×143");
 *  losses are always a percent ("−100%"). Half-up on the magnitude, true minus sign. */
export type RoiTone='pos'|'neg'|'flat';
export type RoiDisplay=Readonly<{text:string;tone:RoiTone}>;
const half=(numerator:bigint,denominator:bigint)=>(numerator*2n+denominator)/(denominator*2n);
const grouped=(value:bigint)=>value.toString().replace(/\B(?=(\d{3})+(?!\d))/g,',');
/** FP-060 step 5: the one multiple rule for every surface (ticket, NOW, position, ROI, P&L card) — numerator ÷ denominator,
 *  half-up on the magnitude: "×4.72" below 10×, "×14.2" below 100×, "×143" from 100×. A non-positive denominator or a
 *  negative numerator is "—" (never a fabricated ratio). */
export function formatMultiple(numerator:bigint,denominator:bigint):string {
 if(denominator<=0n||numerator<0n)return '—';
 const hundredths=half(numerator*100n,denominator);
 if(hundredths<1000n)return `×${hundredths/100n}.${(hundredths%100n).toString().padStart(2,'0')}`;
 const tenths=half(numerator*10n,denominator);
 if(tenths<1000n)return `×${tenths/10n}.${tenths%10n}`;
 return `×${grouped(half(numerator,denominator))}`;
}
/** The one ROI percent rule: whole percent, half-up on the magnitude, true minus, thousands separators; a tiny non-zero ROI
 *  keeps its sign as "<1%". `paid` ≤ 0 is "—". */
export function formatRoiPercent(profitMicro:bigint,paidMicro:bigint):string {
 if(paidMicro<=0n)return '—';
 if(profitMicro===0n)return '0%';
 const magnitude=profitMicro<0n?-profitMicro:profitMicro,percent=half(magnitude*100n,paidMicro),sign=profitMicro<0n?'−':'+';
 return percent===0n?`${sign}<1%`:`${sign}${grouped(percent)}%`;
}
export function roiDisplay(profitMicro:bigint,paidMicro:bigint):RoiDisplay {
 if(paidMicro<=0n)return {text:'—',tone:'flat'};
 if(profitMicro===0n)return {text:'0%',tone:'flat'};
 const magnitude=profitMicro<0n?-profitMicro:profitMicro;
 if(profitMicro<0n||magnitude<=paidMicro)return {text:formatRoiPercent(profitMicro,paidMicro),tone:profitMicro<0n?'neg':'pos'};
 return {text:formatMultiple(paidMicro+profitMicro,paidMicro),tone:'pos'};
}
/** Whole dollars and cents, half-up on the magnitude, thousands separators: 279300000 → "$279.30". */
export function usd(micro:bigint):string {
 const value=micro<0n?-micro:micro,cents=half(value,10_000n);
 return `$${(cents/100n).toLocaleString('en-US')}.${(cents%100n).toString().padStart(2,'0')}`;
}
/** Signed dollars: "+$279.30" / "−$25.00" / "$0.00". */
export function signedUsd(micro:bigint):string {return `${micro<0n?'−':micro>0n?'+':''}${usd(micro)}`;}
export type SettledSummaryInput=Readonly<{kind:'won'|'lost'|'void';amountMicro:bigint;grossMicro:bigint;profitMicro:bigint|null}>;
/** FP-060 step 6: the settled headline. "You won" only with a real gain: a winning outcome whose payout is at or below the
 *  entry (winnings + cashback ≤ gross, e.g. a hedge across outcomes) reads "Settled", never "You won −$X". */
export function settledHeadline(kind:'won'|'lost'|'void',profitMicro:bigint|null):'You won'|'You lost'|'Settled'|'Refunded' {
 return kind==='void'?'Refunded':kind==='lost'?'You lost':profitMicro!==null&&profitMicro>0n?'You won':'Settled';
}
/** Settled market row copy: "You won +$279.30 · ×4.72", "You lost −$25.00 · −100%", "Settled −$5.00 · −20%", "Refunded $25.00". */
export function settledSummary({kind,amountMicro,grossMicro,profitMicro}:SettledSummaryInput):string|null {
 if(kind==='void')return `Refunded ${usd(amountMicro)}`;
 if(profitMicro===null)return null;
 return `${settledHeadline(kind,profitMicro)} ${signedUsd(profitMicro)} · ${roiDisplay(profitMicro,grossMicro).text}`;
}
/** Tone of a settled summary produced by `settledSummary` (the summary map carries plain strings). */
export function summaryTone(text:string):RoiTone {return text.startsWith('You won')?'pos':text.startsWith('You lost')||text.startsWith('Settled −')?'neg':'flat';}
