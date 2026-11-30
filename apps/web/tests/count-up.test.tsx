import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,render,screen} from '@testing-library/react';
import {readFileSync,readdirSync} from 'node:fs';
import {resolve} from 'node:path';
import {CountUp} from '../src/components/ui/count-up';
let reduced=false,notify:()=>void,frames:Map<number,FrameRequestCallback>,next:number;
beforeEach(()=>{
 frames=new Map();next=0;reduced=false;notify=()=>{};
 vi.stubGlobal('requestAnimationFrame',(callback:FrameRequestCallback)=>{frames.set(++next,callback);return next;});
 vi.stubGlobal('cancelAnimationFrame',(id:number)=>frames.delete(id));
 vi.stubGlobal('matchMedia',()=>({get matches(){return reduced;},addEventListener:(_name:string,cb:()=>void)=>{notify=cb;},removeEventListener:vi.fn()}));
 vi.spyOn(window,'getComputedStyle').mockReturnValue({getPropertyValue:()=> '600ms'} as unknown as CSSStyleDeclaration);
});
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});
function frame(time:number){act(()=>{const callbacks=[...frames.values()];frames.clear();for(const callback of callbacks)callback(time);});}
test('exact final value is accessible immediately while decorative digits count',()=>{
 const {container}=render(<CountUp value={123.45} format={value=>value.toFixed(2)}/>);
 expect(screen.getByText('123.45').className).toBe('ui-visually-hidden');expect(container.querySelector('[aria-hidden]')?.textContent).toBe('0.00');
 frame(0);frame(300);expect(container.querySelector('[aria-hidden]')?.textContent).not.toBe('123.45');
 frame(600);expect(container.querySelector('[aria-hidden]')?.textContent).toBe('123.45');expect(frames.size).toBe(0);
});
test('exact decimal strings are never coerced or animated',()=>{
 const exact='9007199254740993.123456789 USDC';const {container}=render(<CountUp value={exact}/>);
 expect(container.querySelector('[aria-hidden]')?.textContent).toBe(exact);expect(frames.size).toBe(0);
});
test('reduced motion and preference changes show the final value immediately',()=>{
 reduced=true;const {container,unmount}=render(<CountUp value={20}/>);expect(container.querySelector('[aria-hidden]')?.textContent).toBe('20');expect(frames.size).toBe(0);
 unmount();reduced=false;const other=render(<CountUp value={20}/>);frame(0);frame(200);act(()=>{reduced=true;notify();});expect(other.container.querySelector('[aria-hidden]')?.textContent).toBe('20');expect(frames.size).toBe(0);
});
test('updates and unmount cancel the initial animation without replaying',()=>{
 const {container,rerender,unmount}=render(<CountUp value={20}/>);frame(0);frame(200);rerender(<CountUp value={25}/>);expect(container.querySelector('[aria-hidden]')?.textContent).toBe('25');rerender(<CountUp value="Exact updated value"/>);expect(container.querySelector('[aria-hidden]')?.textContent).toBe('Exact updated value');expect(frames.size).toBe(0);unmount();expect(frames.size).toBe(0);
});
test('unsafe numbers and runtime money misuse never start a counter',()=>{
 const {container,rerender}=render(<CountUp value={Infinity}/>);expect(container.textContent).toContain('Unavailable');expect(frames.size).toBe(0);
 rerender(<CountUp value={NaN}/>);expect(container.textContent).toContain('Unavailable');
 cleanup();render(<CountUp value={20} {...{money:true} as unknown as {money?:never}}/>);expect(frames.size).toBe(0);
});
test('ticket, quote, payout, receipt and balance owners never import CountUp',()=>{
 const root=resolve(import.meta.dirname,'../src');
 const walk=(dir:string):string[]=>readdirSync(dir,{withFileTypes:true}).flatMap(entry=>entry.isDirectory()?walk(resolve(dir,entry.name)):[resolve(dir,entry.name)]);
 for(const file of walk(root).filter(path=>/(?:purchases|claims|wallet|flows|battle)\/|(?:ticket|quote|payout|receipt|balance)[^/]*\.tsx?$/.test(path)))expect(readFileSync(file,'utf8'),file).not.toMatch(/(?:import|export)[^;]*count-up|<CountUp\b/);
});
