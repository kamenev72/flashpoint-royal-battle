import {Profiler} from 'react';
import {act,cleanup,render} from '@testing-library/react';
import {afterEach,expect,test,vi} from 'vitest';
import {ChartReplayMotion,traceAt,type ReplayTrace} from '../src/markets/chart-replay-motion';
afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks();});
function frames(){let id=0;const callbacks=new Map<number,FrameRequestCallback>();vi.stubGlobal('requestAnimationFrame',(fn:FrameRequestCallback)=>{callbacks.set(++id,fn);return id;});vi.stubGlobal('cancelAnimationFrame',(n:number)=>callbacks.delete(n));return {pending:()=>callbacks.size,tick:(at:number)=>act(()=>{const batch=[...callbacks.values()];callbacks.clear();batch.forEach(fn=>fn(at));})};}
const traces:readonly ReplayTrace[]=[{id:0,points:[[0,50],[100,80],[200,20]],step:false}],version={};
function plot(second:number,x:number,duration=500,identity='market'){return <svg><ChartReplayMotion identity={identity} second={second} x={x} left={0} top={0} height={100} duration={duration} traces={traces} clipId="clip" version={version}><g data-replay-head="0"/><line className="market-chart-playhead" x1={x} x2={x}/></ChartReplayMotion></svg>;}
const edge=()=>Number(document.querySelector('.market-chart-playhead')!.getAttribute('x1'));
test('playback paints many distinct positions between model commits without React work',()=>{
 const raf=frames();let commits=0;const ui=render(<Profiler id="chart" onRender={()=>commits++}>{plot(60,100)}</Profiler>);ui.rerender(<Profiler id="chart" onRender={()=>commits++}>{plot(120,200)}</Profiler>);const count=commits;expect(edge()).toBe(100);const seen=new Set<number>();for(let t=0;t<=500;t+=16){raf.tick(t);seen.add(edge());expect(edge()).toBeLessThanOrEqual(200);}expect(seen.size).toBeGreaterThan(25);expect(commits).toBe(count);raf.tick(512);expect(edge()).toBe(200);expect(raf.pending()).toBe(0);
});
test('pause, backwards seek, market change and hidden tab snap/cancel the paint loop',()=>{
 const raf=frames(),ui=render(plot(60,100));ui.rerender(plot(120,200));raf.tick(0);raf.tick(100);expect(edge()).toBeGreaterThan(100);ui.rerender(plot(120,200,0));expect(edge()).toBe(200);expect(raf.pending()).toBe(0);ui.rerender(plot(60,100));expect(edge()).toBe(100);ui.rerender(plot(120,200,500,'other'));expect(edge()).toBe(200);expect(raf.pending()).toBe(0);ui.rerender(plot(180,250,500,'other'));expect(raf.pending()).toBe(1);vi.spyOn(document,'visibilityState','get').mockReturnValue('hidden');act(()=>document.dispatchEvent(new Event('visibilitychange')));expect(edge()).toBe(250);expect(raf.pending()).toBe(0);ui.unmount();
});
test('reduced motion has no animation frames',()=>{
 const raf=frames();vi.stubGlobal('matchMedia',()=>({matches:true,addEventListener:vi.fn(),removeEventListener:vi.fn()}));const ui=render(plot(60,100));ui.rerender(plot(120,200));expect(edge()).toBe(200);expect(raf.pending()).toBe(0);
});
test('head sampling preserves ties, monotone bounds, step prices and a constant known tail',()=>{
 expect(traceAt([],10)).toBeNull();expect(traceAt([[20,5]],10)).toBeNull();expect(traceAt([[20,5]],100)).toEqual([100,5]);expect(traceAt([[0,1],[0,2],[10,3]],0)).toEqual([0,2]);expect(traceAt([[0,10],[10,20]],5,true)).toEqual([5,10]);for(let x=0;x<=200;x++)expect(traceAt(traces[0]!.points,x)![1]).toBeGreaterThanOrEqual(20);expect(traceAt(traces[0]!.points,250)).toEqual([250,20]);
});
