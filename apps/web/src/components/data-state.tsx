import type {ReactNode} from 'react';
export type DataStateProps=Readonly<{kind:'unknown'|'stale'|'loading'|'error'|'empty';children:ReactNode}>;
const labels={unknown:'UNAVAILABLE',stale:'STALE',loading:'LOADING',error:'ERROR',empty:'EMPTY'} as const;
export function DataState({kind,children}:DataStateProps) {
 return <p className={`data-state data-state--${kind}`} role={kind==='error'?'alert':'status'}><span className="data-state-label">{labels[kind]} · </span><span>{children}</span></p>;
}
