/** Actual App, verified public terms and native journal metadata; UI-only simulation. */
import React,{useReducer} from 'react';
import {createRoot} from 'react-dom/client';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {reserveJournalAdmission,commitJournalSigned,transitionJournal,tolerance,type JournalRecord,type PreparedOperation} from '@flashpoint/client';
import {App,type PurchaseRuntime} from '../../src/app';
import {TradePanel} from '../../src/purchases/trade-panel';
import {nativeProjection,simulatedChain,simulatedQuote} from '../../tests/fixtures/synthetic-wallet';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';

const endpoint='http://127.0.0.1:4173',payer='11111111111111111111111111111111';
const genesis='So11111111111111111111111111111111111111112';
/** Actual component, provisional display only; no quote, wallet or chain proof. */
export function mountRetainedReadinessControl(){
 const terms={question:'Synthetic equalizer',period:'full',rules:'UI-only',outcomes:[{index:0,label:'Yes'},{index:1,label:'No'}],score:null,evidence:'simulated' as const,termsHash:'ui-only',marketId:'ui-only'};
 function Fixture(){
  const [ready,setReady]=useReducer(()=>true,false);
  return <><button onClick={()=>setReady()}>Verify display</button><TradePanel terms={terms}
   displayQuestion={ready?'Synthetic equalizer':'Awaiting verification'}
   outcomeLabels={ready?[{index:0,label:'Yes'},{index:1,label:'No'}]:[{index:0,label:'Outcome 1'},{index:1,label:'Outcome 2'}]}
   review={null} currentFingerprint={null} disabledReason="UI-only" pending={false}
   onQuote={async()=>{throw Error('No quote in UI control');}} onChange={()=>{}}
   onSign={async()=>{throw Error('No signing in UI control');}}/></>;
 }
 createRoot(document.getElementById('root')!).render(<Fixture/>);
}
export function mount(options:{trackDelayMs?:number}={}){
 const client=new QueryClient({defaultOptions:{queries:{retry:false}}});
 const rows=new Map<string,JournalRecord>();
 let canonicalOutcome='',canonicalQuestion='',firstFingerprint='',signedFingerprint='';
 let notify=()=>{},quotes=0,prompts=0,sends=0,lastBps=0,tracked='',status=0,epoch=0,context=0;
 let displayRevision=BigInt(nativeProjection.cursor.seq);
 let holdQuote=false,releaseQuote:(()=>void)|null=null,holdWallet=false,releaseWallet:(()=>void)|null=null,rejectWallet=false,unknownFee=false;
 const runtime:PurchaseRuntime={
  getPayer:()=>payer,
  invalidate:()=>{context++;},
  getChain:async terms=>({...simulatedChain(terms,status),genesis,epoch}),
  quote:async(draft,chain)=>{
   const toleranceBps=tolerance(draft.toleranceBps);quotes++;lastBps=toleranceBps;notify();
   if(holdQuote){holdQuote=false;await new Promise<void>(resolve=>{releaseQuote=resolve;});}
   const result=simulatedQuote(draft,chain),feeMissing=unknownFee;canonicalOutcome=result.review.outcomeLabel;canonicalQuestion=result.review.question;firstFingerprint=result.review.fingerprint;unknownFee=false;
   return {review:{...result.review,toleranceBps,asOf:'finalized slot 42',rent:20000n,solTotal:25000n,solCap:25000n,solFee:feeMissing?null:5000n,payoutIfWinsNow:3000000n,payoutDelta:1000000n,multiplierBps:15000n,coldOutcome:false},prepared:{...result.prepared,genesisHash:genesis,messageSha256:result.review.fingerprint} as PreparedOperation};
  },
  submit:async(id,scope,prepared)=>{
   const token=context;signedFingerprint=prepared.reviewFingerprint;
   const reserved=reserveJournalAdmission({id,scope,payer,genesisHash:genesis,reviewFingerprint:prepared.reviewFingerprint,messageSha256:prepared.messageSha256},[...rows.values()]);
   if(!reserved.created)throw Error('Existing unresolved simulated operation');
   rows.set(id,reserved.record);prompts++;notify();
   if(holdWallet)await new Promise<void>(resolve=>{releaseWallet=resolve;});
   if(rejectWallet){rejectWallet=false;throw Error('Synthetic wallet rejected');}
   if(context!==token)throw Error('Review invalidated');
   // Metadata only: this is not a Solana packet, signature or execution proof.
   let record=commitJournalSigned(reserved.record,reserved.record.revision,JSON.stringify({simulated:true,id,fingerprint:prepared.reviewFingerprint}),'c'.repeat(64));
   record=transitionJournal(record,record.revision,'UNKNOWN');rows.set(id,record);sends++;notify();return record;
  },
  list:async()=>[...rows.values()],
  track:async id=>{if(options.trackDelayMs)await new Promise(resolve=>setTimeout(resolve,options.trackDelayMs));tracked=id;notify();}
 };
 // Preserve the fixture's u64 slot; local archive revisions advance for each display update.
 function refresh(match=nativeProjection.match){client.setQueryData(['markets',endpoint],{...nativeProjection,cursor:{seq:String(++displayRevision)},match,markets:nativeProjection.markets.map((row,index)=>index===0?{...row,observed:row.observed?{...row.observed,status:status===1?'paused':status===2?'resolved':status===3?'void':'open',epoch:String(epoch),winning_outcome:0}:null}:row)});}
 function Fixture(){
  const [,render]=useReducer(n=>n+1,0);notify=render;
  const record=[...rows.values()][0];
  return <QueryClientProvider client={client}>
   <p>Actual FP-020 App — simulated UI n=1</p>
   <App endpoint={endpoint} runtime={runtime}/>
   <section aria-label="Simulated UI controls">
    <button onClick={()=>void client.refetchQueries({queryKey:['markets',endpoint],exact:true})}>Refetch markets</button>
    <button onClick={()=>{holdQuote=true;}}>Hold next quote</button>
    <button onClick={()=>{const release=releaseQuote;releaseQuote=null;release?.();}}>Release quote</button>
    <button onClick={()=>{epoch++;refresh();}}>Simulate external price</button>
    <button onClick={()=>{status=1;epoch++;refresh();}}>Pause market</button>
    <button onClick={()=>{status=2;epoch++;refresh();}}>Resolve market</button>
    <button onClick={()=>{status=3;epoch++;refresh();}}>Void market</button>
    <button onClick={()=>{refresh({...nativeProjection.match!,period:'second_half',clock_ms:'3300000',score:[2,1]});}}>Match tick</button>
    <button onClick={()=>{holdWallet=true;}}>Hold wallet</button>
    <button onClick={()=>{holdWallet=false;const release=releaseWallet;releaseWallet=null;release?.();}}>Release wallet</button>
    <button onClick={()=>{rejectWallet=true;}}>Reject next wallet</button>
    <button onClick={()=>{unknownFee=true;}}>Unknown next fee</button>
    {Object.entries({'Wallet prompts':prompts,'Send count':sends,'Quote count':quotes,'Last quote bps':lastBps,'Record count':rows.size,'Operation state':record?.state??'','Operation id':record?.id??'','Operation packet':record?.packet??'','Tracked id':tracked,'Canonical outcome':canonicalOutcome,'Canonical question':canonicalQuestion,'First quote fingerprint':firstFingerprint,'Signed fingerprint':signedFingerprint}).map(([name,value])=><output key={name} aria-label={name}>{value}</output>)}
   </section>
  </QueryClientProvider>;
 }
 createRoot(document.getElementById('root')!).render(<Fixture/>);
}
