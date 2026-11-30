import {Popover} from 'radix-ui';
import {useEffect,useRef,useState,type KeyboardEvent} from 'react';
import {bookmarkKey,readBookmarks,toggleBookmark,type BookmarkStorage} from './market-preferences';
import {canonicalMarketLink,shareMarketLink} from '../social/share-card';
export {canonicalMarketLink} from '../social/share-card';
export type ChartSettings=Readonly<{visibleOutcomes:readonly number[];step:boolean;entries:boolean;average:boolean;grid:boolean;table:boolean}>;
/** DS3.3 defaults: smooth monotone line, my entries + average on, grid and table off. */
export function defaultChartSettings(outcomes:readonly number[]):ChartSettings {return {visibleOutcomes:[...outcomes],step:false,entries:true,average:true,grid:false,table:false};}
function deviceStorage():BookmarkStorage|null {try{return window.localStorage;}catch{return null;}}
function ToolIcon({kind,saved=false}:{kind:'settings'|'share'|'save';saved?:boolean}) {
 return <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={kind==='settings'?2:1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{kind==='settings'?<><path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/></>:kind==='share'?<><path d="M12 15V4M8 8l4-4 4 4M5 13v6a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-6"/></>:<path d="M6 3h12v18l-6-4-6 4z" fill={saved?'currentColor':'none'}/>}</svg>;
}
type Outcome=Readonly<{index:number;label:string}>;
export type MarketToolsProps=Readonly<{marketId:string;outcome:number;genesis:string;program:string;outcomes:readonly Outcome[];walletConnected:boolean;settings:ChartSettings;onSettings:(settings:ChartSettings)=>void}>;
export type MarketShareActionsProps=Readonly<{marketId:string;outcome:number;genesis:string;program:string;outcomes:readonly Outcome[]}>;
/** Share and device-local save; no quote, journal or purchase access. */
export function MarketShareActions({marketId,outcome,genesis,program,outcomes}:MarketShareActionsProps) {
 const key=bookmarkKey(genesis,program),[bookmarks,setBookmarks]=useState(()=>({key,result:readBookmarks(deviceStorage(),genesis,program)}));
 const [saveMessage,setSaveMessage]=useState(''),[shareState,setShareState]=useState<'idle'|'busy'|'copied'|'cancelled'|'fallback'>('idle');
 const fallback=useRef<HTMLInputElement>(null),generation=useRef(0);
 const result=bookmarks.key===key?bookmarks.result:readBookmarks(deviceStorage(),genesis,program),saved=result.status!=='unavailable'&&result.markets.includes(marketId);
 useEffect(()=>{setBookmarks({key,result:readBookmarks(deviceStorage(),genesis,program)});setSaveMessage('');},[key,genesis,program]);
 useEffect(()=>{generation.current++;setShareState('idle');return()=>{generation.current++;};},[marketId,outcome]);
 const declaredOutcomeIds=outcomes.map(item=>String(item.index));
 let link:string|null=null;try{link=canonicalMarketLink(marketId,outcome,location.origin,declaredOutcomeIds);}catch{/* No private URL fallback. */}
 function save(){const next=toggleBookmark(deviceStorage(),genesis,program,marketId);setBookmarks({key,result:next});setSaveMessage(next.status==='available'?(next.markets.includes(marketId)?'Saved on this device':'Removed from this device'):next.status==='full'?'This device has 200 saved markets. Remove one to save another.':'Saving is unavailable on this device.');}
 async function share() {
  if(!link||shareState==='busy')return;const current=generation.current;setShareState('busy');
  try {
   const shared=await shareMarketLink(marketId,outcome,location.origin,undefined,declaredOutcomeIds);
   if(current!==generation.current)return;
   if(shared==='unavailable')throw Error('Market sharing unavailable');
   setShareState(shared==='shared'?'idle':shared);
  }catch{if(current===generation.current){setShareState('fallback');queueMicrotask(()=>{fallback.current?.focus();fallback.current?.select();});}}
 }
 return <div className="market-share-actions">
  <button type="button" className="market-tool-button" aria-label="Share market" title="Share market" disabled={!link} aria-disabled={shareState==='busy'?true:undefined} aria-busy={shareState==='busy'?true:undefined} onClick={()=>void share()}><ToolIcon kind="share"/></button>
  <button type="button" className="market-tool-button" aria-label={saved?'Remove saved market from this device':'Save market on this device'} title={saved?'Saved on this device':'Save on this device'} aria-pressed={saved} disabled={result.status==='unavailable'} onClick={save}><ToolIcon kind="save" saved={saved}/></button>
  {saveMessage&&<p role="status">{saveMessage}</p>}{result.status==='unavailable'&&<p role="status">Saving is unavailable on this device.</p>}
  {shareState==='copied'&&<p role="status">Link copied</p>}{shareState==='cancelled'&&<p role="status">Share cancelled</p>}
  {shareState==='fallback'&&link&&<label>Copy market link<input ref={fallback} value={link} readOnly onFocus={event=>event.target.select()}/></label>}
 </div>;
}
type ChartToggle='step'|'entries'|'average'|'grid'|'table';
const CHART_TOGGLES:readonly (readonly [ChartToggle,string,boolean])[]=[['step','Step line (each fill)',false],['entries','My entries',true],['average','My avg entry',true],['grid','Grid',false],['table','Table view',false]];
const TABBABLE='a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])';
/** Next tabbable control after `from` in document order (the popover itself is portaled and closing). */
function focusAfter(from:HTMLElement|null,skip:HTMLElement|null) {
 if(!from)return;const all=[...document.querySelectorAll<HTMLElement>(TABBABLE)].filter(element=>element.tabIndex>=0&&!skip?.contains(element)&&!element.closest('[hidden],[inert],.ui-visually-hidden'));
 const next=all.find(element=>from.compareDocumentPosition(element)&Node.DOCUMENT_POSITION_FOLLOWING&&!from.contains(element));(next??from).focus();
}
/** Read-only graph actions do not accept a quote, journal or purchase callback. */
export function MarketTools({marketId,outcome,genesis,program,outcomes,walletConnected,settings,onSettings,shareActions=true}:MarketToolsProps&Readonly<{shareActions?:boolean}>) {
 const toggle=(field:ChartToggle,checked:boolean)=>onSettings({...settings,[field]:checked});
 const [open,setOpen]=useState(false),trigger=useRef<HTMLButtonElement>(null),content=useRef<HTMLDivElement>(null),tabOut=useRef(false);
 // Non-modal popover: Tab past the last option (or Shift+Tab before the first) closes it and continues the page tab order.
 function onContentKey(event:KeyboardEvent<HTMLDivElement>){
  if(event.key!=='Tab'||event.altKey||event.ctrlKey||event.metaKey)return;
  const items=[...event.currentTarget.querySelectorAll<HTMLElement>(TABBABLE)];if(!items.length)return;
  if(!event.shiftKey&&document.activeElement===items.at(-1)){event.preventDefault();tabOut.current=true;setOpen(false);}
  else if(event.shiftKey&&document.activeElement===items[0]){event.preventDefault();setOpen(false);}
 }
 return <div className="market-tools" aria-label="Market tools">
  <Popover.Root open={open} onOpenChange={setOpen}><Popover.Trigger asChild><button ref={trigger} type="button" className="market-tool-button market-chart-settings-button" aria-label="Chart settings" title="Chart settings"><ToolIcon kind="settings"/></button></Popover.Trigger>
   <Popover.Portal><Popover.Content ref={content} className="market-settings" role="dialog" aria-label="Chart settings" align="end" sideOffset={6} collisionPadding={16} onKeyDown={onContentKey} onCloseAutoFocus={event=>{if(!tabOut.current)return;tabOut.current=false;event.preventDefault();focusAfter(trigger.current,content.current);}}>
    {CHART_TOGGLES.map(([field,label,wallet])=><label key={field} className="market-setting"><span>{label}</span><input type="checkbox" checked={wallet&&!walletConnected?false:settings[field]} disabled={wallet&&!walletConnected} onChange={event=>toggle(field,event.target.checked)}/></label>)}
    {!walletConnected&&<p className="market-settings-note">Connect a wallet to show its verified entries.</p>}
    {outcomes.length>2&&<fieldset className="market-settings-outcomes"><legend>Show outcomes</legend>{outcomes.map(item=><label key={item.index} className="market-setting"><span>{item.label}</span><input type="checkbox" checked={settings.visibleOutcomes.includes(item.index)} onChange={event=>onSettings({...settings,visibleOutcomes:event.target.checked?[...settings.visibleOutcomes,item.index]:settings.visibleOutcomes.filter(index=>index!==item.index)})}/></label>)}</fieldset>}
   </Popover.Content></Popover.Portal></Popover.Root>
  {shareActions&&<MarketShareActions marketId={marketId} outcome={outcome} genesis={genesis} program={program} outcomes={outcomes}/>}
 </div>;
}
