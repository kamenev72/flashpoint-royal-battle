import {copy} from '../copy';
import {useEffect,useRef,useState} from 'react';
import type {SocialShareMetadata} from '@flashpoint/client';
import receiptArt from '/memes/comeback.svg?raw';
import {accounting,receiptCurrency,type DemoDisplayMode} from './accounting';
import {socialAmounts} from '../display/social-format';
import {shortAddress,formatUsd,formatChange} from '../display/format';
import {purchaseShareLink,type PurchaseShareCapture,type ShareDisplayContext} from './share-context';
import {Button} from '../components/ui/button';
import ds3Tokens from '../styles/tokens.css?inline';
const exportTokens=ds3Tokens.match(/:root\s*\{[^{}]*\}/)?.[0]??'';
/** Canonical public market link; never carry local API, identity or referral data. */
export function canonicalMarketLink(marketId:string,outcome:number,origin:string,declaredOutcomeIds?:readonly string[]):string {
 const base=new URL(origin);
 if(!/^[0-9a-f]{64}$/.test(marketId)||!Number.isInteger(outcome)||outcome<0||outcome>7||!['http:','https:'].includes(base.protocol)||base.origin!==origin)throw Error('Market link unavailable');
 if(declaredOutcomeIds&&(declaredOutcomeIds.length<2||declaredOutcomeIds.length>8||declaredOutcomeIds.some((id,index)=>id!==String(index))||!declaredOutcomeIds.includes(String(outcome))))throw Error('Market outcome unavailable');
 return `${base.origin}/markets/${marketId}?o=${outcome}`;
}
type MarketSharePorts=Readonly<{share?:(data:ShareData)=>Promise<void>;clipboard?:Pick<Clipboard,'writeText'>}>;
/** Invoke only from an explicit click. Cancelling native sharing has no fallback. */
export async function shareMarketLink(marketId:string,outcome:number,origin:string,ports:MarketSharePorts=navigator,declaredOutcomeIds?:readonly string[]):Promise<'shared'|'copied'|'cancelled'|'unavailable'> {
 const url=canonicalMarketLink(marketId,outcome,origin,declaredOutcomeIds);
 if(ports.share)try{await ports.share({url});return 'shared';}catch(error){if(error instanceof DOMException&&error.name==='AbortError')return 'cancelled';}
 try{if(!ports.clipboard)throw Error('Clipboard unavailable');await ports.clipboard.writeText(url);return 'copied';}catch{return 'unavailable';}
}
/** Exact financial classifier retained independently of the contextual asset. No rarity is admitted. */
export function shareVariant(metadata:SocialShareMetadata):'neutral'|'high-profit' {
 const p=metadata.position;
 return metadata.commitment==='finalized'&&metadata.coverage.complete&&metadata.coverage.origin_admitted===true
  &&p!==null&&p.wallet===metadata.wallet&&p.market===metadata.market&&p.status==='resolved'&&p.availability==='available'
  &&p.gross!==null&&p.profit!==null&&BigInt(p.gross)>0n&&BigInt(p.profit)>=BigInt(p.gross)?'high-profit':'neutral';
}
function escapeSvg(value:string):string {return value.replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&apos;'}[c]!));}
/** Semantics come only from the SDK-admitted native context, never Profit or team inference. */
function receiptCaption(metadata:SocialShareMetadata):string {
 const p=metadata.position,c=metadata.position_context;
 if(metadata.commitment!=='finalized'||!metadata.coverage.complete||metadata.coverage.origin_admitted!==true
  ||metadata.coverage.unknown_reasons.length||p===null||c===null||p.unknown_reasons.length||p.availability!=='available'||p.status!=='resolved'
  ||p.wallet!==metadata.wallet||p.market!==metadata.market||p.profit===null
  ||c.kind!=='equalizer'||c.status!=='resolved'||c.k!=='2'||c.template_id!=='1'||c.template_version!=='1'
  ||c.wallet!==p.wallet||c.market!==p.market||c.market_id!==metadata.market_id||c.period!==metadata.period
  ||c.source_id!==p.source_id||c.fixture_id!==p.fixture_id||c.selected_outcome!=='0'||c.winning_outcome!=='0')return copy.resultReceipt;
 const profit=BigInt(p.profit);
 return profit>0n?copy.calledEqualizer:profit===0n?copy.equalizerBrokeEven:copy.equalizerExpensiveEntry;
}
function lines(value:string,width:number):string[] {
 const chars=Array.from(value),result:string[]=[];for(let at=0;at<chars.length;at+=width)result.push(chars.slice(at,at+width).join(''));return result;
}
function svgText(value:string,y:number,{size=11,mono=false,width=46,leading=13,weight=400}={}):string {
 return `<text x="24" y="${y}" fill="var(--ds-ink)" font-family="${mono?'var(--ds-font-mono)':'var(--ds-font-body)'}" font-size="${size}" font-weight="${weight}">${lines(value,width).map((line,index)=>`<tspan x="24" dy="${index===0?0:leading}">${escapeSvg(line)}</tspan>`).join('')}</text>`;
}
function shortIdentity(value:string):string {return value.length>28?value.slice(0,12)+'…'+value.slice(-12):value;}
/** The selected public receipt owns both technical metadata and export consent identity. */
function receiptSnapshot(metadata:SocialShareMetadata,demoMode?:DemoDisplayMode) {
 const values=metadata.position?accounting(metadata.position,metadata.coverage.complete,demoMode):null;
 const separate=accounting(metadata.stats,metadata.coverage.complete,demoMode);
 return {wallet:metadata.wallet,market:metadata.market,market_id:metadata.market_id,period:metadata.period,
  snapshot_id:metadata.snapshot_id,as_of:metadata.as_of,as_of_unix:metadata.as_of_unix,commitment:metadata.commitment,
  profile_version:metadata.profile_version,financial_snapshot_id:metadata.financial_snapshot_id,expires_at:metadata.expires_at,referrer_target:metadata.referrer_target,
  position:metadata.position,position_context:metadata.position_context,coverage:metadata.coverage,
  currency:receiptCurrency(demoMode),formatted:values,referral_separate:separate.referralClaimable,void_separate:separate.voidVolume};
}
/** One original local SVG owner; all DTO text is escaped and private open positions are omitted. */
function financialReceiptSvg(metadata:SocialShareMetadata,demoMode?:DemoDisplayMode):string {
 const caption=receiptCaption(metadata),contextual=caption!==copy.resultReceipt,selected=receiptSnapshot(metadata,demoMode);
 const values=selected.formatted;
 const field=(label:string,value:string|undefined,y:number)=>svgText(label,y,{size:10})+svgText(value??copy.unavailable,y+15,{mono:true});
 const art=contextual?receiptArt:receiptArt.replace(/<!-- BEGIN CONTEXT ART -->[\s\S]*?<!-- END CONTEXT ART -->/,'');
 const captionRows=caption===copy.equalizerBrokeEven?['Right call.','Broke even.']:caption===copy.equalizerExpensiveEntry?['Right call.','Expensive entry.']:[caption];
 const content=`<title>${escapeSvg(caption)}</title><desc>${escapeSvg((contextual?'':'Market result · ')+metadata.title+' · '+metadata.description+' · '+copy.receiptDelivery)}</desc><metadata>${escapeSvg(JSON.stringify(selected))}</metadata>`
  +svgText(copy.testTokenBrand,29,{size:10,weight:700})+svgText(receiptCurrency(demoMode),44,{size:10})
  +captionRows.map((row,index)=>svgText(row,69+index*23,{size:20,width:28,weight:700})).join('')
  +svgText(metadata.title.slice(0,42),108,{size:10,width:42})
  +svgText(copy.roi+' '+(values?.roi??copy.unavailable),235,{size:8,mono:true,width:64,leading:10})
  +field(copy.selectedProfit,values?.profit,266)+field(copy.gross,values?.gross,306)
  +field(copy.entitlement,values?.entitlement,346)+field(copy.alreadyPaid,values?.paid,386)
  +field(copy.claimable,values?.claimable,426)+field(copy.referralSeparate,selected.referral_separate,466)
  +field(copy.voidSeparate,selected.void_separate,506)
  +svgText(copy.unknownExportCosts,568,{size:9,width:60})
  +svgText(copy.snapshot+' '+shortIdentity(metadata.snapshot_id),594,{size:9,mono:true})
  +svgText(copy.marketId+' '+shortIdentity(metadata.market_id),608,{size:9,mono:true})
  +svgText(copy.profileVersion+' '+(metadata.profile_version??'No profile')+' · '+metadata.commitment,622,{size:9,mono:true});
 return art.replace('</svg>','<style>'+exportTokens+'</style>'+content+'</svg>');
}
type CardMetadata=SocialShareMetadata|PurchaseShareCapture;
type ShareCardProps={metadata:CardMetadata;link:string;navigate?:(path:string)=>void;context?:ShareDisplayContext;demoMode?:DemoDisplayMode};
/** Display context selects presentation only; native context and explicit host modes retain the receipt. */
function isFinancialReceipt(metadata:CardMetadata,context?:ShareDisplayContext,demoMode?:DemoDisplayMode):boolean {
 if('kind' in metadata)return false;const p=metadata.position;
 return context===undefined||demoMode!==undefined||metadata.position_context!==null
  ||metadata.commitment!=='finalized'||!metadata.coverage.complete||metadata.coverage.origin_admitted!==true
  ||metadata.coverage.unknown_reasons.length>0||p===null||p.unknown_reasons.length>0||p.availability!=='available'
  ||p.wallet!==metadata.wallet||p.market!==metadata.market||(p.status!=='resolved'&&p.status!=='void');
}
/** The modern export's test-token branding is independent of the host's explicit mode. */
function exportCurrency(mode?:DemoDisplayMode):string {
 return mode===undefined?'Test USDC':receiptCurrency(mode);
}
function cardContent(metadata:CardMetadata,context?:ShareDisplayContext,demoMode?:DemoDisplayMode){
 if('kind' in metadata){const shown=metadata.context;return {purchase:true,heading:"I'm in",match:shown.match??'Flashpoint',question:shown.question,outcome:`${formatUsd(metadata.snapshot.gross)} on ${shown.outcome??'Selected outcome'}`,gross:formatUsd(metadata.snapshot.gross),profit:null,roi:null,tone:'',wallet:metadata.payer,link:purchaseShareLink(metadata),currency:exportCurrency(demoMode)};}
 const receipt=isFinancialReceipt(metadata,context,demoMode),exact=metadata.position?accounting(metadata.position,metadata.coverage.complete,demoMode):null;
 const values=receipt?exact:metadata.position?socialAmounts(metadata.position,metadata.coverage.complete):null;
 const shown=metadata.position_context===null?context:undefined;
 return {purchase:false,tone:metadata.position?.status==='resolved'?socialAmounts(metadata.position,metadata.coverage.complete).tone:'',heading:receipt?receiptCaption(metadata):'Market result',match:shown?.match??'Flashpoint',question:shown?.question??metadata.title,outcome:shown?.outcome??(metadata.position?.status==='void'?'Cancelled · full refund':'Settled position'),gross:values?.gross??copy.unavailable,profit:values?.profit??copy.unavailable,roi:metadata.position?.roi&&metadata.position.status!=='void'&&metadata.position.availability==='available'&&metadata.coverage.complete?exact!.roi:null,wallet:metadata.wallet,link:metadata.referrer_target,currency:receipt?receiptCurrency(demoMode):exportCurrency(demoMode)};
}
/** Full financial values wrap inside the modern card; presentation never truncates an exact ratio. */
function modernFinancialText(label:string,value:string,x:number,width:number,color='var(--ds-text)'):string {
 const compact=value.length>12,size=compact?18:38,y=compact?405:429;
 return `<text x="${x}" y="${y}" fill="${color}" font-family="${compact?'var(--ds-font-mono)':'var(--ds-font-body)'}" font-size="${size}" aria-label="${escapeSvg(label+': '+value)}">${(compact?lines(value,width):[value]).map((line,index)=>`<tspan x="${x}" dy="${index===0?0:20}">${escapeSvg(line)}</tspan>`).join('')}</text>`;
}
/** One export owner: the exact native receipt and the captured purchase template. */
export function shareSvg(metadata:CardMetadata,contextOrMode?:ShareDisplayContext|DemoDisplayMode,demoMode?:DemoDisplayMode):string {
 const context=typeof contextOrMode==='object'?contextOrMode:undefined,requestedMode=typeof contextOrMode==='string'?contextOrMode:demoMode;
 const mode=requestedMode==='local-rehearsal'||requestedMode==='devnet'?requestedMode:undefined;
 if(isFinancialReceipt(metadata,context,mode))return financialReceiptSvg(metadata as SocialShareMetadata,mode);
 const card=cardContent(metadata,context,mode),text=(value:string)=>escapeSvg(value.slice(0,112)),
   roiSummary=!('kind' in metadata)&&card.roi!==null&&metadata.position?.roi?formatChange(metadata.position.roi).text:null,
  tokens=exportTokens,
  resultColor=card.tone==='loss'?'var(--ds-negative)':card.tone==='gain'?'var(--ds-positive)':'var(--ds-text)';
 return `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630" role="img" aria-label="${card.purchase?"I'm in card":copy.resultCard}">
 <style>${tokens}
 text { font-family:var(--ds-font-body);font-size:var(--ds-fs-h3); }
 .card-display { font-family:var(--ds-font-display);font-style:italic;font-weight:800;font-size:var(--ds-fs-display); }
 .card-question { font-family:var(--ds-font-display);font-style:italic;font-weight:800;font-size:var(--ds-fs-h1); }
 .card-label { text-transform:uppercase;font-family:var(--ds-font-mono);font-size:var(--ds-fs-mono);letter-spacing:var(--ds-track-label); }
 .card-micro { font-family:var(--ds-font-mono);font-size:var(--ds-fs-micro);letter-spacing:var(--ds-track-micro); }
 </style>
 <rect width="1200" height="630" fill="var(--ds-canvas)"/>
 <g fill="none" stroke="var(--ds-pitch-line)" stroke-width="2"><path d="M920 0v630M920 100h280v430H920"/><circle cx="920" cy="315" r="85"/><path d="M1090 220h110v190h-110z"/></g>
 <text x="56" y="66" fill="var(--ds-text)" class="card-question">FLASHPOINT</text>
 <text x="56" y="98" fill="var(--ds-text-3)" class="card-micro">${text(card.currency.toUpperCase())} · NOT REAL MONEY</text>
 <text x="56" y="145" fill="var(--ds-text-2)" class="card-label">${text(card.match)}</text>
 <text x="56" y="214" fill="var(--ds-text)" class="card-display">${card.heading}</text>
 <text x="56" y="267" fill="var(--ds-text)" class="card-question">${text(card.question)}</text>
 <text x="56" y="318" fill="var(--ds-lava-soft)" class="card-question">${text(card.outcome)}</text>
 <text x="56" y="374" fill="var(--ds-text-2)" class="card-label">Gross entry</text>
 ${modernFinancialText('Gross',card.gross,56,24)}
 ${card.purchase?'':`<text x="410" y="374" fill="var(--ds-text-2)" class="card-label">Settled Profit</text>${modernFinancialText('Profit',card.profit!,410,24,resultColor)}${card.roi===null?'':`<text x="780" y="374" fill="var(--ds-text-2)" class="card-label">ROI${roiSummary!==null&&roiSummary.length<=12?' '+text(roiSummary):''}</text>${modernFinancialText('ROI',card.roi,780,44,resultColor)}`}`}
 <path d="M56 457h1088" stroke="var(--ds-divider)"/><text x="56" y="491" fill="var(--ds-text-3)" class="card-label">Shared by ${text(shortAddress(card.wallet))} · ${text(card.currency)}</text>
 <a href="${escapeSvg(card.link)}"><path d="M68 526h430l-12 56H56z" fill="var(--ds-lava)"/><text x="85" y="560" fill="var(--ds-ink)" class="card-label">OPEN MARKET · REFERRAL INCLUDED</text></a></svg>`;
}
export function ShareCard(props:ShareCardProps) {
 const {metadata,link,context,demoMode}=props,mode=demoMode==='local-rehearsal'||demoMode==='devnet'?demoMode:undefined,source=shareSvg(metadata,context,mode);
 // A changed export is a new consent lifetime, including a later return to the same market.
 const scope=JSON.stringify([source,link,'kind' in metadata?[metadata.id,metadata.scope,metadata.reviewFingerprint,metadata.messageSha256]:receiptSnapshot(metadata,mode),mode??null]);
 const lifetime=useRef({scope,revision:0});if(lifetime.current.scope!==scope)lifetime.current={scope,revision:lifetime.current.revision+1};
 return <ShareCardExport key={scope} {...props} demoMode={mode} source={source} lifetime={lifetime} scopeRevision={lifetime.current.revision}/>;
}
function ShareCardExport({metadata,link,navigate,context,demoMode,source,lifetime,scopeRevision}:ShareCardProps&{source:string;lifetime:{current:{scope:string;revision:number}};scopeRevision:number}) {
 const [voluntary,setVoluntary]=useState(false),[copyState,setCopyState]=useState<'idle'|'copied'|'fallback'>('idle'),[pngBusy,setPngBusy]=useState(false),[exportError,setExportError]=useState(false);
 const fallback=useRef<HTMLInputElement>(null),permission=useRef(false),exportGeneration=useRef(0);permission.current=voluntary;
 useEffect(()=>()=>{permission.current=false;exportGeneration.current++;},[]);
 const card=cardContent(metadata,context,demoMode),svg='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(source),absolute=new URL(link,location.origin).href;
 const financial='kind' in metadata?null:metadata,values=financial?.position?accounting(financial.position,financial.coverage.complete,demoMode):null,separate=financial?accounting(financial.stats,financial.coverage.complete,demoMode):null;
 const receipt=isFinancialReceipt(metadata,context,demoMode);
 const width=receipt?360:1200,height=receipt?640:630;
 const intent='https://x.com/intent/post?'+new URLSearchParams({text:`${card.heading}: ${card.outcome} — ${card.question} · ${card.currency}`,url:absolute});
 async function copyLink(){try{if(!navigator.clipboard)throw Error('Clipboard unavailable');await navigator.clipboard.writeText(absolute);setCopyState('copied');}catch{setCopyState('fallback');queueMicrotask(()=>{fallback.current?.focus();fallback.current?.select();});}}
 async function downloadPng(){
  if(!permission.current||pngBusy)return;const captured=exportGeneration.current,eligible=()=>permission.current&&captured===exportGeneration.current&&lifetime.current.revision===scopeRevision;setPngBusy(true);setExportError(false);
  try{const image=new Image();image.src=svg;await image.decode();if(!eligible())return;
   const canvas=document.createElement('canvas');canvas.width=width;canvas.height=height;const paint=canvas.getContext('2d');if(!paint)throw Error('Canvas unavailable');paint.drawImage(image,0,0);
   const blob=await new Promise<Blob>((resolve,reject)=>canvas.toBlob(value=>value?resolve(value):reject(Error('PNG unavailable')),'image/png'));if(!eligible())return;
   const url=URL.createObjectURL(blob),anchor=document.createElement('a');anchor.href=url;anchor.download='flashpoint-card.png';anchor.click();setTimeout(()=>URL.revokeObjectURL(url),0);
  }catch{setExportError(true);}finally{setPngBusy(false);}
 }
 return <section className="social-share" aria-label={card.purchase?"I'm in card":copy.resultCard}><h2>{card.purchase?"I'm in":copy.resultCard}</h2><p>{copy.voluntaryExport}</p>
  <p>{card.match}</p><p>{card.question}</p>{!card.purchase&&<p>{card.heading}</p>}<p>{card.outcome}</p><p>{card.currency}</p>
  <img src={svg} alt={card.purchase?"I'm in card":copy.resultCard} width={width} height={height} style={{maxWidth:receipt?360:undefined}}/>
  {receipt&&!card.purchase&&<p>{copy.receiptDelivery}</p>}
  <label><input type="checkbox" checked={voluntary} onChange={e=>{permission.current=e.target.checked;exportGeneration.current++;setVoluntary(e.target.checked);}}/>{copy.exportConsent}</label>
  <div className="share-actions">{voluntary&&<><a download={`flashpoint-${'kind' in metadata?metadata.marketId:metadata.market_id}.svg`} href={svg}>{copy.downloadSvg}</a><Button variant="primary" disabled={pngBusy} onClick={()=>void downloadPng()}>{pngBusy?'Making PNG…':'Download PNG'}</Button></>}
   <Button onClick={()=>void copyLink()}>Copy link</Button><a href={intent} target="_blank" rel="noopener noreferrer">Post on X</a>
   <a href={link} onClick={e=>{if(navigate&&!e.ctrlKey&&!e.metaKey&&!e.shiftKey&&!e.altKey&&e.button===0){e.preventDefault();navigate(link);}}}>{copy.marketReferralLink}</a>
  </div>{copyState==='copied'&&<p role="status">Link copied</p>}{copyState==='fallback'&&<label>Copy this link<input ref={fallback} value={absolute} readOnly onFocus={e=>e.target.select()}/></label>}{exportError&&<p role="alert">Could not export the image. Try again.</p>}
  {financial&&<details><summary>Card breakdown</summary><p>{financial.title}</p><p>{financial.description}</p>
   <dl>{([[copy.selectedProfit,values?.profit],[copy.gross,values?.gross],[copy.exactRoi,values?.roi],[copy.entitlement,values?.entitlement],[copy.alreadyPaid,values?.paid],[copy.claimable,values?.claimable]] as const).map(([label,value])=><div key={label}><dt>{label}</dt><dd>{value??copy.unavailable}</dd></div>)}</dl>
   <p>{copy.referralSeparate} {separate?.referralClaimable??copy.unavailable}</p><p>{copy.voidSeparate} {separate?.voidVolume??copy.unavailable}</p><p>{copy.unknownExportCosts}</p><p>{copy.snapshot} {financial.snapshot_id} · {copy.marketId} {financial.market_id} · {copy.profileVersion} {financial.profile_version??'No profile'}</p></details>}
 </section>;
}
