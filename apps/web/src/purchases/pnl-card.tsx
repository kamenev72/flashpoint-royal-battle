/* Share P&L card (DS3 Night Match). Drawn on a Canvas 2D surface so the dialog preview IS the export.
   Colours and font stacks are read from tokens.css at draw time (ds3-governance: no raw colours in source). */
import {useCallback,useEffect,useRef,useState,type RefObject} from 'react';
import {Dialog} from 'radix-ui';
import {Button} from '../components/ui/button';
import {bareMinute} from '../display/tokens';
import {formatMultiple,formatRoiPercent} from '../display/roi-display';
import '../styles/ds35-pnl.css';

export type PnlEntry=Readonly<{minute:string;paidMicro:bigint}>;
export type PnlResult=Readonly<{
 question:string;match:string;side:string;paidMicro:bigint;payoutMicro:bigint;entries:readonly PnlEntry[];settledLabel:string;
 /** Optional guard from the decided card; anything other than 'won' never gets a share button. */
 kind?:'won'|'lost'|'void';
}>;
export type PnlTier='normal'|'high'|'ultra';

const MICRO=1_000_000n,BPS=10_000n;
/** Tier thresholds in basis points of the payout multiple (3× / 10×). */
export const PNL_TIER_HIGH_BPS=30_000n,PNL_TIER_ULTRA_BPS=100_000n;
export const CARD_W=1200,CARD_H=675;
export const HONESTY='MODEL · scripted replay · TEST USDC · not real money';

/** bigint = multiple in basis points (142000n = ×14.2); number = the multiple itself (14.2). */
export function pnlTier(multiple:bigint|number):PnlTier {
 const bps=typeof multiple==='bigint'?multiple:Number.isFinite(multiple)?BigInt(Math.floor(multiple*10_000)):0n;
 return bps>=PNL_TIER_ULTRA_BPS?'ultra':bps>=PNL_TIER_HIGH_BPS?'high':'normal';
}
const grouped=(value:bigint)=>value.toString().replace(/\B(?=(\d{3})+(?!\d))/g,',');
/** Exact micro-USDC → 2 decimals, half-up like the position card's `cents` (operator sees one number); U+2212 minus for negatives. */
export function truncUsd(micro:bigint,signed=false):string {
 const abs=micro<0n?-micro:micro,cents=(abs+5_000n)/10_000n;
 const text=`${grouped(cents/100n)}.${(cents%100n).toString().padStart(2,'0')}`;
 return micro<0n?`−${text}`:signed?`+${text}`:text;
}
export type PnlFigures=Readonly<{multipleBps:bigint;profitMicro:bigint;roiBps:bigint;tier:PnlTier;multipleLabel:string;roiLabel:string;paid:string;payout:string;profit:string}>;
/** FP-060 step 6: the card label never reads at a tier threshold (×3.00, ×10.0) that the tier itself denies. Just below a
 *  threshold (2.995× ≤ m < 3×, 9.995× ≤ m < 10×) the half-up label would round onto it, so it is truncated there instead
 *  ("×2.99", "×9.99"); everywhere else it is the shared `formatMultiple`. */
function cardMultiple(payout:bigint,paid:bigint):string {
 if(paid>0n&&payout>=0n)for(const threshold of [PNL_TIER_HIGH_BPS,PNL_TIER_ULTRA_BPS]){
  const hundredths=threshold/100n;
  if(payout*BPS<threshold*paid&&(payout*200n+paid)/(paid*2n)>=hundredths){const below=hundredths-1n;return `×${below/100n}.${(below%100n).toString().padStart(2,'0')}`;}
 }
 return formatMultiple(payout,paid);
}
/** Exact BigInt math: profit = payout − paid. The labels use the one display rule of `display/roi-display.ts` (half-up on
 *  the exact payout ÷ paid and profit ÷ paid), so the card reads exactly like the decided position card ("×4.72", "+372%").
 *  `multipleBps`/`roiBps` stay truncated and only pick the tier: a card never claims ×10+ below an exact 10×. */
