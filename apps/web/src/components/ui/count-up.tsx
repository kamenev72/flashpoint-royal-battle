import {useEffect,useRef,useState} from 'react';
export type CountUpProps=Readonly<{value:number|string;format?:(value:number)=>string;className?:string;money?:never}>;
/** Decorative result hero only. Exact owner text is accessible from the first render.
 * Strings are never parsed into floating point; financial controls must not import this.
 */
export function CountUp({value,format,className='',money}:CountUpProps) {
 const node=useRef<HTMLSpanElement>(null),started=useRef(false);
 const [animated,setAnimated]=useState<{owner:number;current:number}|null>(null);
 const valid=typeof value==='string'?value.trim().length>0:Number.isFinite(value)&&Math.abs(value)<=Number.MAX_SAFE_INTEGER;
 const exact=valid?(typeof value==='number'&&format?format(value):String(value)):'Unavailable';
 useEffect(()=>{
  if(started.current){setAnimated(null);return;}started.current=true;
  if(typeof value!=='number'||!Number.isFinite(value)||Math.abs(value)>Number.MAX_SAFE_INTEGER||money!==undefined||document.hidden)return;
  const motion=window.matchMedia?.('(prefers-reduced-motion: reduce)');
  const durationValue=node.current?getComputedStyle(node.current).getPropertyValue('--ds-dur-count').trim():'';
  const duration=durationValue.endsWith('ms')?parseFloat(durationValue):durationValue.endsWith('s')?parseFloat(durationValue)*1000:0;
  if(motion?.matches||!Number.isFinite(duration)||duration<=0)return;
  let frame=0,start:number|undefined,cancelled=false;
  const finish=()=>{cancelled=true;cancelAnimationFrame(frame);setAnimated(null);};
  const preference=()=>{if(motion?.matches)finish();};
  const visibility=()=>{if(document.hidden)finish();};
  const tick=(now:number)=>{
   if(cancelled)return;start??=now;
   const u=Math.min(1,Math.max(0,(now-start)/duration));
   if(u>=1){finish();return;}
   setAnimated({owner:value,current:value*(1-(1-u)**3)});frame=requestAnimationFrame(tick);
  };
  setAnimated({owner:value,current:0});frame=requestAnimationFrame(tick);
  motion?.addEventListener('change',preference);document.addEventListener('visibilitychange',visibility);
  return()=>{cancelled=true;cancelAnimationFrame(frame);motion?.removeEventListener('change',preference);document.removeEventListener('visibilitychange',visibility);};
 },[value,money]);
 const visual=animated===null||typeof value==='string'||animated.owner!==value||!valid?exact:format?format(animated.current):String(Math.round(animated.current*100)/100);
 return <span ref={node} className={`ui-count-up ${className}`}><span className="ui-visually-hidden">{exact}</span><span aria-hidden="true">{visual}</span></span>;
}
