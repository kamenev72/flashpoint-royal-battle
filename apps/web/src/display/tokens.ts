/** Operator 2026-10-14 round 4: the MODEL UI shows TOKENS, never "shares". One curve share = 1,000 tokens (display unit
 *  only; engine math stays in Q64 shares). Exact BigInt math, half-up on the magnitude:
 *  ≥ 100 → whole tokens with thousands separators ("15,650"); below 100 → 2 decimals ("6.09"); a tiny positive → "<0.01". */
export const TOKENS_PER_SHARE=1000n;
const Q64=1n<<64n;
const half=(numerator:bigint,denominator:bigint)=>(numerator*2n+denominator)/(denominator*2n);
const grouped=(value:bigint)=>value.toString().replace(/\B(?=(\d{3})+(?!\d))/g,',');
/** Formats a non-negative ratio numerator ÷ denominator by the token rule. */
function tokenRatio(numerator:bigint,denominator:bigint):string {
 if(denominator<=0n||numerator<0n)return '—';
 const hundredths=half(numerator*100n,denominator);
 if(hundredths>=10_000n)return grouped(half(numerator,denominator));
 if(hundredths===0n&&numerator>0n)return '<0.01';
 return `${hundredths/100n}.${(hundredths%100n).toString().padStart(2,'0')}`;
}
/** Q64 curve shares → displayed tokens: 6.09 shares → "6,090". */
export function formatTokensQ64(sharesQ64:bigint):string {return tokenRatio(sharesQ64*TOKENS_PER_SHARE,Q64);}
/** FP-060 step 6: a GUARANTEE (minimum tokens) is never rounded up. Same tiers as `formatTokensQ64` (≥ 100 → whole
 *  tokens, below → 2 decimals) but truncated toward zero, so the shown minimum is never above the on-chain `min_shares`. */
export function formatTokensFloorQ64(sharesQ64:bigint):string {
 if(sharesQ64<0n)return '—';
 const hundredths=sharesQ64*TOKENS_PER_SHARE*100n/Q64;
 if(hundredths>=10_000n)return grouped(hundredths/100n);
 return `${hundredths/100n}.${(hundredths%100n).toString().padStart(2,'0')}`;
}
/** Tokens bought per $1 paid = tokens ÷ paid USDC. */
export function tokensPerDollar(grossMicro:bigint,sharesQ64:bigint):string {
 if(grossMicro<=0n)return '—';
 return tokenRatio(sharesQ64*TOKENS_PER_SHARE*1_000_000n,Q64*grossMicro);
}
/** "38′ (before)" → "38′": the MODEL position card and the P&L card show the bare minute. */
export const bareMinute=(label:string)=>label.replace(/\s*\(before\)\s*$/,'');
/** FP-060 step 5: real-route tables keep exact-to-the-digit token text. Q64 curve shares → tokens truncated to `digits`
 *  decimals (trailing zeros dropped, like `formatSharesQ64`) with thousands separators (6 share decimals = 3 token
 *  decimals): 2 shares → "2,000"; a tiny positive is "<0.001" at 3 digits. */
export function formatTokensFixedQ64(sharesQ64:bigint,digits=3):string {
 if(sharesQ64<0n)return '—';
 const scale=10n**BigInt(digits),value=sharesQ64*TOKENS_PER_SHARE*scale/Q64;
 if(value===0n&&sharesQ64>0n)return `<${digits?'0.'+'0'.repeat(digits-1)+'1':'1'}`;
 const tail=digits?(value%scale).toString().padStart(digits,'0').replace(/0+$/,''):'';
 return grouped(value/scale)+(tail?'.'+tail:'');
}
/** Exact token count (the finite decimal of shares × 1,000 ÷ 2^64), never rounded: for titles and exact details. */
export function formatTokensExactQ64(sharesQ64:bigint):string {
 if(sharesQ64<0n)return '—';
 const value=sharesQ64*TOKENS_PER_SHARE,fraction=((value%Q64)*5n**64n).toString().padStart(64,'0').replace(/0+$/,'');
 return grouped(value/Q64)+(fraction?'.'+fraction:'');
}