export function pnlFigures(result:Pick<PnlResult,'paidMicro'|'payoutMicro'>):PnlFigures {
 const {paidMicro:paid,payoutMicro:payout}=result,profit=payout-paid;
 const multipleBps=paid>0n?payout*BPS/paid:0n,roiBps=paid>0n?profit*BPS/paid:0n;
 return {multipleBps,profitMicro:profit,roiBps,tier:pnlTier(multipleBps),multipleLabel:cardMultiple(payout,paid),roiLabel:formatRoiPercent(profit,paid),paid:truncUsd(paid),payout:truncUsd(payout),profit:truncUsd(profit,true)};
}
/** A multiple given in basis points, by the shared rule (`formatMultiple`). */
export function multipleText(bps:bigint):string {return formatMultiple(bps,BPS);}
/** An ROI given in basis points, by the shared rule (`formatRoiPercent`). */
export function roiText(bps:bigint):string {return formatRoiPercent(bps,BPS);}
/** Only WON positions with strictly positive profit are shareable; lost/void/refund never are. */
export function isShareable(result:PnlResult|null|undefined):result is PnlResult {
 return !!result&&(result.kind===undefined||result.kind==='won')&&result.paidMicro>0n&&result.payoutMicro>result.paidMicro;
}
export function pnlSummary(result:PnlResult):string {
 const f=pnlFigures(result),entries=result.entries.map(entry=>bareMinute(entry.minute)).join(', ');
 return `P&L card: ${result.side} won ${f.multipleLabel} (${f.roiLabel}) on “${result.question}” — ${result.match}. Paid ${f.paid}, payout ${f.payout}, profit ${f.profit} TEST USDC.${entries?` Entries ${entries}.`:''} Settled ${result.settledLabel}. ${HONESTY}.`;
}

