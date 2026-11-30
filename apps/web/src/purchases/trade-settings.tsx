import {useCallback,useEffect,useId,useLayoutEffect,useRef,useState,type CSSProperties,type ReactNode,type RefObject} from 'react';
import {DEFAULT_TOLERANCE_BPS,TOLERANCE_PRESETS,tolerance} from '@flashpoint/client';
import {Button} from '../components/ui/button';
import {Dialog,DialogTrigger,DialogContent,DialogTitle,DialogDescription,DialogClose} from '../components/ui/dialog';
import {XIcon} from '../components/icons';

export const TRADE_SETTINGS_KEY='fp.trade-settings.v1';
export const QUICK_AMOUNTS_KEY='fp.trade-quick-amounts.v1';
export const DEFAULT_QUICK_AMOUNTS:readonly number[]=Object.freeze([5,10,25]);
type PreferenceStorage=Pick<Storage,'getItem'|'setItem'>;
function validBps(value:unknown):value is number {
  return typeof value==='number'&&Number.isInteger(value)&&value>=0&&value<=2000;
}
/** Exact decimal digits to integer bps: no floating point scaling or rounding. */
export function parseSlippagePercent(text:string):number|null {
  const match=/^(0|[1-9][0-9]?)(?:\.([0-9]{1,2}))?$/.exec(text);
  if(!match)return null;
  const bps=Number(match[1]+(match[2]??'').padEnd(2,'0'));
  return validBps(bps)?tolerance(bps):null;
}
export function formatSlippagePercent(bps:number):string {
  if(!validBps(bps))throw new RangeError('Invalid max slippage');
  const whole=Math.floor(bps/100),fraction=String(bps%100).padStart(2,'0').replace(/0+$/,'');
  return fraction?`${whole}.${fraction}`:String(whole);
}
export function loadTradeSettings(storage?:PreferenceStorage|null):number {
  try {
    const raw=(storage===undefined?globalThis.localStorage:storage)?.getItem(TRADE_SETTINGS_KEY);
    const value=raw===null||raw===undefined?null:JSON.parse(raw);
    return validBps(value)?tolerance(value):DEFAULT_TOLERANCE_BPS;
  }catch{return DEFAULT_TOLERANCE_BPS;}
}
/** UI persistence is optional; false means invalid input or a refused write. */
export function saveTradeSettings(bps:number,storage?:PreferenceStorage|null):boolean {
  if(!validBps(bps))return false;
  try {(storage===undefined?globalThis.localStorage:storage)?.setItem(TRADE_SETTINGS_KEY,String(tolerance(bps)));return true;}catch{return false;}
}
/** One UI preference owner. SDK callers still pass bps explicitly in their context. */
export function useTradeSettings():{bps:number;setBps:(bps:number)=>boolean} {
  const [bps,setValue]=useState(()=>loadTradeSettings());
  const setBps=useCallback((next:number)=>{
    if(!validBps(next))return false;
    const value=tolerance(next);setValue(value);saveTradeSettings(value);return true;
  },[]);
  return {bps,setBps};
}

