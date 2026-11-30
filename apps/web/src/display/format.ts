const MICRO=1_000_000n;
const Q64=1n<<64n;
const U64_MAX=(1n<<64n)-1n;
const U128_MAX=(1n<<128n)-1n;
const UNKNOWN='Unknown';
function grouped(value:bigint):string { return value.toString().replace(/\B(?=(\d{3})+(?!\d))/g,','); }
function decimal(value:bigint,scale:bigint,digits:number,trim=true):string {
  const fraction=(value%scale).toString().padStart(digits,'0');
  const tail=trim?fraction.replace(/0+$/,''):fraction;
  return grouped(value/scale)+(tail?'.'+tail:'');
}
/** Exact display of a debit: integer micro USDC never crosses Number. */
export function formatUsd(micro:bigint|null):string {
  if(micro===null) return UNKNOWN;
  return (micro<0n?'-$':'$')+decimal(micro<0n?-micro:micro,MICRO,6);
}
/** Exact table display: same digits as formatUsd (never rounded), padded to at least 2 decimals; true minus; optional explicit plus. */
export function formatUsdExact2(micro:bigint|null,signed=false):string {
  if(micro===null) return UNKNOWN;
  const absolute=micro<0n?-micro:micro,[whole,fraction='']=decimal(absolute,MICRO,6).split('.');
  return (micro<0n?'\u2212':signed&&micro>0n?'+':'')+'$'+whole+'.'+fraction.padEnd(2,'0');
}
/** Rounded estimates are explicitly approximate, never reused for debits. */
export function formatUsdEstimate(micro:bigint|null):string {
  if(micro===null) return UNKNOWN;
  const cents=((micro<0n?-micro:micro)+5_000n)/10_000n;
  return '≈ '+(micro<0n?'-$':'$')+decimal(cents,100n,2,false);
}
/** Truncate a Q64 display at the requested precision. 64 preserves it exactly. */
export function formatSharesQ64(q64:bigint|null,digits=2):string {
  if(q64===null) return UNKNOWN;
  if(q64<0n||q64>U128_MAX) throw new RangeError('Share bounds');
  if(!Number.isInteger(digits)||digits<0||digits>64) throw new RangeError('Share precision');
  const scale=10n**BigInt(digits);
  return decimal(q64*scale/Q64,scale,digits);
}
export const formatShares=formatSharesQ64;
export function shortAddress(address:string):string {return address.length<=12?address:address.slice(0,4)+'…'+address.slice(-4);}
/** Labels never replace the canonical wallet used by routes, keys or copying. */
export function walletLabel(address:string,nickname:string|null=null,peers:readonly string[]=[]):string {
 const name=nickname?.trim();
 if(name&&new TextEncoder().encode(name).length<=64&&!/[\u0000-\u001f\u007f-\u009f]/.test(name))return name;
 let length=6;
 while(length<address.length&&peers.some(peer=>peer!==address&&peer.slice(-length)===address.slice(-length)))length+=2;
 return length>=address.length?address:'…'+address.slice(-length);
}
export type ExactRatio=Readonly<{numerator:string;denominator:string}>;
export type ChangeDisplay=Readonly<{text:string;sign:'positive'|'negative'|'neutral'|'unavailable';exact:string|null}>;
export function formatChange(value:ExactRatio|null):ChangeDisplay {
 if(value===null)return {text:'Unavailable',sign:'unavailable',exact:null};
 const numerator=BigInt(value.numerator),denominator=BigInt(value.denominator);
 if(denominator<=0n)return {text:'Unavailable',sign:'unavailable',exact:null};
 const sign=numerator>0n?'positive':numerator<0n?'negative':'neutral',absolute=numerator<0n?-numerator:numerator;
 const text=absolute!==0n&&absolute*1000n<denominator?`${sign==='positive'?'Gain':'Loss'} <0.1%`:roiPercent(numerator,denominator);
 return {text,sign,exact:`${value.numerator}/${value.denominator}`};
}
export function formatRatio(value:ExactRatio|null):string {
 if(value===null)return 'Unavailable';const numerator=BigInt(value.numerator),denominator=BigInt(value.denominator);
 if(numerator<0n||denominator<=0n)return 'Unavailable';
 const tenths=numerator*10n/denominator;
 return `${decimal(tenths,10n,1)}× (${value.numerator}/${value.denominator})`;
}
/** Stored curve price, never a probability or a buy quote. USDC per share = USDC per 1K tokens (FP-060 step 5 unit). */
export function formatPriceQ64(value:bigint|null,digits=6):string {
 return value===null?'Unavailable':`${formatSharesQ64(value,digits)} USDC / 1K tokens`;
}
/** Profit / invested amount, in tenths of a percent; no floating point ratio. */
export function roiPercent(num:bigint|null,den:bigint|null):string {
  if(num===null||den===null||den<=0n) return UNKNOWN;
  const tenths=(num<0n?-num:num)*1_000n/den;
  return (num<0n?'−':num>0n?'+':'')+decimal(tenths,10n,1)+'%';
}
export type MatchPeriod='first_half'|'second_half'|1|2|null;
/** Clock is absolute elapsed match milliseconds, including in the second half. */
export function minuteLabel(clockStr:string|null,period:MatchPeriod):string {
  if(clockStr===null||! /^(0|[1-9]\d{0,19})$/.test(clockStr)||period===null) return UNKNOWN;
  const clock=BigInt(clockStr);
  if(clock>U64_MAX) return UNKNOWN;
  if(period!==1&&period!==2&&period!=='first_half'&&period!=='second_half') return UNKNOWN;
  const end=period===2||period==='second_half'?90n:45n,minute=clock/60_000n;
  return (minute>end?end+'+'+(minute-end):minute.toString())+'′';
}
