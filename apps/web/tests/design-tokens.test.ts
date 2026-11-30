import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {expect,test} from 'vitest';
const root=resolve(import.meta.dirname,'..');
const tokens=readFileSync(resolve(root,'src/styles/tokens.css'),'utf8');
const base=tokens.split(':root {')[1]?.split('\n}')[0]??tokens;
const vars=Object.fromEntries([...base.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map(m=>[m[1],m[2].trim()]));
// Accepted DS3.2 R2 values, frozen independently of the implementation.
const expected={
  "--ds-canvas": "#0A0D0E",
  "--ds-panel": "#14191B",
  "--ds-raised": "#1A2023",
  "--ds-raised-hover": "#212A2E",
  "--ds-band": "#121718",
  "--ds-divider": "#2A3438",
  "--ds-control-border": "#5D686C",
  "--ds-pitch-line": "rgba(255,255,255,.05)",
  "--ds-text": "#F5F4EF",
  "--ds-text-strong-2": "#C9CECF",
  "--ds-text-2": "#AAB1B2",
  "--ds-text-3": "#7D878A",
  "--ds-text-disabled": "#5D686C",
  "--ds-ink": "#101416",
  "--ds-lava": "#FF4500",
  "--ds-lava-hover": "#FF6A2B",
  "--ds-lava-pressed": "#F24100",
  "--ds-lava-soft": "#FFA36B",
  "--ds-spark-core": "#FFF6EA",
  "--ds-star": "#FFB27A",
  "--ds-glow": "rgba(255,69,0,.35)",
  "--ds-positive": "#22E584",
  "--ds-negative": "#FF7A8A",
  "--ds-warning": "#F2C94C",
  "--ds-focus": "#FFE296",
  "--ds-outcome-yes": "#22E584",
  "--ds-outcome-no": "#FF7A8A",
  "--ds-outcome-a": "#B5E853",
  "--ds-outcome-b": "#22D3EE",
  "--ds-outcome-c": "#C77DFF",
  "--ds-outcome-d": "#8A9497",
  "--ds-outcome-tint": "12%",
  "--ds-viz-grid": "#2A3438",
  "--ds-viz-axis": "#AAB1B2",
  "--ds-viz-reference": "#5D686C",
  "--ds-viz-ours": "#FF4500",
  "--ds-viz-platform": "#5D686C",
  "--ds-viz-creator": "#FF4500",
  "--ds-viz-cashback": "#22E584",
  "--ds-podium-1": "#FF4500",
  "--ds-podium-2": "#C9CECF",
  "--ds-podium-3": "#7D878A",
  "--ds-compare-polymarket": "#2E5CFF",
  "--ds-font-display": "\"Barlow Condensed\",\"Arial Narrow\",\"Roboto Condensed\",system-ui,sans-serif",
  "--ds-font-body": "\"Barlow\",system-ui,-apple-system,\"Segoe UI\",sans-serif",
  "--ds-font-mono": "\"JetBrains Mono\",ui-monospace,\"SF Mono\",Menlo,Consolas,monospace",
  "--ds-fs-hero": "clamp(3rem,7vw,6rem)",
  "--ds-fs-display": "clamp(2.25rem,4.5vw,4rem)",
  "--ds-fs-h1": "clamp(1.75rem,2.6vw,2.75rem)",
  "--ds-fs-h2": "clamp(1.375rem,1.8vw,1.75rem)",
  "--ds-fs-h3": "1.25rem",
  "--ds-fs-body": "1rem",
  "--ds-fs-body-sm": ".9375rem",
  "--ds-fs-mono": ".875rem",
  "--ds-fs-label": ".8125rem",
  "--ds-fs-micro": ".75rem",
  "--ds-lh-tight": ".92",
  "--ds-lh-display": "1.0",
  "--ds-lh-body": "1.5",
  "--ds-track-display": ".01em",
  "--ds-track-label": ".12em",
  "--ds-track-micro": ".08em",
  "--ds-track-wordmark": ".02em",
  "--ds-space-1": ".25rem",
  "--ds-space-2": ".5rem",
  "--ds-space-3": ".75rem",
  "--ds-space-4": "1rem",
  "--ds-space-5": "1.25rem",
  "--ds-space-6": "1.5rem",
  "--ds-space-8": "2rem",
  "--ds-space-10": "2.5rem",
  "--ds-space-12": "3rem",
  "--ds-space-16": "4rem",
  "--ds-target": "2.75rem",
  "--ds-target-cta": "3rem",
  "--ds-content-max": "90rem",
  "--ds-ticket-w": "clamp(20rem,26vw,23.75rem)",
  "--ds-radius-0": "0",
  "--ds-radius-1": ".25rem",
  "--ds-radius-2": ".375rem",
  "--ds-radius-pill": "999px",
  "--ds-border-1": "1px",
  "--ds-border-2": "2px",
  "--ds-border-hero": "6px",
  "--ds-slant": "-12deg",
  "--ds-slant-tan": ".2126",
  "--ds-tilt-card": "4deg",
  "--ds-shadow-card": "0 16px 40px rgba(0,0,0,.6)",
  "--ds-shadow-hero": "0 0 90px 10px var(--ds-glow)",
  "--ds-shadow-focus": "0 0 0 3px var(--ds-canvas),0 0 0 6px var(--ds-focus)",
  "--ds-dur-instant": "80ms",
  "--ds-dur-hover": "120ms",
  "--ds-dur-state": "220ms",
  "--ds-dur-build": "380ms",
  "--ds-dur-count": "600ms",
  "--ds-dur-draw": "1200ms",
  "--ds-dur-stamp": "180ms",
  "--ds-ease-out": "cubic-bezier(.33,1,.68,1)",
  "--ds-ease-inout": "cubic-bezier(.65,0,.35,1)",
  "--ds-ease-back": "cubic-bezier(.34,1.56,.64,1)",
  "--ds-rise-distance": "3rem",
  "--ds-stagger": "520ms",
  "--ds-score-fall": "210ms",
  "--ds-score-old-exit": "190ms",
  "--ds-score-impact": "480ms",
  "--ds-score-shake": "360ms",
  "--ds-score-glow": "1100ms",
  "--ds-score-ring": "650ms",
  "--ds-score-ring-delay": "110ms",
  "--ds-score-sparks": "750ms",
  "--ds-score-cool": "950ms",
  "--ds-score-old-distance": ".27em",
  "--ds-score-squash": ".2",
  "--ds-score-shake-distance": ".045em",
  "--ds-score-trails": "3",
  "--ds-score-spark-count": "24",
  "--ds-z-base": "0",
  "--ds-z-sticky": "20",
  "--ds-z-header": "30",
  "--ds-z-popover": "40",
  "--ds-z-dialog": "50",
  "--ds-z-toast": "60"
} as const;
function value(name:string):string {const v=vars[name];if(!v)throw new Error(`Missing token ${name}`);return v.startsWith('var(')?value(v.slice(4,-1)):v;}
function rgb(name:string){return value(name).slice(1).match(/.{2}/g)!.map(x=>parseInt(x,16));}
function luminance(c:number[]){return c.map(x=>{const v=x/255;return v<=.04045?v/12.92:((v+.055)/1.055)**2.4;}).reduce((v,x,i)=>v+x*[.2126,.7152,.0722][i]!,0);}
function contrast(a:number[],b:number[]){const l=[luminance(a),luminance(b)].sort((x,y)=>y-x);return(l[0]!+.05)/(l[1]!+.05);}
test('every accepted DS3 role has its exact value (DS2 negative control)',()=>{
 for(const [name,v] of Object.entries(expected))expect(vars[name],name).toBe(v);
});
test('all previous token consumers resolve through compatibility aliases',()=>{
 for(const name of ['surface-0','surface-1','surface-2','surface-hover','surface-raised','text-1','text-2','text-3','border','panel-border','accent','accent-ink','accent-hover','accent-pressed','font-body','font-question','font-data','canvas','surface','text','muted','action','positive','warning','danger','profit','loss','paused','focus',...Array.from({length:8},(_,i)=>`space-${i+1}`),...['yes','no','a','b','c','d'].map(x=>`outcome-${x}`)])expect(value(`--${name}`),name).toBeTruthy();
 for(const role of ['yes','no','a','b','c','d'])expect(vars[`--outcome-${role}`]).toBe(`var(--ds-outcome-${role})`);
 expect(vars['--profit']).toBe('var(--ds-positive)');expect(vars['--loss']).toBe('var(--ds-negative)');
});
test('composited selected outcomes, primary pressed/hover and control boundaries meet contrast',()=>{
 for(const surface of ['--ds-canvas','--ds-panel'])for(const text of ['--ds-text','--ds-text-2','--ds-text-3'])expect(contrast(rgb(text),rgb(surface)),`${text}/${surface}`).toBeGreaterThanOrEqual(4.5);
 for(const lava of ['--ds-lava','--ds-lava-hover','--ds-lava-pressed'])expect(contrast(rgb('--ds-ink'),rgb(lava)),lava).toBeGreaterThanOrEqual(4.5);
 for(const role of ['yes','no','a','b','c','d']){
  const color=rgb(`--ds-outcome-${role}`),selected=color.map((v,i)=>v*.12+rgb('--ds-panel')[i]!*.88);
  expect(contrast(color,selected),`${role} selected text`).toBeGreaterThanOrEqual(4.5);
  expect(contrast(color,selected),`${role} selected boundary`).toBeGreaterThanOrEqual(3);
 }
 expect(contrast(rgb('--ds-control-border'),rgb('--ds-panel'))).toBeGreaterThanOrEqual(3);
 expect(value('--ds-outcome-no')).not.toBe(value('--ds-lava'));
});
test('matte compatibility removes glass, gradients and backdrop blur',()=>{
 const glass=readFileSync(resolve(root,'src/styles/glass.css'),'utf8');
 expect(value('--glass-bg')).toBe(value('--ds-panel'));expect(value('--glass-blur')).toBe('0px');
 expect(glass).not.toMatch(/(?:backdrop-filter\s*:\s*(?!none)[^;]+|gradient\()/);
});
test('reduced motion sets every duration and delay to zero',()=>{
 const reduced=tokens.split('@media (prefers-reduced-motion: reduce)')[1]??'';
 for(const name of Object.keys(expected).filter(x=>/--ds-(?:dur-|score-(?:fall|old-exit|impact|shake$|glow|ring|sparks|cool)|stagger)/.test(x)))expect(reduced,name).toContain(`${name}:0ms`);
});


// Read the exact asset selected by the outer production build; never build recursively in a test.
test('fresh built CSS contains DS3 token owners and matte floating-layer/CTA rules',()=>{
 const html=readFileSync(resolve(root,'dist/index.html'),'utf8');
 const asset=html.match(/<link\b[^>]*href="([^"]+\.css)"[^>]*>/)?.[1];
 expect(asset).toMatch(/^\/assets\/[\w.-]+\.css$/);
 const css=readFileSync(resolve(root,'dist',asset!.slice(1)),'utf8');
 expect(css.length).toBeGreaterThan(1000);
 for(const name of ['--ds-canvas','--ds-panel','--ds-target'])expect(css).toContain(name+':');
 // This is the actual compiled owner, rather than an unrelated global "none".
 const glass=css.match(/\.glass\{([^}]+)\}/)?.[1];
 const cta=css.match(/\.glass-cta\{([^}]+)\}/)?.[1];
 expect(glass).toBeTruthy();expect(glass).toMatch(/background:var\(--ds-panel\)/);
 expect(glass).toMatch(/backdrop-filter:none/);expect(glass).not.toMatch(/gradient\(|transparent|rgba\(/);
 expect(cta).toMatch(/background:var\(--ds-lava\)/);expect(cta).toMatch(/color:var\(--ds-ink\)/);
});

// Preserve the old source-wiring/plain-control assertions alongside computed DS3 coverage.
test('legacy Tailwind wiring and plain control target floors remain explicit',()=>{
 const app=readFileSync(resolve(root,'src/styles/app.css'),'utf8');
 expect(app).toContain('@import "tailwindcss"');
 expect(app).toContain('@theme');
 expect(app).toContain('tabular-nums');
 const legacy=app.match(/(?:^|\n)button\s*\{([^}]+)\}/)?.[1]??'';
 expect(legacy).toMatch(/min-width:\s*44px/);
 expect(app).toMatch(/button,input,select\s*\{[^}]*min-height:\s*44px/);
});
