/** Device-local bookmarks only. Never shares storage with the money journal. */
export type BookmarkStorage=Pick<Storage,'getItem'|'setItem'>;
export type BookmarkResult=Readonly<{status:'available'|'unavailable'|'full';markets:readonly string[]}>;
const unavailable:BookmarkResult=Object.freeze({status:'unavailable',markets:Object.freeze([])});
const canonicalId=(value:string)=>/^[a-f0-9]{64}$/.test(value);
const networkId=(value:string)=>/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(value);
export function bookmarkKey(genesis:string,program:string):string|null {
 return networkId(genesis)&&networkId(program)?`flashpoint.market-bookmarks.v1:${genesis}:${program}`:null;
}
export function readBookmarks(storage:BookmarkStorage|null,genesis:string,program:string):BookmarkResult {
 const key=bookmarkKey(genesis,program);if(!key||!storage)return unavailable;
 try {
  const raw=storage.getItem(key);if(raw===null)return {status:'available',markets:Object.freeze([])};
  if(raw.length>14000)return unavailable;
  const data:unknown=JSON.parse(raw);
  if(!data||typeof data!=='object'||Array.isArray(data))return unavailable;
  const record=data as Record<string,unknown>;
  if(Object.keys(record).sort().join(',')!=='genesis,markets,program,version'||record.version!==1||record.genesis!==genesis||record.program!==program||!Array.isArray(record.markets)||record.markets.length>200)return unavailable;
  const markets=record.markets;if(markets.some(value=>typeof value!=='string'||!canonicalId(value))||new Set(markets).size!==markets.length)return unavailable;
  return {status:'available',markets:Object.freeze(markets as string[])};
 }catch{return unavailable;}
}
export function toggleBookmark(storage:BookmarkStorage|null,genesis:string,program:string,market:string):BookmarkResult {
 const current=readBookmarks(storage,genesis,program),key=bookmarkKey(genesis,program);
 if(current.status!=='available'||!key||!storage||!canonicalId(market))return unavailable;
 const exists=current.markets.includes(market);
 if(!exists&&current.markets.length===200)return {status:'full',markets:current.markets};
 const markets=exists?current.markets.filter(value=>value!==market):[...current.markets,market];
 try {
  storage.setItem(key,JSON.stringify({version:1,genesis,program,markets}));
  const persisted=readBookmarks(storage,genesis,program);
  return persisted.status==='available'&&JSON.stringify(persisted.markets)===JSON.stringify(markets)?persisted:unavailable;
 }catch{return unavailable;}
}
