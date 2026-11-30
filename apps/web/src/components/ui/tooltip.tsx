import {Tooltip as Primitive} from 'radix-ui';
import type {ComponentProps} from 'react';
export const TooltipProvider=Primitive.Provider;
export const Tooltip=Primitive.Root;
export const TooltipTrigger=Primitive.Trigger;
export function TooltipContent({className='',sideOffset=8,...props}:ComponentProps<typeof Primitive.Content>) {return <Primitive.Portal><Primitive.Content {...props} sideOffset={sideOffset} className={`ui-tooltip ${className}`}/></Primitive.Portal>;}
