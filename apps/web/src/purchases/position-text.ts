/** Exact BigInt money text shared by Your position and its consumers; no React or CSS imports, so e2e specs can load it. */
function grouped(value:bigint):string {return value.toString().replace(/\B(?=(\d{3})+(?!\d))/g,',');}
/** Exact BigInt fixed-point text; digits are truncated, never rounded up. */
export function fixed(scaledNumerator:bigint,denominator:bigint,digits:number):string {
 const scale=10n**BigInt(digits),value=scaledNumerator*scale/denominator;
 return grouped(value/scale)+(digits?'.'+(value%scale).toString().padStart(digits,'0'):'');
}
export const cents=(micro:bigint)=>fixed((micro<0n?-micro:micro)+5_000n,1_000_000n,2);
