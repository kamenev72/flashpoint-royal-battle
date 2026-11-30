import {Tabs as Primitive} from 'radix-ui';
import type {ComponentProps} from 'react';
export const Tabs=Primitive.Root;
export function TabsList({className='',...props}:ComponentProps<typeof Primitive.List>) {return <Primitive.List {...props} className={`ui-tabs-list ${className}`}/>;}
export function TabsTrigger({className='',...props}:ComponentProps<typeof Primitive.Trigger>) {return <Primitive.Trigger {...props} className={`ui-tabs-trigger ${className}`}/>;}
export function TabsContent({className='',...props}:ComponentProps<typeof Primitive.Content>) {return <Primitive.Content {...props} className={`ui-tabs-content ${className}`}/>;}
/** Decorative counter inside a trigger: drawn only from a verified collection size, never part of the tab name. */
export function TabsCount({value}:{value:string|null}) {return value===null?null:<span className="ui-tabs-count" aria-hidden="true">{value}</span>;}
