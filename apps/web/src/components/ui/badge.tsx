import type {ComponentProps} from 'react';
type Status='live'|'paused'|'closed'|'resolved'|'void'|'pending';
export type BadgeProps=ComponentProps<'span'>&{variant?:'neutral'|'profit'|'loss'|'accent'|Status;status?:Status};
export function Badge({variant='neutral',status,className='',children,...props}:BadgeProps) {
 const role=status??variant,word=status??(['live','closed','resolved','void','pending'].includes(role)?role:undefined);
 return <span {...props} className={`ui-badge ui-badge--${role} ${className}`}>
  {role==='live'&&<span className="ui-live-dot" aria-hidden="true"/>}
  {role==='profit'?<span aria-hidden="true">+ </span>:role==='loss'?<span aria-hidden="true">− </span>:null}
  {word?<><span>{word.toUpperCase()}</span>{children&&<span>{children}</span>}</>:children??(role==='paused'?'PAUSED':null)}
 </span>;
}
