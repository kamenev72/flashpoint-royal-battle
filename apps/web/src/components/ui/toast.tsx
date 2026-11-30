import {Toast as Primitive} from 'radix-ui';
import type {ComponentProps} from 'react';
export const ToastProvider=Primitive.Provider;
export const ToastClose=Primitive.Close;
export const ToastAction=Primitive.Action;
export const ToastTitle=Primitive.Title;
export const ToastDescription=Primitive.Description;
export function Toast({className='',type='background',...props}:ComponentProps<typeof Primitive.Root>) {return <Primitive.Root {...props} type={type} className={`glass ui-toast ${className}`}/>;}
export function ToastViewport({className='',...props}:ComponentProps<typeof Primitive.Viewport>) {return <Primitive.Viewport {...props} className={`ui-toast-viewport ${className}`}/>;}