/** Quick amounts are whole USDC presets (1–10,000). They only add to the draft; they never sign or quote by themselves. */
export function parseQuickAmount(text:string):number|null {
  return /^[1-9][0-9]{0,3}$|^10000$/.test(text)?Number(text):null;
}
function validQuick(value:unknown):value is number[] {
  return Array.isArray(value)&&value.length===3&&value.every(item=>typeof item==='number'&&Number.isInteger(item)&&item>=1&&item<=10000);
}
export function loadQuickAmounts(storage?:PreferenceStorage|null):readonly number[] {
  try {
    const raw=(storage===undefined?globalThis.localStorage:storage)?.getItem(QUICK_AMOUNTS_KEY);
    const value=raw===null||raw===undefined?null:JSON.parse(raw);
    return validQuick(value)?Object.freeze([...value]):DEFAULT_QUICK_AMOUNTS;
  }catch{return DEFAULT_QUICK_AMOUNTS;}
}
export function saveQuickAmounts(values:readonly number[],storage?:PreferenceStorage|null):boolean {
  if(!validQuick([...values]))return false;
  try {(storage===undefined?globalThis.localStorage:storage)?.setItem(QUICK_AMOUNTS_KEY,JSON.stringify(values));return true;}catch{return false;}
}
export type QuickAmounts=Readonly<{values:readonly number[];set:(index:number,value:number)=>boolean;reset:()=>void}>;
export function useQuickAmounts():QuickAmounts {
  const [values,setValues]=useState(()=>loadQuickAmounts());
  const set=useCallback((index:number,value:number)=>{
    if(!Number.isInteger(index)||index<0||index>2||!Number.isInteger(value)||value<1||value>10000)return false;
    setValues(current=>{const next=Object.freeze(current.map((item,i)=>i===index?value:item));saveQuickAmounts(next);return next;});
    return true;
  },[]);
  const reset=useCallback(()=>{setValues(DEFAULT_QUICK_AMOUNTS);saveQuickAmounts(DEFAULT_QUICK_AMOUNTS);},[]);
  return {values,set,reset};
}

function QuickAmountField({index,value,disabled,onCommit}:{index:number;value:number;disabled:boolean;onCommit:(value:number)=>void}) {
  const [text,setText]=useState(String(value)),[invalid,setInvalid]=useState(false);
  useEffect(()=>{setText(String(value));setInvalid(false);},[value]);
  return <label className="trade-settings-quick-field"><input type="text" inputMode="numeric" value={text} disabled={disabled} aria-label={`Quick amount ${index+1}`} aria-invalid={invalid||undefined} onChange={event=>{
    if(disabled)return;
    const next=event.target.value,parsed=parseQuickAmount(next);setText(next);setInvalid(parsed===null);if(parsed!==null)onCommit(parsed);
  }}/><small aria-hidden="true">USDC</small></label>;
}

/** Overlay geometry follows the ticket it belongs to; without an anchor the dialog keeps its default placement. */
function useAnchorBox(open:boolean,anchor?:RefObject<HTMLElement|null>):CSSProperties|undefined {
  const [box,setBox]=useState<CSSProperties|undefined>(undefined);
  useLayoutEffect(()=>{
    const element=anchor?.current;
    if(!open||!element){setBox(undefined);return;}
    const measure=()=>{
      const rect=element.getBoundingClientRect(),viewport=window.innerHeight;
      // Mobile (≤720px) or no geometry: CSS bottom sheet, always fully on screen and scrollable.
      if(rect.width===0||window.innerWidth<=720){setBox(undefined);return;}
      // Desktop: cover the ticket, clamped to the viewport so Reset/Done stay reachable.
      const visible=Math.min(rect.bottom,viewport-8)-Math.max(rect.top,8);
      const height=Math.min(Math.max(visible,Math.min(rect.height,420)),viewport-16);
      const top=Math.min(Math.max(rect.top,8),viewport-8-height);
      setBox({position:'fixed',top,left:rect.left,width:rect.width,height,transform:'none',maxHeight:'none'});
    };
    measure();window.addEventListener('resize',measure);
    return()=>window.removeEventListener('resize',measure);
  },[open,anchor]);
  return box;
}

