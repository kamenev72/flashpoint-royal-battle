/** Session-wide record of purchase confirmations already celebrated, per surface (ticket CTA, Your position).
 * Remounts and market switches never replay a celebration; an id is celebrated at most once per surface per page session. */
const celebrated=new Set<string>();
export type CelebrationSurface='ticket'|'position';
/** True exactly once per (surface, id) in this session; later calls return false. */
export function claimCelebration(surface:CelebrationSurface,id:string):boolean {
 const key=`${surface}:${id}`;
 if(celebrated.has(key))return false;
 celebrated.add(key);return true;
}
export function wasCelebrated(surface:CelebrationSurface,id:string):boolean {return celebrated.has(`${surface}:${id}`);}