/* ── Canvas drawing ─────────────────────────────────────────────────────────── */
type Palette=Record<'canvas'|'panel'|'raised'|'band'|'divider'|'text'|'text2'|'text3'|'ink'|'lava'|'lavaSoft'|'star'|'amber'|'spark'|'positive'|'glow',string>;
type Fonts=Record<'display'|'body'|'mono',string>;
const TOKEN:Record<keyof Palette,string>={canvas:'--ds-canvas',panel:'--ds-panel',raised:'--ds-raised',band:'--ds-band',divider:'--ds-divider',text:'--ds-text',text2:'--ds-text-2',text3:'--ds-text-3',ink:'--ds-ink',lava:'--ds-lava',lavaSoft:'--ds-lava-soft',star:'--ds-star',amber:'--ds-warning',spark:'--ds-spark-core',positive:'--ds-positive',glow:'--ds-glow'};
function readTheme(element:Element):{palette:Palette;fonts:Fonts} {
 const style=getComputedStyle(element),read=(name:string,fallback:string)=>style.getPropertyValue(name).trim()||fallback;
 const palette=Object.fromEntries(Object.entries(TOKEN).map(([key,name])=>[key,read(name,'canvastext')])) as Palette;
 return {palette,fonts:{display:read('--ds-font-display','"Barlow Condensed",sans-serif'),body:read('--ds-font-body','"Barlow",sans-serif'),mono:read('--ds-font-mono','"JetBrains Mono",monospace')}};
}
/** Waits for the three self-hosted families (exact names from tokens.css); never blocks longer than 1.5 s. */
async function fontsReady():Promise<void> {
 const set=typeof document!=='undefined'?document.fonts:undefined;
 if(!set)return;
 const loads=['italic 800 64px "Barlow Condensed"','italic 700 32px "Barlow Condensed"','600 32px "Barlow"','500 20px "Barlow"','600 32px "JetBrains Mono"','500 16px "JetBrains Mono"'].map(spec=>set.load(spec).catch(()=>[]));
 await Promise.race([Promise.all(loads).then(()=>set.ready),new Promise(resolve=>setTimeout(resolve,1500))]);
}
/** Brand mark (same file BrandMark uses), same origin. Resolves null when Image/decode is unavailable (jsdom) or the load fails. */
const BRAND_MARK_SRC='/brand/flashpoint-f-lava.png';
let brandMarkLoad:Promise<HTMLImageElement|null>|null=null;
function brandMark():Promise<HTMLImageElement|null> {
 if(typeof Image==='undefined')return Promise.resolve(null);
 brandMarkLoad??=new Promise<HTMLImageElement|null>(resolve=>{
  try{
   const image=new Image();
   if(typeof image.decode!=='function'){resolve(null);return;}
   image.src=BRAND_MARK_SRC;
   void Promise.race([image.decode().then(()=>image.naturalWidth>0&&image.naturalHeight>0?image:null,()=>null),new Promise<null>(done=>setTimeout(()=>done(null),1500))]).then(resolve);
  }catch{resolve(null);}
 }).then(image=>{if(!image)brandMarkLoad=null;return image;});
 return brandMarkLoad;
}
const SLANT=0.2126; // tan(12°) = --ds-slant-tan
function parallelogram(ctx:CanvasRenderingContext2D,x:number,y:number,w:number,h:number) {
 const off=h*SLANT;ctx.beginPath();ctx.moveTo(x+off,y);ctx.lineTo(x+w+off,y);ctx.lineTo(x+w,y+h);ctx.lineTo(x,y+h);ctx.closePath();
}
function ellipsize(ctx:CanvasRenderingContext2D,text:string,max:number):string {
 if(ctx.measureText(text).width<=max)return text;
 let low=0,high=text.length;
 while(low<high){const mid=(low+high+1)>>1;if(ctx.measureText(text.slice(0,mid)+'…').width<=max)low=mid;else high=mid-1;}
 return text.slice(0,low).trimEnd()+'…';
}
function wrap(ctx:CanvasRenderingContext2D,text:string,max:number,lines:number):string[] {
 const words=text.split(/\s+/).filter(Boolean),out:string[]=[];let line='';
 for(let index=0;index<words.length;index++){
  const next=line?`${line} ${words[index]}`:words[index]!;
  if(ctx.measureText(next).width<=max||!line){line=next;continue;}
  if(out.length===lines-1){out.push(ellipsize(ctx,`${line} ${words.slice(index).join(' ')}`,max));return out;}
  out.push(line);line=words[index]!;
 }
 if(line)out.push(ellipsize(ctx,line,max));
 return out;
}
function speedLines(ctx:CanvasRenderingContext2D,color:string,count:number,alpha:number) {
 ctx.save();ctx.strokeStyle=color;ctx.lineCap='butt';
 for(let index=0;index<count;index++){
  const x=520+index*(640/count),len=180+((index*97)%5)*70,y=40+((index*53)%7)*70,w=2+(index%3)*2;
  ctx.globalAlpha=alpha*(0.5+((index*31)%5)/8);ctx.lineWidth=w;
  ctx.beginPath();ctx.moveTo(x+len*SLANT,y);ctx.lineTo(x,y+len);ctx.stroke();
 }
 ctx.restore();
}
function label(ctx:CanvasRenderingContext2D,fonts:Fonts,color:string,text:string,x:number,y:number,align:CanvasTextAlign='left',size=17) {
 ctx.font=`500 ${size}px ${fonts.mono}`;ctx.fillStyle=color;ctx.textAlign=align;
 if('letterSpacing' in ctx)(ctx as CanvasRenderingContext2D&{letterSpacing:string}).letterSpacing='2px';
 ctx.fillText(text.toUpperCase(),x,y);
 if('letterSpacing' in ctx)(ctx as CanvasRenderingContext2D&{letterSpacing:string}).letterSpacing='0px';
 ctx.textAlign='left';
}

