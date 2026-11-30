import type {ReactNode} from 'react';
import type {MarketsProjection,NativeTermsInput} from '@flashpoint/client';
import type {MarketDisplay} from '../display/teams';
import type {MarketEconomics} from '../markets/market-economics';
import {formatUsd,minuteLabel} from '../display/format';
import {Badge} from '../components/ui/badge';
import {InfoIcon} from '../components/icons';
/** Same explanation copy as the "In this match" list (markets/match-markets.tsx). */
const VOID_NOTE='The market was cancelled (VOID): every entry is refunded in full. Refunds are separate from winning profit and multiples.';
type Observed=MarketsProjection['markets'][number]['observed'];
const grouped=(value:string)=>value.replace(/\B(?=(\d{3})+(?!\d))/g,',');
/** Opening context comes only from verified immutable terms: birth score and opening clock. */
export function openingLabel(row:NativeTermsInput,display:MarketDisplay|undefined):string|null {
 if(!display?.verified)return null;
 const terms=row.original_terms,score=terms.observed_birth_score;
 if(!Array.isArray(score)||score.length!==2||score.some(value=>!Number.isInteger(value)||value<0))return null;
 const period=terms.question.period===1?'first_half':terms.question.period===2?'second_half':null;
 const minute=period?minuteLabel(terms.opening_clock_ms,period):null;
 return `Opened at ${score[0]}–${score[1]}${minute&&minute.endsWith('′')?` · ${minute}`:''}`;
}
/** DS3.3 MarketQuestion: the page's only h1 with its verified opening label and status meta. */
export function MarketQuestion({row,display,observed,economics,archive,shareSlot,answerIndex}:{row:NativeTermsInput;display?:MarketDisplay;observed?:Observed;economics?:MarketEconomics|null;archive:boolean;shareSlot?:ReactNode;answerIndex?:number|null}){
 const question=display?.question??'Awaiting verification';
 const winner=display?.outcomes.find(o=>o.index===observed?.winning_outcome)?.label;
 const status=observed?.status;
 const opened=openingLabel(row,display);
 // Archive data never shows the lava 'Open' accent: the Archive badge alone states it (matches the timeline lane status).
 const badge=status==='open'?(archive?null:<Badge variant="accent" className="market-question-badge" data-state="open">Open</Badge>):status==='paused'?<Badge status="paused" className="market-question-badge"/>:status==='resolved'?<Badge status="resolved" className="market-question-badge"/>:status==='void'?<Badge status="void" className="market-question-badge"/>:<Badge className="market-question-badge">Status unknown</Badge>;
 const pool=economics?(economics.reserveR===0n?<span>No buys yet</span>:<><span>Pool <b>{formatUsd(economics.reserveR).replace(/^\$/,'')}</b> USDC</span><span>{grouped(economics.buyCount.toString())} buys</span></>):null;
 return <article className="market-question" aria-label={question} aria-current="true">
  {opened&&<p className="market-question-origin">{opened}</p>}
  <h1 id={`question-${row.market_id}`}>{question}</h1>
  <div className="market-question-meta">
   {badge}{archive&&<Badge className="market-question-badge market-question-archive">Archive</Badge>}
   <p className="market-question-facts">{pool}{display?.verified&&(row.original_terms.question.period===1||row.original_terms.question.period===2)&&<span className="market-deadline">closes at {row.original_terms.question.period===1?'HT':'FT'}</span>}{observed&&<span className="market-round">Round {grouped(observed.epoch)}</span>}</p>
   {shareSlot&&<div className="market-question-tools">{shareSlot}</div>}
  </div>
  {status==='paused'&&(answerIndex!=null&&display?.outcomes[answerIndex]?<p className="market-question-state" data-state="paused">Answer known: {display.outcomes[answerIndex]!.label} — buying closed · settles at {row.original_terms.question.period===1?'HT':'FT'}</p>:<p className="market-question-state" data-state="paused">Goal under review — buying paused. Your amount is kept.</p>)}
  {status==='resolved'&&<p className="market-question-state" data-state="resolved">Settled: {winner??'The winning outcome'} won</p>}
  {status==='void'&&<p className="market-question-state" data-state="void"><span>Cancelled — full refund</span><button type="button" className="market-question-info" title={VOID_NOTE} aria-label="About cancelled markets" aria-describedby={`void-note-${row.market_id}`}><InfoIcon aria-hidden="true"/></button><span id={`void-note-${row.market_id}`} className="ui-visually-hidden">{VOID_NOTE}</span></p>}
 </article>;
}
