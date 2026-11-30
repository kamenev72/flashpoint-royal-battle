import type {ComponentProps} from 'react';
export type BrandMarkProps=ComponentProps<'span'>&{tone?:'lava'|'ink'};
/** Approved source PNGs are displayed at 32–40px; the master is immutable. */
export function BrandMark({tone='lava',className='',...props}:BrandMarkProps) {
 return <span {...props} className={`brand-lockup brand-lockup--${tone} ${className}`}><img className="brand-mark" src={`/brand/flashpoint-f-${tone}.png`} alt="" width="32" height="32"/><span className="brand-wordmark">FLASHPOINT</span></span>;
}
