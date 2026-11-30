import type {SVGProps} from 'react';
type FlagProps=SVGProps<SVGSVGElement>;
export function EnglandFlag(props:FlagProps) {return <svg width="24" height="18" viewBox="0 0 32 24" role="img" aria-label="England" {...props}><rect width="32" height="24" rx="2" fill="#fff"/><path d="M13 0h6v24h-6zM0 9h32v6H0z" fill="#ce1124"/></svg>;}
export function ArgentinaFlag(props:FlagProps) {return <svg width="24" height="18" viewBox="0 0 32 24" role="img" aria-label="Argentina" {...props}><rect width="32" height="24" rx="2" fill="#75b5e8"/><path d="M0 8h32v8H0z" fill="#fff"/><circle cx="16" cy="12" r="2.5" fill="#b87800"/></svg>;}
export function NeutralFlag(props:FlagProps) {return <svg width="24" height="24" viewBox="0 0 24 24" role="img" aria-label="Team" {...props}><path d="m12 2 8 3v6c0 5-4 9-8 11-4-2-8-6-8-11V5z" fill="var(--team-neutral-fill)" stroke="var(--team-neutral-ink)" strokeWidth="1.5"/></svg>;}
