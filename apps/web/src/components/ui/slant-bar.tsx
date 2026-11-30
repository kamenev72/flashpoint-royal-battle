import type {CSSProperties} from 'react';
export type SlantSegment=Readonly<{id:string;label:string;fraction:number;displayValue:string;role:'platform'|'creator'|'cashback'|'reference'|'ours'}>;
/** Fractions are display geometry, never an amount or fee calculation. */
export function SlantBar({segments,label}:{segments:readonly SlantSegment[];label:string}) {
 const valid=segments.length>0&&segments.every(s=>Number.isFinite(s.fraction)&&s.fraction>=0&&s.fraction<=1)&&segments.reduce((v,s)=>v+s.fraction,0)<=1+Number.EPSILON*8&&new Set(segments.map(s=>s.id)).size===segments.length;
 if(!valid)return <p className="data-state" role="status">Bar unavailable</p>;
 return <figure className="ui-slant-bar"><div className="ui-slant-track" aria-hidden="true">{segments.map(s=><span key={s.id} data-viz-role={s.role} style={{'--slant-share':`${s.fraction*100}%`} as CSSProperties}/>)}</div><figcaption><span className="ds-label">{label}</span>{segments.map(s=><span key={s.id}>{s.label} <strong>{s.displayValue}</strong></span>)}</figcaption></figure>;
}
