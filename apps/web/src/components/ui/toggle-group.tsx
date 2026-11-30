import {createContext,useContext,type ComponentProps} from 'react';
import {RadioGroup,ToggleGroup as Primitive} from 'radix-ui';
import type {OutcomeRole} from '../../markets/market-model';
const Mode=createContext<'single'|'multiple'>('single');
type MultipleProps=Extract<ComponentProps<typeof Primitive.Root>,{type:'multiple'}>;
export type ToggleGroupProps=({type:'single'}&ComponentProps<typeof RadioGroup.Root>)|MultipleProps;
/** Single choice retains the radio primitive's roving focus and selection owner. */
export function ToggleGroup({type,className='',...props}:ToggleGroupProps) {
  return <Mode value={type}>{type==='single'?<RadioGroup.Root orientation="horizontal" {...props as ComponentProps<typeof RadioGroup.Root>} className={`ui-toggle-group ${className}`}/>:<Primitive.Root {...props as Omit<MultipleProps,'type'>} type="multiple" className={`ui-toggle-group ${className}`}/>}</Mode>;
}
type ItemProps=ComponentProps<typeof RadioGroup.Item>&{'data-outcome-role'?:OutcomeRole};
const markers:Record<OutcomeRole,string>={yes:'●',no:'■',a:'●',b:'■',c:'▲',d:'◆'};
export function ToggleGroupItem({className='',children,...props}:ItemProps) {
  const role=props['data-outcome-role'];
  const content=<><span className="ui-choice-check" aria-hidden="true">✓</span>{role&&<span className="ui-outcome-marker" aria-hidden="true">{markers[role]}</span>}<span className="ui-outcome-label">{children}</span></>;
  return useContext(Mode)==='single'?<RadioGroup.Item {...props} className={`ui-toggle-item ${className}`}>{content}</RadioGroup.Item>:<Primitive.Item {...props} className={`ui-toggle-item ${className}`}>{content}</Primitive.Item>;
}
