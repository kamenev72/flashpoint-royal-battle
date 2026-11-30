import {useEffect,useRef,useState} from 'react';
import {validateJournalRecord,type JournalRecord} from '@flashpoint/client';
import {copy} from '../copy';
import type {PurchaseShareCapture} from '../social/share-context';
import {Dialog,DialogTrigger,DialogContent,DialogTitle,DialogDescription,DialogClose} from '../components/ui/dialog';
import {ToastProvider,Toast,ToastTitle,ToastClose,ToastViewport} from '../components/ui/toast';
import {OperationList,operationLabel,type OperationListProps} from './operation-list';

type Notice=Readonly<{key:string;label:string;id:string}>;
/** One mounted tracking owner; durable history is a baseline, not a new event. */
export function Activity({records,onTrack,errors,shareFor,onShare}:OperationListProps & Readonly<{shareFor?:(record:JournalRecord)=>PurchaseShareCapture|null;onShare?:(capture:PurchaseShareCapture)=>void}>) {
 const validated=records.map(record=>validateJournalRecord(record));
 const previous=useRef(new Map<string,JournalRecord['state']>()),announced=useRef(new Set<string>());
 const [notices,setNotices]=useState<readonly Notice[]>([]);
 const [open,setOpen]=useState(false),[checking,setChecking]=useState(0);
 async function track(id:string){setChecking(count=>count+1);try{await onTrack(id);}finally{setChecking(count=>count-1);}}
 useEffect(()=>{
  const changes:Notice[]=[];
  for(const record of validated){
   const before=previous.current.get(record.id),key=record.id+':'+record.state;
   if((before!==undefined&&before!==record.state||before===undefined&&shareFor?.(record))&&!announced.current.has(key)){
    announced.current.add(key);changes.push({key,label:operationLabel(record),id:record.id});
   }
   previous.current.set(record.id,record.state);
  }
  if(changes.length)setNotices(current=>[...current,...changes]);
 },[records]);
 return <ToastProvider><section className="shell-activity" aria-label={copy.activity}>
  <Dialog open={open} onOpenChange={value=>{if(value||checking===0)setOpen(value);}}><DialogTrigger asChild><button type="button">{copy.activity}</button></DialogTrigger>
   <h2>{copy.recentActivity}</h2>
   {validated.length===0?<p>{copy.noOperations}</p>:<ul className="recent-activity">{validated.slice(-3).reverse().map(record=><li key={record.id}><DialogTrigger asChild><button type="button">{operationLabel(record)}</button></DialogTrigger></li>)}</ul>}
   <DialogContent className="activity-drawer"><DialogTitle>{copy.activity}</DialogTitle><DialogDescription>{copy.activityDescription}</DialogDescription>
    <OperationList records={records} onTrack={track} errors={errors}/>
    <DialogClose asChild><button type="button" disabled={checking>0}>{copy.close}</button></DialogClose>
   </DialogContent>
  </Dialog>
 </section>
 {notices.map(notice=>{const record=validated.find(value=>value.id===notice.id),capture=record?shareFor?.(record):null;return <Toast key={notice.key} data-testid="activity-toast" onOpenChange={open=>{if(!open)setNotices(current=>current.filter(item=>item.key!==notice.key));}}><ToastTitle>{notice.label}</ToastTitle>{notice.label==='Confirmed'&&capture&&onShare&&<button type="button" onClick={()=>onShare(capture)}>Share</button>}<ToastClose aria-label="Dismiss notification">{copy.close}</ToastClose></Toast>;})}
 <ToastViewport/></ToastProvider>;
}
