const Q64=1n<<64n,MICRO=1_000_000n;
export const groupDigits=(value:string)=>value.replace(/\B(?=(\d{3})+(?!\d))/g,',');
export const scientific=(whole:string)=>`≈ ${whole.slice(0,1)}.${whole.slice(1,4)}e${whole.length-1}`;
export type PriceScale=Readonly<{lo:bigint;hi:bigint;ticks:readonly bigint[];microTicks:readonly bigint[];labels:readonly string[];exact:readonly string[]}>;
/** 3–4 round ticks (5 only when no 3–4 split exists) over stored prices; BigInt micro-USDC math, Q64 out. */
export function priceScale(prices:readonly bigint[]):PriceScale {
 const min=prices.reduce((low,price)=>price<low?price:low,prices[0]??Q64),max=prices.reduce((high,price)=>price>high?price:high,prices[0]??Q64);
 let lo=min*MICRO/Q64,hi=(max*MICRO+Q64-1n)/Q64;
 if(hi<=lo){const pad=lo/10n>10_000n?lo/10n:10_000n;lo=lo>pad?lo-pad:0n;hi=hi+pad;}
 else{const pad=(hi-lo)*6n/100n||1n;lo=lo>pad?lo-pad:0n;hi=hi+pad;}
 const count=(step:bigint)=>hi/step-(lo+step-1n)/step+1n;
 let best:bigint|null=null,five:bigint|null=null,two:bigint|null=null,last=1n;
 for(let power=1n;best===null&&power<=hi*10n+10n;power*=10n)for(const base of [10n,20n,25n,50n]){
  const step=base*power/10n;if(step===0n)continue;last=step;const n=count(step);
  if(best===null&&n>=3n&&n<=4n){best=step;break;}
  if(five===null&&n>=3n&&n<=5n)five=step;
  if(two===null&&n>=2n&&n<=4n)two=step;
 }
 const step=best??five??two??last,decimals=step%10_000n===0n?2:step%1_000n===0n?3:step%100n===0n?4:step%10n===0n?5:6;
 const ticks:bigint[]=[];for(let tick=(lo+step-1n)/step*step;tick<=hi&&ticks.length<6;tick+=step)ticks.push(tick);
 const label=(tick:bigint)=>{const whole=(tick/MICRO).toString();if(whole.length>9)return scientific(whole);return `${groupDigits(whole)}.${(tick%MICRO).toString().padStart(6,'0').slice(0,decimals)}`;};
 const exact=(tick:bigint)=>{const tail=(tick%MICRO).toString().padStart(6,'0').replace(/0+$/,'');return groupDigits((tick/MICRO).toString())+(tail?'.'+tail:'');};
 return {lo:lo*Q64/MICRO,hi:hi*Q64/MICRO,ticks:ticks.map(tick=>tick*Q64/MICRO),microTicks:ticks,labels:ticks.map(label),exact:ticks.map(exact)};
}