/** Trigger slot accepts DialogTrigger children; all triggers share this one Root. */
export function TradeSettings({value,onChange,disabled=false,children,anchorRef,minShares,quick}:{value:number;onChange:(bps:number)=>void;disabled?:boolean;children?:ReactNode;
  /** Ticket element the overlay covers (DS3.3: settings sit over the ticket). */
  anchorRef?:RefObject<HTMLElement|null>;
  /** Minimum shares of the current verified quote; null shows an honest dash. Omitted hides the row. */
  minShares?:string|null;
  /** Ticket quick amounts; omitted hides the row. */
  quick?:QuickAmounts;
}) {
  const [open,setOpen]=useState(false),[custom,setCustom]=useState(()=>formatSlippagePercent(value)),[error,setError]=useState(false);
  const returnFocus=useRef<HTMLElement|null>(null),inputId=useId(),errorId=useId(),slippageId=useId();
  const box=useAnchorBox(open,anchorRef);
  useEffect(()=>{setCustom(formatSlippagePercent(value));setError(false);},[value]);
  function select(bps:number){if(disabled)return;setCustom(formatSlippagePercent(bps));setError(false);onChange(tolerance(bps));}
  return <Dialog open={open} onOpenChange={next=>{if(!next||!disabled)setOpen(next);}}>
    <fieldset disabled={disabled} style={{border:0,padding:0,margin:0,minWidth:0}} onClickCapture={event=>{if(disabled){event.preventDefault();event.stopPropagation();}}}>
      {children??<DialogTrigger asChild><Button disabled={disabled} aria-label="Trade settings">Trade settings</Button></DialogTrigger>}
    </fieldset>
    <DialogContent className={`trade-settings${box?' trade-settings--anchored':''}`} style={box} onOpenAutoFocus={()=>{returnFocus.current=document.activeElement instanceof HTMLElement?document.activeElement:null;}} onCloseAutoFocus={event=>{
      if(returnFocus.current?.isConnected){event.preventDefault();returnFocus.current.focus();}
    }}>
      <div className="trade-settings-head">
        <DialogTitle>Trade settings</DialogTitle>
        <DialogClose asChild><Button variant="icon" aria-label="Close trade settings"><XIcon aria-hidden="true"/></Button></DialogClose>
      </div>
      <DialogDescription className="ui-visually-hidden">Choose the maximum price change you accept for this purchase.</DialogDescription>
      <fieldset className="trade-settings-body" disabled={disabled} style={{border:0,padding:0,margin:0,minWidth:0}}>
        <div className="trade-settings-row trade-settings-slippage">
          <span id={slippageId}>Max slippage</span>
          <div className="trade-settings-segment" role="group" aria-labelledby={slippageId}>{TOLERANCE_PRESETS.map(bps=><Button key={bps} variant="quiet" className="trade-settings-preset" disabled={disabled} aria-pressed={value===bps} onClick={()=>select(bps)}>{formatSlippagePercent(bps)} %</Button>)}</div>
          <div className="trade-settings-custom">
            <label htmlFor={inputId}>Custom max slippage (%)</label>
            <span className="trade-settings-input"><input id={inputId} type="text" inputMode="decimal" value={custom} disabled={disabled} aria-invalid={error||undefined} aria-describedby={error?errorId:undefined} onChange={event=>{
              if(disabled)return;
              const text=event.target.value;setCustom(text);const bps=parseSlippagePercent(text);setError(bps===null);if(bps!==null)onChange(bps);
            }}/><small aria-hidden="true">%</small></span>
          </div>
          {error&&<p id={errorId} role="alert" className="trade-settings-error">Enter 0–20 %, using up to two decimal places.</p>}
        </div>
        {minShares!==undefined&&<div className="trade-settings-row"><span>Min. tokens</span><b className="trade-settings-value">{minShares??'—'}</b></div>}
        {quick&&<div className="trade-settings-row"><span>Quick amounts</span><div className="trade-settings-quick">{quick.values.map((amount,index)=><QuickAmountField key={index} index={index} value={amount} disabled={disabled} onCommit={next=>quick.set(index,next)}/>)}</div></div>}
        {quick&&<div className="trade-settings-row trade-settings-fee"><span>Fee 2%</span><p>Included in the avg price. Via a creator link: 0.5% creator, 0.5% cashback to you, 1% platform.</p></div>}
      </fieldset>
      <div className="trade-settings-foot">
        <Button variant="quiet" disabled={disabled} aria-label="Reset to defaults" onClick={()=>{if(disabled)return;select(DEFAULT_TOLERANCE_BPS);quick?.reset();}}>Reset</Button>
        <DialogClose asChild><Button>Done</Button></DialogClose>
      </div>
    </DialogContent>
  </Dialog>;
}
