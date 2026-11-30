import {useState,type CSSProperties,type ReactNode} from 'react';
import {createRoot} from 'react-dom/client';
import {Button} from '../../src/components/ui/button';
import {Chip} from '../../src/components/ui/chip';
import {Badge} from '../../src/components/ui/badge';
import {ToggleGroup,ToggleGroupItem} from '../../src/components/ui/toggle-group';
import {Tabs,TabsList,TabsTrigger,TabsContent} from '../../src/components/ui/tabs';
import {Dialog,DialogTrigger,DialogContent,DialogTitle,DialogDescription,DialogClose} from '../../src/components/ui/dialog';
import {TooltipProvider,Tooltip,TooltipTrigger,TooltipContent} from '../../src/components/ui/tooltip';
import {ToastProvider,Toast,ToastTitle,ToastClose,ToastViewport} from '../../src/components/ui/toast';
import {SlantBar} from '../../src/components/ui/slant-bar';
import {CountUp} from '../../src/components/ui/count-up';
import {BrandMark} from '../../src/components/brand/brand-mark';
import {Star4} from '../../src/components/brand/motifs';
import {DataState} from '../../src/components/data-state';
import {InfoIcon} from '../../src/components/icons';
import {ScoreChangeModelPreview} from '../../src/home/live-hub';
import tokens from '../../src/styles/tokens.css?raw';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';
const declarations=[...tokens.split(':root {')[1]!.split('\n}')[0]!.matchAll(/(--ds-[\w-]+)\s*:\s*([^;]+);/g)].map(m=>({name:m[1]!,value:m[2]!.trim()}));
const colors=declarations.filter(item=>/^#|^rgba?\(/.test(item.value));
const rgb=(hex:string)=>hex.slice(1).match(/.{2}/g)!.map(x=>parseInt(x,16));
const luminance=(color:number[])=>color.map(x=>{const v=x/255;return v<=.04045?v/12.92:((v+.055)/1.055)**2.4;}).reduce((v,x,i)=>v+x*[.2126,.7152,.0722][i]!,0);
function contrast(value:string){if(!value.startsWith('#'))return 'Alpha motif';const a=luminance(rgb(value)),b=luminance(rgb('#14191B'));return ((Math.max(a,b)+.05)/(Math.min(a,b)+.05)).toFixed(2)+':1 / panel';}
const roles=['a','b','c','d'] as const;
/** Real primitives, source-only illustrative catalog. No wallet or provider. */
export function Catalog({scoreExample}:{scoreExample?:ReactNode}) {
 const [selected,setSelected]=useState('yes'),[multiple,setMultiple]=useState('d'),[loading,setLoading]=useState(false),[replay,setReplay]=useState(0),[reduced,setReduced]=useState(false),[toast,setToast]=useState(false);
 return <TooltipProvider delayDuration={0}><ToastProvider><main className="ds-catalog" data-reduced-motion={reduced}>
  <BrandMark/><h1>Night Match · DS3.2</h1><p className="ds-label">ILLUSTRATIVE · PROTOTYPE DATA · TEST USDC · NOT REAL MONEY</p>
  <p>Token and interaction catalog. Hover, press and focus the actual controls to inspect their states.</p>
  <section aria-label="Tokens"><h2>Color roles</h2><div className="ds-catalog-grid">{colors.map(({name,value})=><div className="ds-catalog-swatch" key={name} style={{'--swatch':`var(${name})`} as CSSProperties}><i aria-hidden="true"/><code>{name}</code><p>{value} · {contrast(value)}</p></div>)}</div><details><summary>All token roles</summary><dl>{declarations.map(({name,value})=><div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</dl></details></section>
  <section aria-label="Typography"><h2>Typography</h2><p className="ds-hero">1–1</p><p className="ds-display">+1,250.00</p><h3>Barlow Condensed · Display</h3><p>Barlow · Body and purchase explanations remain upright.</p><p className="ds-label">JETBRAINS MONO · LABEL</p><p className="ds-micro">AS OF SLOT 123 · ILLUSTRATIVE SOURCE</p></section>
  <section aria-label="Buttons"><h2>Buttons and amount chips</h2><div className="ds-catalog-row"><Button variant="primary" data-testid="primary-default">BUY YES</Button><Button variant="secondary">Secondary</Button><Button variant="quiet">Quiet</Button><Tooltip><TooltipTrigger asChild><Button variant="icon" aria-label="About fees"><InfoIcon/></Button></TooltipTrigger><TooltipContent>Fees are included</TooltipContent></Tooltip></div>
   <div className="ds-catalog-row"><Button variant="primary" disabled aria-describedby="disabled-reason">BUY NO</Button><span id="disabled-reason">Unavailable · source gap</span><Button variant="primary" loading={loading} data-testid="loading-toggle" onClick={()=>setLoading(true)}>BUY YES · LOADING DEMO</Button><Button onClick={()=>setLoading(false)}>Reset loading</Button></div>
   <p>Loading retains the exact label and blocks reentry.</p><div className="ds-catalog-row">{['10','25','50','100'].map(amount=><Chip key={amount}>{amount} USDC</Chip>)}<Chip disabled>Disabled preset</Chip></div>
  </section>
  <section aria-label="Outcome identity"><h2>Immutable outcome roles</h2><ToggleGroup type="single" value={selected} onValueChange={setSelected} aria-label="Binary outcomes"><ToggleGroupItem value="yes" data-outcome-role="yes">YES</ToggleGroupItem><ToggleGroupItem value="no" data-outcome-role="no">NO</ToggleGroupItem></ToggleGroup>
   <ToggleGroup type="single" value={multiple} onValueChange={setMultiple} aria-label="K4 design fixture">{roles.map((role,i)=><ToggleGroupItem key={role} value={role} data-outcome-role={role}>{i===3?'Abandoned':`Team ${role.toUpperCase()}`}</ToggleGroupItem>)}</ToggleGroup>
   <ToggleGroup type="multiple" defaultValue={['a']} aria-label="Visible series">{roles.map(role=><ToggleGroupItem key={role} value={role} data-outcome-role={role} disabled={role==='c'}>Series {role.toUpperCase()}</ToggleGroupItem>)}</ToggleGroup>
   <p>K4 is a catalog fixture. Color, marker, label and check belong to the immutable outcome identity.</p>
  </section>
  <section aria-label="Tabs"><h2>Tabs</h2><Tabs defaultValue="holders"><TabsList aria-label="Market details"><TabsTrigger value="holders">Top Holders</TabsTrigger><TabsTrigger value="activity">Activity</TabsTrigger><TabsTrigger value="comments" disabled>Comments unavailable</TabsTrigger></TabsList><TabsContent value="holders">Illustrative holders</TabsContent><TabsContent value="activity">Illustrative activity</TabsContent></Tabs></section>
  <section aria-label="Short primitive targets"><h2>Short labels keep full targets</h2><div className="ds-catalog-row">
   <Button>X</Button><Button asChild><a href="#short-targets">X</a></Button><Chip>X</Chip>
   <ToggleGroup type="single" defaultValue="x" aria-label="Short toggle"><ToggleGroupItem value="x">X</ToggleGroupItem></ToggleGroup>
   <Tabs defaultValue="x"><TabsList aria-label="Short tabs"><TabsTrigger value="x">X</TabsTrigger></TabsList></Tabs>
  </div></section>
  <section aria-label="Statuses"><h2>Statuses</h2><div className="ds-catalog-row">{(['live','paused','closed','resolved','void','pending'] as const).map(status=><Badge key={status} status={status}/>)}<Badge variant="profit">12.4%</Badge><Badge variant="loss">3.1%</Badge></div></section>
  <section aria-label="Floating layers"><h2>Dialogs, tooltips and toasts</h2><Dialog><DialogTrigger asChild><Button>Open dialog</Button></DialogTrigger><DialogContent><DialogTitle>Catalog settings</DialogTitle><DialogDescription>Illustrative settings. Escape returns focus to the trigger.</DialogDescription><DialogClose asChild><Button>Close dialog</Button></DialogClose></DialogContent></Dialog><Button onClick={()=>setToast(true)}>Show toast</Button><Toast open={toast} onOpenChange={setToast}><ToastTitle>Illustrative link copied</ToastTitle><ToastClose asChild><Button>Dismiss toast</Button></ToastClose></Toast><ToastViewport/></section>
  <section aria-label="Ticket and table"><h2>Exact ticket and table</h2><div className="ds-catalog-grid"><div className="ds-catalog-ticket trade-panel"><h3>BUY YES</h3><p>Will Team B equalize before halftime?</p><label className="trade-amount-field">Amount USDC<span className="trade-amount-input"><span aria-hidden="true">$</span><input aria-label="Amount USDC" inputMode="decimal" defaultValue="25.00"/></span></label><dl className="trade-summary"><dt>Quote</dt><dd>Unavailable · catalog has no provider</dd></dl><Button className="trade-buy-action" variant="primary" disabled aria-describedby="ticket-reason">BUY YES</Button><p id="ticket-reason">Unavailable · no verified quote</p></div><div className="market-table-wrap"><table className="market-table" aria-label="Illustrative data rows"><thead><tr><th>Wallet</th><th>Shares</th><th>Change</th></tr></thead><tbody><tr><td>…abc123</td><td>12.4</td><td className="change-positive">+12.4%</td></tr><tr><td>…def456</td><td>8.0</td><td className="change-negative">−3.1%</td></tr></tbody></table></div></div></section>
  <section aria-label="Results"><h2>Results podium · illustrative</h2><p>At least $10 total entry · Highest multiples</p><div className="ds-catalog-podium">{[1,2,3].map(rank=><article key={rank}><p className="ds-label">#{rank} · Demo trader</p>{rank===1&&<Star4 className="ds-catalog-star"/>}<p className="ds-display">+<CountUp key={`${replay}:${rank}:${reduced}`} value={reduced?'12.40':12.4} format={value=>value.toFixed(2)}/></p><p>Profit · 12.4% ROI · 1.12×</p></article>)}</div></section>
  <section aria-label="Data states"><h2>Data states</h2><DataState kind="empty">No completed results yet.</DataState><DataState kind="unknown">Source gap. Refresh when coverage is available.</DataState><DataState kind="stale">AS OF 55′. Observed data is stale.</DataState><DataState kind="error">Source request failed. Retry the request.</DataState><DataState kind="loading">Reading verified data.</DataState></section>
  <section aria-label="Motion"><h2>Motion · illustrative</h2><div className="ds-catalog-row"><Button onClick={()=>setReplay(v=>v+1)}>Replay motion</Button><label><input type="checkbox" checked={reduced} onChange={e=>setReduced(e.target.checked)}/>Reduced motion preview</label></div>
   <div key={replay} className="ds-catalog-motion"><span className="ds-motion-rise">Rise / Fade</span><span className="ds-motion-pop">Pop</span><span className="ds-motion-stamp">RESOLVED · Stamp</span><Badge status="live"/></div>
   <div key={`bar:${replay}`} className="ds-motion-draw"><SlantBar label="Illustrative fee split · geometry only" segments={[{id:'platform',label:'Platform',fraction:.5,displayValue:'Owner label',role:'platform'},{id:'creator',label:'Creator',fraction:.25,displayValue:'Owner label',role:'creator'},{id:'cashback',label:'Cashback',fraction:.25,displayValue:'Owner label',role:'cashback'}]}/></div>
   {<div key={`score:${replay}:${reduced}`}>{scoreExample??(reduced?<p>MODEL · Score change preview · final score 1–0</p>:<ScoreChangeModelPreview previous={0} next={1} side={0} evidence="model"/>)}</div>}
   <p className="ds-micro">Spark, Slam and Flow use their permitted hero/onboarding owners. No marketing motion runs inside the ticket.</p>
  </section>
 </main></ToastProvider></TooltipProvider>;
}
export function mount(){createRoot(document.getElementById('root')!).render(<Catalog/>);}
