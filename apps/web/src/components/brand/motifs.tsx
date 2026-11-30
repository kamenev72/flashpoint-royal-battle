import type {ComponentProps} from 'react';
type Props=ComponentProps<'svg'>;
export function PitchLines({className='',...props}:Props) {return <svg viewBox="0 0 1920 1080" fill="none" aria-hidden="true" {...props} className={`pitch-lines ${className}`}><path d="M960 0v1080M0 140h1920M0 940h1920" stroke="var(--ds-pitch-line)"/><circle cx="960" cy="540" r="420" stroke="var(--ds-pitch-line)"/></svg>;}
export function Lightning(props:Props) {return <svg viewBox="0 0 100 180" fill="none" aria-hidden="true" {...props}><path d="M70 4 22 72h52l-48 104" stroke="var(--ds-lava)" strokeWidth="7" strokeLinejoin="miter"/></svg>;}
export function Star4(props:Props) {return <svg viewBox="0 0 100 100" aria-hidden="true" {...props}><path d="m50 0 9 41 41 9-41 9-9 41-9-41L0 50l41-9Z" fill="var(--ds-star)"/></svg>;}
/** Static geometry only; verified match minutes belong to MatchTimeline. */
export function TimelineMotif(props:Props) {return <svg viewBox="0 0 320 32" fill="none" aria-hidden="true" {...props}><path d="M0 16h320M1 8v16M160 8v16M319 8v16" stroke="var(--ds-divider)" strokeWidth="2"/></svg>;}
