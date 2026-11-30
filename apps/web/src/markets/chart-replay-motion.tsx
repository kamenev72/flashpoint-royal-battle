import {useLayoutEffect,useRef,type ReactNode} from 'react';
export type ReplayTrace=Readonly<{id:number;points:readonly (readonly [number,number])[];step:boolean}>;
/** Sample only the admitted curve; cubic x control points are evenly spaced. */
export function traceAt(points:ReplayTrace['points'],x:number,step=false):readonly [number,number]|null {
 if(!points.length||x<points[0]![0])return null;
 let lo=0,hi=points.length;while(lo<hi){const mid=(lo+hi)>>>1;if(points[mid]![0]<=x)lo=mid+1;else hi=mid;}
 const k=lo-1,a=points[k]!,b=points[k+1];if(!b||step)return [x,a[1]];
 const h=b[0]-a[0];if(h<=0)return [x,b[1]];
 const slope=(i:number)=>{const p=points[i],q=points[i+1];return p&&q&&q[0]>p[0]?(q[1]-p[1])/(q[0]-p[0]):NaN;};
 const tangent=(i:number)=>{const before=slope(i-1),after=slope(i);if(i===0)return Number.isFinite(after)?after:0;if(i===points.length-1)return Number.isFinite(before)?before:0;return !Number.isFinite(before)||!Number.isFinite(after)||before*after<=0?0:2/(1/before+1/after);};
 const t=Math.max(0,Math.min(1,(x-a[0])/h));if(points.length===2)return [x,a[1]+(b[1]-a[1])*t];
 const s=1-t;return [x,s*s*s*a[1]+3*s*s*t*(a[1]+tangent(k)*h/3)+3*s*t*t*(b[1]-tangent(k+1)*h/3)+t*t*t*b[1]];
}
/** One short paint loop, without store emissions, model commits or React renders per frame. */
export function ChartReplayMotion({identity,second,x,left,top,height,duration=0,traces,clipId,version,children}:{identity:string;second:number;x:number;left:number;top:number;height:number;duration?:number;traces:readonly ReplayTrace[];clipId:string;version:unknown;children:ReactNode}) {
 const node=useRef<SVGGElement>(null),previous=useRef<{identity:string;second:number;x:number;left:number}|null>(null);
 useLayoutEffect(()=>{
  const root=node.current;if(!root)return;const clip=root.querySelector('clipPath rect')!,cursor=root.querySelector('.market-chart-playhead'),label=root.ownerSVGElement?.querySelector('.market-chart-axis.is-playhead');
  const heads=traces.map(trace=>({trace,node:root.querySelector<SVGGElement>(`[data-replay-head="${trace.id}"]`)}));
  const old=previous.current;previous.current={identity,second,x,left};
  let frame:number|null=null,done=false;
  const paint=(edge:number)=>{previous.current!.x=edge;clip.setAttribute('width',String(Math.max(0,edge-left)));cursor?.setAttribute('x1',String(edge));cursor?.setAttribute('x2',String(edge));label?.setAttribute('x',String(edge));for(const head of heads){if(!head.node)continue;const at=traceAt(head.trace.points,edge,head.trace.step);head.node.style.visibility=at?'':'hidden';if(at)head.node.setAttribute('transform',`translate(${at[0]} ${at[1]})`);}};
  const reduced=typeof matchMedia==='function'?matchMedia('(prefers-reduced-motion: reduce)'):null;
  const animate=duration>0&&!reduced?.matches&&document.visibilityState!=='hidden'&&old?.identity===identity&&old.left===left&&second>old.second&&second-old.second<=60&&x>old.x;
  const finish=()=>{if(frame!==null)cancelAnimationFrame(frame);frame=null;done=true;paint(x);};
  if(animate){let start:number|undefined;paint(old.x);const tick=(now:number)=>{if(done)return;start??=now;const t=Math.min(1,(now-start)/duration);paint(old.x+(x-old.x)*t);if(t<1)frame=requestAnimationFrame(tick);else finish();};frame=requestAnimationFrame(tick);}else paint(x);
  const hidden=()=>{if(document.visibilityState==='hidden')finish();};document.addEventListener('visibilitychange',hidden);reduced?.addEventListener('change',finish);
  return ()=>{done=true;if(frame!==null)cancelAnimationFrame(frame);document.removeEventListener('visibilitychange',hidden);reduced?.removeEventListener('change',finish);};
 },[identity,second,x,left,duration,version]);
 return <g ref={node}><defs><clipPath id={clipId}><rect x={left} y={top-8} width={Math.max(0,x-left)} height={height+16}/></clipPath></defs>{children}</g>;
}
