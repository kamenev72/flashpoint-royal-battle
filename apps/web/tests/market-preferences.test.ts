import {expect,test} from 'vitest';
import {readBookmarks,toggleBookmark,bookmarkKey,type BookmarkStorage} from '../src/markets/market-preferences';
const genesis='11111111111111111111111111111111',program='22222222222222222222222222222222',market='a'.repeat(64);
function storage():BookmarkStorage {const values=new Map<string,string>();return {getItem:key=>values.get(key)??null,setItem:(key,value)=>{values.set(key,value);}};}
test('bookmarks are local, namespace isolated and explicit after persistence',()=>{
 const store=storage();expect(readBookmarks(store,genesis,program)).toEqual({status:'available',markets:[]});
 expect(toggleBookmark(store,genesis,program,market)).toEqual({status:'available',markets:[market]});
 expect(readBookmarks(store,'3'.repeat(32),program)).toEqual({status:'available',markets:[]});
 expect(toggleBookmark(store,genesis,program,market)).toEqual({status:'available',markets:[]});
});
test('denied, corrupt and cross-network data never claim saved or get overwritten',()=>{
 const denied:BookmarkStorage={getItem:()=>{throw Error('denied');},setItem:()=>{throw Error('denied');}};
 expect(toggleBookmark(denied,genesis,program,market).status).toBe('unavailable');
 const store=storage();for(const value of ['{',JSON.stringify({version:2,genesis,program,markets:[]}),JSON.stringify({version:1,genesis,program,markets:[market],extra:true}),JSON.stringify({version:1,genesis:'3'.repeat(32),program,markets:[market]})]){
  store.setItem(bookmarkKey(genesis,program)!,value);expect(readBookmarks(store,genesis,program).status).toBe('unavailable');
  expect(toggleBookmark(store,genesis,program,market).status).toBe('unavailable');expect(store.getItem(bookmarkKey(genesis,program)!)).toBe(value);
 }
 expect(readBookmarks(store,'unknown',program).status).toBe('unavailable');
});
test('closed canonical list rejects duplicates, >200 and cannot exceed capacity',()=>{
 const store=storage(),markets=Array.from({length:200},(_,i)=>i.toString(16).padStart(64,'0'));
 store.setItem(bookmarkKey(genesis,program)!,JSON.stringify({version:1,genesis,program,markets}));
 expect(toggleBookmark(store,genesis,program,market).status).toBe('full');
 expect(readBookmarks(store,genesis,program)).toEqual({status:'available',markets});
 for(const invalid of [[market,market],[...markets,market],['X'.repeat(64)]]){
  store.setItem(bookmarkKey(genesis,program)!,JSON.stringify({version:1,genesis,program,markets:invalid}));
  expect(readBookmarks(store,genesis,program).status).toBe('unavailable');
 }
});