/** Draws the 1200×675 card at `scale` device pixels per CSS pixel. Returns false when no 2D context (jsdom). */
export function drawPnlCard(canvas:HTMLCanvasElement,result:PnlResult,scale:number,mark:HTMLImageElement|null=null):boolean {
 const ctx=canvas.getContext('2d');
 if(!ctx)return false;
 const {palette:c,fonts}=readTheme(canvas),f=pnlFigures(result),tier=f.tier,PAD=64;
 canvas.width=Math.round(CARD_W*scale);canvas.height=Math.round(CARD_H*scale);
 ctx.setTransform(scale,0,0,scale,0,0);ctx.textBaseline='alphabetic';
 // Base
 ctx.fillStyle=c.canvas;ctx.fillRect(0,0,CARD_W,CARD_H);
 const wash=ctx.createLinearGradient(0,0,CARD_W,CARD_H);wash.addColorStop(0,c.panel);wash.addColorStop(1,c.canvas);
 ctx.fillStyle=wash;ctx.fillRect(0,0,CARD_W,CARD_H);
 if(tier!=='normal'){
  const glow=ctx.createRadialGradient(330,430,10,330,430,520);glow.addColorStop(0,tier==='ultra'?c.lava:c.glow);glow.addColorStop(1,c.canvas);
  ctx.save();ctx.globalAlpha=tier==='ultra'?0.28:0.5;ctx.fillStyle=glow;ctx.fillRect(0,0,CARD_W,CARD_H);ctx.restore();
  speedLines(ctx,tier==='ultra'?c.amber:c.lava,tier==='ultra'?22:14,tier==='ultra'?0.16:0.12);
 }
 // Frame
 if(tier==='normal'){ctx.strokeStyle=c.divider;ctx.lineWidth=2;ctx.strokeRect(1,1,CARD_W-2,CARD_H-2);}
 else if(tier==='high'){ctx.strokeStyle=c.lava;ctx.lineWidth=4;ctx.strokeRect(2,2,CARD_W-4,CARD_H-4);ctx.fillStyle=c.lava;ctx.fillRect(0,0,10,CARD_H);}
 else{
  const border=ctx.createLinearGradient(0,0,CARD_W,CARD_H);border.addColorStop(0,c.lava);border.addColorStop(0.45,c.star);border.addColorStop(0.7,c.amber);border.addColorStop(1,c.lava);
  ctx.strokeStyle=border;ctx.lineWidth=12;ctx.strokeRect(6,6,CARD_W-12,CARD_H-12);
 }
 // Header: brand mark PNG (~56px tall, aspect kept) + wordmark (left), match line (right). No mark → wordmark only.
 const top=92;let wordX=PAD;
 if(mark&&mark.naturalWidth>0&&mark.naturalHeight>0){const h=56,w=h*mark.naturalWidth/mark.naturalHeight;ctx.drawImage(mark,PAD,top-44,w,h);wordX=PAD+w+14;}
 ctx.font=`italic 800 40px ${fonts.display}`;ctx.fillStyle=c.text;ctx.fillText('FLASHPOINT',wordX,top);
 ctx.font=`italic 700 34px ${fonts.display}`;ctx.fillStyle=c.text2;ctx.textAlign='right';
 ctx.fillText(ellipsize(ctx,result.match.toUpperCase(),560),CARD_W-PAD,top);ctx.textAlign='left';
 ctx.fillStyle=c.divider;ctx.fillRect(PAD,top+26,CARD_W-PAD*2,2);
 // Question (≤2 lines)
 ctx.font=`600 34px ${fonts.body}`;ctx.fillStyle=c.text;
 const lines=wrap(ctx,result.question,CARD_W-PAD*2,2);
 lines.forEach((line,index)=>ctx.fillText(line,PAD,top+80+index*42));
 // Chips: BOUGHT side · WON stamp · entry → settle
 const chipY=top+80+lines.length*42+8;
 ctx.font=`600 22px ${fonts.body}`;
 const side=`BOUGHT ${result.side.toUpperCase()}`,sideW=ctx.measureText(side).width+36;
 parallelogram(ctx,PAD,chipY,sideW,40);ctx.strokeStyle=c.text3;ctx.lineWidth=2;ctx.stroke();
 ctx.fillStyle=c.text;ctx.fillText(side,PAD+20,chipY+28);
 ctx.font=`italic 800 30px ${fonts.display}`;
 const wonX=PAD+sideW+20,wonW=ctx.measureText('WON').width+40;
 parallelogram(ctx,wonX,chipY,wonW,40);ctx.fillStyle=c.positive;ctx.fill();
 ctx.fillStyle=c.ink;ctx.fillText('WON',wonX+22,chipY+31);
 const minutes=result.entries.map(entry=>bareMinute(entry.minute)).join(' · ');
 label(ctx,fonts,c.text2,`${minutes?`In at ${minutes}  →  `:''}Settled ${result.settledLabel}`,wonX+wonW+28,chipY+27,'left',18);
 // Hero multiple (left column)
 const heroSize=tier==='ultra'?236:tier==='high'?212:196,heroBase=568;
 ctx.font=`italic 800 ${heroSize}px ${fonts.display}`;
 const heroW=ctx.measureText(f.multipleLabel).width;
 label(ctx,fonts,c.text3,'Payout multiple',PAD,heroBase-heroSize*0.74-14);
 ctx.save();ctx.font=`italic 800 ${heroSize}px ${fonts.display}`;
 if(tier==='ultra'){
  const fill=ctx.createLinearGradient(PAD,heroBase-heroSize*0.7,PAD+heroW,heroBase);fill.addColorStop(0,c.spark);fill.addColorStop(0.5,c.star);fill.addColorStop(1,c.lava);
  ctx.shadowColor=c.glow;ctx.shadowBlur=60;ctx.fillStyle=fill;
 }else ctx.fillStyle=tier==='high'?c.lavaSoft:c.text;
 ctx.fillText(f.multipleLabel,PAD-4,heroBase);
 if(tier==='ultra'){ctx.shadowBlur=24;ctx.fillText(f.multipleLabel,PAD-4,heroBase);}
 ctx.restore();
 if(tier==='ultra'){
  ctx.font=`italic 800 30px ${fonts.display}`;const badge='×10+',bw=ctx.measureText(badge).width+32,bx=PAD+heroW+8,by=heroBase-heroSize*0.72;
  parallelogram(ctx,bx,by,bw,40);ctx.fillStyle=c.amber;ctx.fill();ctx.fillStyle=c.ink;ctx.fillText(badge,bx+18,by+31);
 }
 // ROI under/next to hero
 ctx.font=`italic 800 60px ${fonts.display}`;ctx.fillStyle=c.positive;
 const roiX=PAD+heroW+24,roiFits=roiX+ctx.measureText(f.roiLabel).width<=720;
 if(roiFits){label(ctx,fonts,c.text3,'ROI',roiX,heroBase-62);ctx.font=`italic 800 60px ${fonts.display}`;ctx.fillStyle=c.positive;ctx.fillText(f.roiLabel,roiX,heroBase);}
 else{ctx.font=`italic 800 44px ${fonts.display}`;ctx.fillStyle=c.positive;ctx.textAlign='right';ctx.fillText(`ROI ${f.roiLabel}`,720,heroBase-heroSize*0.74-12);ctx.textAlign='left';}
 // Paid → Payout → Profit (right column)
 const colX=780,colR=CARD_W-PAD,rowsTop=Math.max(chipY+84,330),rowH=(heroBase-rowsTop)/3;
 ctx.fillStyle=c.raised;ctx.globalAlpha=0.6;ctx.fillRect(colX-24,rowsTop-16,colR-colX+48,heroBase-rowsTop+36);ctx.globalAlpha=1;
 label(ctx,fonts,c.text3,'TEST USDC',colR,rowsTop+8,'right',15);
 const rows:[string,string,string][]=[['Paid',f.paid,c.text],['Payout',f.payout,c.text],['Profit',f.profit,c.positive]];
 rows.forEach(([name,value,color],index)=>{
  const base=rowsTop+(index+1)*rowH;
  if(index>0){ctx.fillStyle=c.divider;ctx.fillRect(colX,base-rowH+8,colR-colX,1);}
  label(ctx,fonts,c.text2,`${index===0?'':'→ '}${name}`,colX,base-6,'left',17);
  ctx.font=`600 ${index===2?40:34}px ${fonts.mono}`;ctx.fillStyle=color;ctx.textAlign='right';
  ctx.fillText(ellipsize(ctx,value,colR-colX-140),colR,base-4);ctx.textAlign='left';
 });
 // Honesty footer (mandatory)
 const footY=CARD_H-56;
 ctx.fillStyle=c.band;ctx.fillRect(tier==='ultra'?12:tier==='high'?10:2,footY,CARD_W-(tier==='ultra'?24:tier==='high'?14:4),tier==='ultra'?44:tier==='high'?52:54);
 ctx.fillStyle=c.lava;ctx.fillRect(PAD,footY+20,10,10);
 label(ctx,fonts,c.text2,HONESTY,PAD+24,footY+32,'left',17);
 label(ctx,fonts,c.text3,tier==='ultra'?'Ultra call':tier==='high'?'Big call':'Called it',colR,footY+32,'right',17);
 return true;
}

