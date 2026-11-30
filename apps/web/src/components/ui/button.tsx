import {Slot} from 'radix-ui';
import {Children,cloneElement,isValidElement,type ComponentProps,type KeyboardEvent,type ReactNode,type SyntheticEvent} from 'react';
type ButtonBase=ComponentProps<'button'>&{asChild?:boolean;loading?:boolean};
export type ButtonProps=ButtonBase&({variant:'icon';'aria-label':string}|{variant?:'primary'|'secondary'|'ghost'|'quiet'|'danger'});
// Press, release and activation families refused while disabled/loading (bubble + capture).
const ACTIVATION=['Click','DoubleClick','AuxClick','ContextMenu','KeyDown','KeyUp','KeyPress','PointerDown','PointerUp','PointerCancel','MouseDown','MouseUp','TouchStart','TouchEnd','TouchCancel','Submit'] as const;
// Informational handlers (tooltip hover/focus) stay live on a blocked control; every other supplied handler is replaced.
const PASSIVE=/^on(Focus|Blur|(Pointer|Mouse)(Enter|Leave|Move|Over|Out))(Capture)?$/;
const ACTIVATION_KEYS=new Set(['Enter',' ','Spacebar']);
// React registers these as passive listeners: preventDefault there is ignored and warns.
const PASSIVE_LISTENERS=new Set(['touchstart','touchmove','wheel']);
function refuse(event:SyntheticEvent) {
  // Non-DOM callbacks (e.g. onOpenChange) are simply not invoked while blocked.
  if(typeof event!=='object'||event===null||typeof event.type!=='string')return;
  // Tab/Escape keep working so a control that turns loading while focused never traps focus.
  if(event.type.startsWith('key')&&!ACTIVATION_KEYS.has((event as KeyboardEvent).key))return;
  if(!PASSIVE_LISTENERS.has(event.type))event.preventDefault();
  event.stopPropagation();
}
function blockedHandlers(supplied:Readonly<Record<string,unknown>>):Record<string,typeof refuse> {
  const guard:Record<string,typeof refuse>={};
  for(const name of ACTIVATION){guard[`on${name}`]=refuse;guard[`on${name}Capture`]=refuse;}
  for(const [key,value] of Object.entries(supplied))if(/^on[A-Z]/.test(key)&&typeof value==='function'&&!PASSIVE.test(key))guard[key]=refuse;
  return guard;
}
export function Button({variant='secondary',asChild=false,loading=false,className='',type='button',disabled,onClick,onClickCapture,tabIndex,children,...props}:ButtonProps) {
  const Component=asChild?Slot.Root:'button',blocked=disabled||loading;
  const content=<span className="ui-button-label">{children}</span>;
  // Radix Slot composes child handlers before parent ones: while blocked, both the
  // supplied child's and the parent's handlers are replaced before the merge.
  // Active children retain their handlers/ref; the wrapper only counter-skews text.
  const child=asChild?Children.only(children):null;
  const slotted=asChild&&isValidElement<ComponentProps<'button'>&{children?:ReactNode}>(child)?child:null;
  const rendered=slotted?cloneElement(slotted,blocked?{...blockedHandlers(slotted.props as Record<string,unknown>),'aria-disabled':true,'aria-busy':loading||props['aria-busy']||slotted.props['aria-busy'],tabIndex:-1}:undefined,<span className="ui-button-label">{slotted.props.children}</span>):content;
  const parentGuard=blocked?blockedHandlers({...props,onClick,onClickCapture}):{};
  return <Component {...props} type={asChild?undefined:type} disabled={blocked} aria-disabled={blocked||props['aria-disabled']||undefined} aria-busy={loading||props['aria-busy']} tabIndex={asChild&&blocked?-1:tabIndex} className={`ui-button ui-button--${variant} ${className}`} onClickCapture={onClickCapture} onClick={onClick} {...parentGuard}>{rendered}</Component>;
}
