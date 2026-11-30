import type {ComponentProps,ReactNode} from 'react';
export type DisclosureProps=ComponentProps<'details'>&{summary:ReactNode};
export function Disclosure({summary,children,className='',...props}:DisclosureProps) {return <details {...props} className={`ui-disclosure ${className}`}><summary>{summary}</summary>{children}</details>;}
