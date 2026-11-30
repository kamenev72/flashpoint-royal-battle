import {useRef,useState,type ReactNode} from 'react';
import {copy} from '../copy';
import {XIcon} from './icons';
import {Button} from './ui/button';
import {Dialog,DialogTrigger,DialogContent,DialogTitle,DialogDescription,DialogClose} from './ui/dialog';

const storageKey='flashpoint.how-it-works.dismissed.v1';

/** One dialog owner serves both the persistent header action and the optional intro. */
export function HowItWorks({children}:{children:ReactNode}) {
  const returnFocus=useRef<HTMLElement|null>(null);
  return <Dialog>{children}<DialogContent className="how-it-works-dialog" onOpenAutoFocus={()=>{
    returnFocus.current=document.activeElement instanceof HTMLElement?document.activeElement:null;
  }} onCloseAutoFocus={event=>{
    if(returnFocus.current?.isConnected){event.preventDefault();returnFocus.current.focus();}
  }}>
    <DialogTitle>{copy.howItWorks}</DialogTitle>
    <DialogDescription>{copy.howTestMoney}</DialogDescription>
    <div className="how-it-works-explanation">
      <p>{copy.howBuyAndHold}</p>
      <p>{copy.howSettlement}</p>
      <p>{copy.trustedResolverDisclosure}</p>
      <p>{copy.howEstimateLimits}</p>
    </div>
    <DialogClose asChild><Button>{copy.close}</Button></DialogClose>
  </DialogContent></Dialog>;
}

const steps=[
  {index:'01',key:'Goal',title:'Every goal opens a new market',body:'Markets are born from match moments and close at their deadline or result.'},
  {index:'02',key:'Buy early',title:'Earlier entry buys more tokens',body:'Tokens are priced on a curve. The same USDC buys more tokens before the price rises.'},
  {index:'03',key:'Settle',title:'Winners share the final pool',body:"Payout depends on the resolved pool and your tokens. Positions can't be sold."},
] as const;

/** DS3.3 hub footer: three static explainer columns on the canvas (no data, no motion). */
export function HowItWorksSteps() {
  return <section className="how-steps" aria-label="How Flashpoint works">
    <ol className="how-steps-list">{steps.map(step=><li className="how-step" key={step.index}>
      <span className="how-step-key">{step.index} · {step.key}</span>
      <h3 className="how-step-title">{step.title}</h3>
      <p className="how-step-body">{step.body}</p>
    </li>)}</ol>
    <p>{copy.trustedResolverDisclosure}</p>
  </section>;
}

export function HowItWorksStrip() {
  const [dismissed,setDismissed]=useState(()=>{
    try{return localStorage.getItem(storageKey)==='1';}catch{return false;}
  });
  function dismiss(){
    try{localStorage.setItem(storageKey,'1');}catch{/* Storage is optional; the current view can still dismiss. */}
    setDismissed(true);
  }
  if(dismissed)return null;
  return <section className="how-it-works-strip" aria-label={copy.howItWorks}>
    <div className="how-it-works-intro"><p><strong>{copy.howIntro}</strong></p><p>{copy.howIntroLimit}</p></div>
    <div className="how-it-works-actions">
      <DialogTrigger asChild><Button variant="secondary">{copy.learnMore}</Button></DialogTrigger>
      <Button variant="ghost" aria-label={copy.dismissHowItWorks} onClick={dismiss}><XIcon/></Button>
    </div>
  </section>;
}