/* ── React ─────────────────────────────────────────────────────────────────── */
const exportScale=()=>Math.min(3,Math.max(2,typeof window!=='undefined'?window.devicePixelRatio||1:1));
const toBlob=(canvas:HTMLCanvasElement)=>new Promise<Blob>((resolve,reject)=>{
 if(typeof canvas.toBlob!=='function'){reject(new Error('toBlob unavailable'));return;}
 canvas.toBlob(blob=>blob?resolve(blob):reject(new Error('empty PNG')),'image/png');
});
const fileName=(result:PnlResult)=>`flashpoint-pnl-${pnlFigures(result).multipleLabel.replace('×','x').replace(/[^\w.]/g,'')}.png`;

/** The card surface. Canvas in the dialog is the export source (preview = export). */
export function PnlCardCanvas({result,canvasRef}:{result:PnlResult;canvasRef?:RefObject<HTMLCanvasElement|null>}) {
 const own=useRef<HTMLCanvasElement|null>(null),ref=canvasRef??own,f=pnlFigures(result);
 const [ready,setReady]=useState(false);
 useEffect(()=>{
  let live=true;const canvas=ref.current;if(!canvas)return;
  setReady(false);
  void Promise.all([fontsReady(),brandMark()]).then(([,mark])=>{if(live&&drawPnlCard(canvas,result,exportScale(),mark))setReady(true);});
  return ()=>{live=false;};
 },[result,ref]);
 return <canvas ref={ref} className="ds35-pnl-canvas" data-tier={f.tier} data-ready={ready?'':undefined} width={CARD_W} height={CARD_H} role="img" aria-label={pnlSummary(result)}/>;
}

