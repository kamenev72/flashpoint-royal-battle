/** Static budget controls; browser fit remains the later U9/U10 owner. */
import {readFileSync} from 'node:fs';
import {expect,test} from 'vitest';
const read=(name:string)=>readFileSync(new URL('../src/styles/'+name,import.meta.url),'utf8');
test('TC CSS is scoped, has no sticky/fixed override and references existing tokens',()=>{
 const css=read('ds35-timecontrol.css').replace(/\/\*[\s\S]*?\*\//g,''),tokens=read('tokens.css');expect(css).not.toMatch(/position\s*:\s*(sticky|fixed)/);expect(css).not.toContain('!important');
 for(const name of css.match(/--ds-[\w-]+/g)??[])expect(tokens).toContain(name+':');
 for(const selector of css.matchAll(/(?:^|[{}])\s*([^@{}][^{}]*)\{/g)){const text=selector[1]!.trim();if(text.startsWith('@keyframes ')||text.startsWith('@media ')||text.startsWith('--')||/^(from|to|[\d.]+%)/.test(text))continue;for(const part of text.split(/,(?![^(]*\))/))expect(part.trim()).toMatch(/^(\.market-screen(\[data-time-control\]|\[data-live-layout\]|:is\(\[data-time-control\],\[data-live-layout\]\))|\.ds35-)/);}
});
test('compact targets retain 44px/48px floors while base targets stay unchanged',()=>{
 const tokens=read('tokens.css');expect(tokens).toContain('--ds-target:2.75rem;');expect(tokens).toMatch(/\[data-ds-density=compact\]\s*\{[\s\S]*?--ds-target\s*:\s*max\(2\.75rem,\s*44px\)/);expect(tokens).toMatch(/\[data-ds-density=compact\]\s*\{[\s\S]*?--ds-target-cta\s*:\s*max\(3rem,\s*48px\)/);
});
test('time-control import follows the scrubber and is last',()=>{
 const imports=[...read('ds33.css').matchAll(/@import\s+'([^']+)'/g)].map(match=>match[1]);expect(imports.at(-1)).toBe('./ds35-timecontrol.css');expect(imports.indexOf('./ds35-scrubber.css')).toBeLessThan(imports.indexOf('./ds35-timecontrol.css'));
});
test('desktop budget declares fixed left slots, a viewport chart cap and the 160px position allowance',()=>{
 const css=read('ds35-timecontrol.css'),tokens=read('tokens.css');for(const value of ['--ds-tc-scoreboard:3.5rem','--ds-tc-scrubber:5.5rem','--ds-tc-chips:2.75rem','--ds-tc-question:3.5rem','--ds-tc-position:10rem'])expect(tokens).toContain(value);expect(css).toContain('100dvh');expect(css).toContain('var(--ds-tc-position)');expect(css).toContain('min-width:64rem');
});
