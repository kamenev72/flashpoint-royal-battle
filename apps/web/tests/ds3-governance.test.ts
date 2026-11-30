import {readFileSync,readdirSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {resolve,relative} from 'node:path';
import {expect,test} from 'vitest';
const root=resolve(import.meta.dirname,'..'),src=resolve(root,'src');
const tokens=readFileSync(resolve(src,'styles/tokens.css'),'utf8');
const names=new Set([...tokens.matchAll(/(--[\w-]+)\s*:/g)].map(m=>m[1]));
const flagSHA='8b3625e0c4eb5cc8e92832d11353e4cd318879951a3b88bff0ed20a73fe28c36';
const sha=(data:Buffer|string)=>createHash('sha256').update(data).digest('hex');
function violations(path:string,input:string):string[]{
 let source=input.replace(/\/\*[\s\S]*?\*\//g,'');
 // Exception is the unchanged SVG fill/stroke data only, never style/CSS/HTML.
 if(path==='display/flags.tsx')source=source.replace(/\b(?:fill|stroke)="(?:#fff|#ce1124|#75b5e8|#b87800)"/g,'');
 const issues:string[]=[];
 if(/#[a-f\d]{3,8}\b|\b(?:rgba?|hsla?)\(/i.test(source))issues.push('raw color');
 if(/(?:\b(?:color|background(?:-color)?|fill|stroke)\s*[:=]\s*["']?)(?:white|black|red|blue|green|orange|yellow|gray|grey|pink|purple)\b/i.test(source))issues.push('named color');
 if(/font-size\s*:\s*[\d.]+px|text-\[[\d.]+px\]/.test(source))issues.push('px font size');
 if(/@import\s+(?:url\()?['"]?https?:|url\(\s*['"]?https?:/i.test(source))issues.push('external font/style URL');
 for(const match of source.matchAll(/var\((--ds-[\w-]+)[,)\s]/g))if(!names.has(match[1]!))issues.push(`unknown token ${match[1]}`);
 return issues;
}
const walk=(dir:string):string[]=>readdirSync(dir,{withFileTypes:true}).flatMap(entry=>entry.isDirectory()?walk(resolve(dir,entry.name)):[resolve(dir,entry.name)]);
test('source has no raw colors or unknown tokens outside the exact SVG flag exception',()=>{
 const found=walk(src).filter(path=>/\.(?:css|tsx?)$/.test(path)&&!path.endsWith('/styles/tokens.css')).flatMap(file=>violations(relative(src,file),readFileSync(file,'utf8')).map(problem=>`${relative(src,file)}: ${problem}`));
 expect(found).toEqual([]);
});
test('governance rejects synthetic raw, named, remote and unknown values including flag CSS',()=>{
 for(const source of ['color:#123456','fill="rgb(1,2,3)"','background: white','font-size:12px','@import "https://fonts.test/css"','src:url(https://fonts.test/font.woff2)','color:var(--ds-unknown)'])expect(violations('components/test.tsx',source)).not.toEqual([]);
 expect(violations('display/flags.tsx','<svg><path fill="#fff" stroke="#ce1124"/></svg>')).toEqual([]);
 expect(violations('display/flags.tsx','const css="color:#fff"')).toEqual(['raw color']);
 expect(violations('display/flags.tsx','<svg style={{color:"#fff"}}/>')).toEqual(['raw color']);
 expect(sha(readFileSync(resolve(src,'display/flags.tsx')))).toBe(flagSHA);
});
test('all 14 self-hosted fonts match byte counts and SHA with three OFL licenses',()=>{
 const manifest=JSON.parse(readFileSync(resolve(root,'public/fonts/fonts-manifest.json'),'utf8')) as {files:{file:string;sha256:string;bytes:number;preload:boolean}[];total_bytes:number};
 expect(manifest.files).toHaveLength(14);expect(manifest.total_bytes).toBe(197476);
 let bytes=0;
 for(const file of manifest.files){const data=readFileSync(resolve(root,'public/fonts',file.file));expect(data.length,file.file).toBe(file.bytes);expect(sha(data),file.file).toBe(file.sha256);bytes+=data.length;const corrupt=Buffer.from(data);corrupt[0]=corrupt[0]!^1;expect(sha(corrupt)).not.toBe(file.sha256);expect(tokens).toContain(`url(/fonts/${file.file})`);}
 expect(bytes).toBe(manifest.total_bytes);
 for(const name of ['barlow','barlow-condensed','jetbrains-mono'])expect(readFileSync(resolve(root,`public/fonts/OFL-${name}.txt`),'utf8')).toContain('SIL OPEN FONT LICENSE');
 const html=readFileSync(resolve(root,'index.html'),'utf8');const links=[...html.matchAll(/<link\b[^>]*rel="preload"[^>]*>/g)].map(m=>m[0]);expect(links).toHaveLength(3);
 for(const font of manifest.files.filter(file=>file.preload))expect(links.some(link=>link.includes(`/fonts/${font.file}`)&&link.includes('crossorigin')&&link.includes('as="font"'))).toBe(true);
 expect(html).not.toMatch(/(?:src|href)="https?:/);expect(tokens).not.toMatch(/url\(['"]?https?:|@import/);
});
test('approved source brand copies preserve bytes and the logo master',()=>{
 for(const [name,digest] of Object.entries({'lava':'fd862046d33a4ff7f64302d4c660b8e91284ca3915e0ceaff58610f060789a2f','ink':'2238f3583caeb2468c43affe359f42e64338f5b8179d451c976c4deeda104969','lightning':'2a338b2b6a338b9d8b37009936acc3017fe5eec75afb9c039c66d7299d3030c9'}))expect(sha(readFileSync(resolve(root,`public/brand/flashpoint-f-${name}.png`))),name).toBe(digest);
});
test('matte layers and selected outcomes use their immutable role rather than lava',()=>{
 const css=readFileSync(resolve(src,'styles/app.css'),'utf8').split('/* DS3 BASE')[1]??'';
 const selected=css.match(/\.ui-toggle-item\[data-outcome-role\]\[data-state=checked\][^{]*\{([^}]+)\}/)?.[1]??'';
 expect(selected).toContain('var(--outcome-color)');expect(selected).not.toContain('--ds-lava');
 expect(selected).toContain('var(--ds-outcome-tint)');expect(selected).not.toMatch(/color:\s*(?:white|var\(--ds-text\))/);
 expect(readFileSync(resolve(src,'styles/glass.css'),'utf8')).not.toMatch(/blur\(|gradient\(/);
});
