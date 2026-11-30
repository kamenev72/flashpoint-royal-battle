import React from 'react';
import {render,screen,cleanup,within} from '@testing-library/react';
import {afterEach,test,expect} from 'vitest';
import {getMarketCodec,getMarketSize,MARKET_DISCRIMINATOR,type Market} from '@flashpoint/client';
import {marketEconomics} from '../src/markets/market-economics';
import {PoolSummary} from '../src/markets/pool-summary';
afterEach(cleanup);
function market(reserves:bigint[],reserveR=reserves.reduce((a,b)=>a+b,0n)):Market {
 const bytes=new Uint8Array(getMarketSize());bytes.set(MARKET_DISCRIMINATOR);
 const m=getMarketCodec().decode(bytes);
 return {...m,k:reserves.length,reserveR,totalGross:18446744073709551615n,buyCount:18446744073709551615n,outcomes:Array.from({length:8},(_,i)=>({r:reserves[i]??99n,s:BigInt(i+1),p:BigInt(i+2)}))};
}
// FP-029 display-only #41 retires percentage bars; keep exact stake order and units.
function expectStakeAmounts(amounts:readonly string[]) {
 const pool=screen.getByRole('region',{name:'Pool summary'});
 expect(within(pool).getByText('Stakes by outcome · USDC')).toBeTruthy();
 expect(Array.from(pool.querySelectorAll('.pool-outcome'),row=>row.textContent)).toEqual(amounts.map((amount,index)=>`Outcome ${index+1}${amount}`));
 expect(within(pool).queryByRole('progressbar')).toBeNull();
 expect(within(pool).queryByText('Share of pool')).toBeNull();
 expect(pool.textContent).not.toMatch(/%/);
}
test('absent economics renders nothing rather than zero',()=>{
 const {container,rerender}=render(React.createElement(PoolSummary,{}));expect(container.textContent).toBe('');
 rerender(React.createElement(PoolSummary,{economics:null}));expect(container.textContent).toBe('');expect(screen.queryByText(/\$0/)).toBeNull();
});
test('zero reserve explicitly has no buys yet',()=>{
 render(React.createElement(PoolSummary,{economics:marketEconomics(market([0n,0n]))}));
 expect(screen.getByText('No buys yet')).toBeTruthy();expect(screen.queryByRole('progressbar')).toBeNull();
});
test('equal stake amounts retain outcome order without probability bars',()=>{
 const e=marketEconomics(market([1n,1n,1n]));
 expect(e.outcomes.map(({r})=>r)).toEqual([1n,1n,1n]);
 expect(e.outcomes.reduce((sum,{r})=>sum+r,0n)).toBe(e.reserveR);
 render(React.createElement(PoolSummary,{economics:e}));
 expect(screen.getByText('Pool $0.000003')).toBeTruthy();
 expectStakeAmounts(['$0.000001','$0.000001','$0.000001']);
});
test('unequal stake amounts remain exact in outcome order',()=>{
 const e=marketEconomics(market([1n,2n,3n]));
 expect(e.outcomes.map(({r})=>r)).toEqual([1n,2n,3n]);
 expect(e.outcomes.reduce((sum,{r})=>sum+r,0n)).toBe(e.reserveR);
 render(React.createElement(PoolSummary,{economics:e}));
 expect(screen.getByText('Pool $0.000006')).toBeTruthy();
 expectStakeAmounts(['$0.000001','$0.000002','$0.000003']);
});
test('u64 values remain exact through snapshots and display',()=>{
 const max=18446744073709551615n,e=marketEconomics(market([max-1n,1n]));
 expect(e.reserveR).toBe(max);expect(e.totalGross).toBe(max);expect(e.buyCount).toBe(max);
 render(React.createElement(PoolSummary,{economics:e}));
 expect(screen.getByText('Pool $18,446,744,073,709.551615')).toBeTruthy();expect(screen.getByText('18446744073709551615 buys')).toBeTruthy();
 expect(e.outcomes.map(({r})=>r)).toEqual([max-1n,1n]);
 expect(e.outcomes.reduce((sum,{r})=>sum+r,0n)).toBe(max);
 expectStakeAmounts(['$18,446,744,073,709.551614','$0.000001']);
});
test('active outcomes are detached frozen snapshots without mutating decoded source',()=>{
 const serialize=(value:Market)=>JSON.stringify(value,(_key,item)=>typeof item==='bigint'?item.toString():item);
 const m=market([2n,3n]),before=serialize(m),e=marketEconomics(m);
 expect(serialize(m)).toBe(before);expect(e.outcomes).toEqual([{r:2n,s:1n,p:2n},{r:3n,s:2n,p:3n}]);
 expect(Object.isFrozen(e)).toBe(true);expect(Object.isFrozen(e.outcomes)).toBe(true);expect(e.outcomes.every(Object.isFrozen)).toBe(true);
 m.outcomes[0]!.r=999n;m.reserveR=999n;expect(e.reserveR).toBe(5n);expect(e.outcomes[0]!.r).toBe(2n);
});
