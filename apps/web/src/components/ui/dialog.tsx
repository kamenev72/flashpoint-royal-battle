import {Dialog as Primitive} from 'radix-ui';
import type {ComponentProps} from 'react';
export const Dialog=Primitive.Root;
export const DialogTrigger=Primitive.Trigger;
export const DialogClose=Primitive.Close;
export function DialogContent({className='',children,...props}:ComponentProps<typeof Primitive.Content>) {
  return <Primitive.Portal><Primitive.Overlay className="ui-dialog-overlay"/><Primitive.Content {...props} className={`glass ui-dialog ${className}`}>{children}</Primitive.Content></Primitive.Portal>;
}
export function DialogTitle({className='',...props}:ComponentProps<typeof Primitive.Title>) {return <Primitive.Title {...props} className={`ui-dialog-title ${className}`}/>;}
export function DialogDescription({className='',...props}:ComponentProps<typeof Primitive.Description>) {return <Primitive.Description {...props} className={`text-secondary ${className}`}/>;}