/** Compact "Share P&L" trigger + dialog. Renders nothing unless the position WON with profit > 0. */
export function SharePnlButton({result,className='',size}:{result:PnlResult|null|undefined;className?:string;size?:'compact'}) {
 const [open,setOpen]=useState(false),[status,setStatus]=useState<string|null>(null);
 const canvasRef=useRef<HTMLCanvasElement|null>(null);
 const download=useCallback(async()=>{
  const canvas=canvasRef.current;if(!canvas||!result)return;
  try{
   const url=URL.createObjectURL(await toBlob(canvas)),link=document.createElement('a');
   link.href=url;link.download=fileName(result);document.body.appendChild(link);link.click();link.remove();
   setTimeout(()=>URL.revokeObjectURL(url),1000);setStatus('PNG downloaded');
  }catch{setStatus('Download unavailable in this browser');}
 },[result]);
 const copy=useCallback(async()=>{
  const canvas=canvasRef.current;
  try{
   if(!canvas||typeof ClipboardItem==='undefined'||!navigator.clipboard?.write)throw new Error('unsupported');
   // Promise-valued item keeps the user gesture alive in Safari.
   await navigator.clipboard.write([new ClipboardItem({'image/png':toBlob(canvas)})]);
   setStatus('Image copied');
  }catch{setStatus('Copy not supported — use Download');}
 },[]);
 if(!isShareable(result))return null;
 const f=pnlFigures(result);
 return <Dialog.Root open={open} onOpenChange={next=>{setOpen(next);if(!next)setStatus(null);}}>
  <Dialog.Trigger asChild><button type="button" className={`ds35-pnl-share ${className}`} data-tier={f.tier} data-size={size} aria-label={`Share P&L card, ${f.multipleLabel} ${f.roiLabel}`}><span aria-hidden="true" className="ds35-pnl-share-icon">↗</span>Share P&amp;L</button></Dialog.Trigger>
  <Dialog.Portal>
   <Dialog.Overlay className="ds35-pnl-overlay"/>
   <Dialog.Content className="ds35-pnl-dialog" data-tier={f.tier}>
    <header className="ds35-pnl-head">
     <Dialog.Title className="ds35-pnl-title">Share your P&amp;L</Dialog.Title>
     <Dialog.Close asChild><button type="button" className="ds35-pnl-close" aria-label="Close share dialog">×</button></Dialog.Close>
    </header>
    <Dialog.Description className="ds35-pnl-note">1200×675 image for X and Telegram. {HONESTY}.</Dialog.Description>
    <div className="ds35-pnl-frame"><PnlCardCanvas result={result} canvasRef={canvasRef}/></div>
    <div className="ds35-pnl-actions">
     <Button variant="primary" onClick={()=>void download()}>Download PNG</Button>
     <Button variant="secondary" onClick={()=>void copy()}>Copy image</Button>
     <p className="ds35-pnl-status" role="status" aria-live="polite">{status}</p>
    </div>
   </Dialog.Content>
  </Dialog.Portal>
 </Dialog.Root>;
}
