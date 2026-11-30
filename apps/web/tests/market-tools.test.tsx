import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,test,vi} from 'vitest';
import {MarketTools,defaultChartSettings,canonicalMarketLink} from '../src/markets/market-tools';
const market='a'.repeat(64),genesis='1'.repeat(32),program='2'.repeat(32),outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
const props={marketId:market,outcome:0,genesis,program,outcomes,walletConnected:false,settings:defaultChartSettings([0,1]),onSettings:vi.fn()};
afterEach(()=>{cleanup();vi.restoreAllMocks();localStorage.clear();Object.defineProperty(navigator,'share',{configurable:true,value:undefined});});
test('canonical link accepts a clean origin and refuses private URL context',()=>{
 expect(canonicalMarketLink(market,1,'http://localhost:4173')).toBe(`http://localhost:4173/markets/${market}?o=1`);
 expect(()=>canonicalMarketLink(market,1,'http://localhost:4173/secret?packet=private')).toThrow();
 expect(canonicalMarketLink(market,7,'http://localhost')).toContain('?o=7');
 for(const [id,index] of [['../private',0],[market,8],[market,-1]] as const)expect(()=>canonicalMarketLink(id,index,'http://localhost')).toThrow();
});
test('share rejects an outcome absent from the admitted identity set',()=>{
 render(<MarketTools {...props} outcome={7}/>);expect(screen.getByRole('button',{name:'Share market'})).toHaveProperty('disabled',true);
});
test('share admits native outcome seven when its closed identity set contains it',()=>{
 const many=Array.from({length:8},(_,index)=>({index,label:`Outcome ${index}`}));
 render(<MarketTools {...props} outcomes={many} outcome={7}/>);expect(screen.getByRole('button',{name:'Share market'})).toHaveProperty('disabled',false);
});
test('settings change graph only, wallet-less entry controls explain availability and Escape returns focus',async()=>{
 const onSettings=vi.fn();render(<MarketTools {...props} onSettings={onSettings}/>);
 const button=screen.getByRole('button',{name:'Chart settings'});button.focus();fireEvent.click(button);
 // DS3.3 PriceChart settings: `My entries` / `My avg entry` labels (was `Show my entries`), grid off by default (was on).
 expect(screen.getByRole('checkbox',{name:'My entries'})).toHaveProperty('disabled',true);expect(screen.getByRole('checkbox',{name:'My avg entry'})).toHaveProperty('disabled',true);
 expect(props.settings.grid).toBe(false);fireEvent.click(screen.getByRole('checkbox',{name:'Grid'}));expect(onSettings).toHaveBeenCalledWith({...props.settings,grid:true});
 fireEvent.keyDown(screen.getByRole('dialog'),{key:'Escape'});await waitFor(()=>expect(document.activeElement).toBe(button));
 expect(screen.queryByRole('dialog')).toBeNull();
});
test('save reports persisted device state and never mutates purchase controls',()=>{
 const change=vi.fn();render(<MarketTools {...props} onSettings={change}/>);
 fireEvent.click(screen.getByRole('button',{name:'Save market on this device'}));
 expect(screen.getByRole('button',{name:'Remove saved market from this device'}).getAttribute('aria-pressed')).toBe('true');
 expect(screen.getByText('Saved on this device')).toBeTruthy();expect(change).not.toHaveBeenCalled();
});
test('share is user-click only, native cancellation does not copy or announce success',async()=>{
 const share=vi.fn().mockRejectedValue(new DOMException('Cancelled','AbortError')),writeText=vi.fn();
 Object.defineProperty(navigator,'share',{configurable:true,value:share});Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText}});
 render(<MarketTools {...props}/>);expect(share).not.toHaveBeenCalled();
 fireEvent.click(screen.getByRole('button',{name:'Share market'}));await waitFor(()=>expect(screen.getByText('Share cancelled')).toBeTruthy());
 expect(writeText).not.toHaveBeenCalled();expect(screen.queryByText('Link copied')).toBeNull();
});
test('denied clipboard exposes only the canonical link as accessible copy fallback',async()=>{
 Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:vi.fn().mockRejectedValue(Error('denied'))}});
 render(<MarketTools {...props}/>);fireEvent.click(screen.getByRole('button',{name:'Share market'}));
 const input=await screen.findByRole('textbox',{name:'Copy market link'});expect((input as HTMLInputElement).value).toBe(canonicalMarketLink(market,0,location.origin));
 expect(screen.queryByText('Link copied')).toBeNull();
});
test('DS3.3 settings popover lists Step line, entries, average, grid and table; visible outcomes only for multi',()=>{
 const onSettings=vi.fn();render(<MarketTools {...props} walletConnected onSettings={onSettings} shareActions={false}/>);
 expect(screen.queryByRole('button',{name:'Share market'})).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'Chart settings'}));
 expect(screen.getAllByRole('checkbox').map(box=>box.closest('label')?.textContent)).toEqual(['Step line (each fill)','My entries','My avg entry','Grid','Table view']);
 expect(screen.getByRole('checkbox',{name:'My avg entry'})).toHaveProperty('checked',true);
 fireEvent.click(screen.getByRole('checkbox',{name:'Step line (each fill)'}));expect(onSettings).toHaveBeenCalledWith({...props.settings,step:true});
 cleanup();const multi=[{index:0,label:'Team 1'},{index:1,label:'Team 2'},{index:2,label:'No goal'}];
 render(<MarketTools {...props} outcomes={multi} settings={defaultChartSettings([0,1,2])} walletConnected onSettings={onSettings} shareActions={false}/>);
 fireEvent.click(screen.getByRole('button',{name:'Chart settings'}));
 expect(screen.getByRole('group',{name:'Show outcomes'})).toBeTruthy();fireEvent.click(screen.getByRole('checkbox',{name:'No goal'}));
 expect(onSettings).toHaveBeenLastCalledWith({...defaultChartSettings([0,1,2]),visibleOutcomes:[0,1]});
});
test('non-modal chart settings: Tab past the last option closes it and continues to the next control; Shift+Tab before the first returns to the trigger',async()=>{
 render(<><MarketTools {...props} walletConnected shareActions={false}/><button type="button">After chart settings</button></>);
 const trigger=screen.getByRole('button',{name:'Chart settings'});fireEvent.click(trigger);
 const last=screen.getByRole('checkbox',{name:'Table view'});last.focus();fireEvent.keyDown(last,{key:'Tab'});
 await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());await waitFor(()=>expect(document.activeElement).toBe(screen.getByRole('button',{name:'After chart settings'})));
 fireEvent.click(trigger);const first=screen.getByRole('checkbox',{name:'Step line (each fill)'});first.focus();fireEvent.keyDown(first,{key:'Tab',shiftKey:true});
 await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());await waitFor(()=>expect(document.activeElement).toBe(trigger));
});
test('pending native share keeps the focused Share button enabled (aria-disabled) so keyboard focus is not dropped',async()=>{
 let settle:(()=>void)|undefined;const share=vi.fn().mockImplementation(()=>new Promise<void>(resolve=>{settle=resolve;}));
 Object.defineProperty(navigator,'share',{configurable:true,value:share});
 render(<MarketTools {...props}/>);const button=screen.getByRole('button',{name:'Share market'});button.focus();fireEvent.click(button);
 await waitFor(()=>expect(button.getAttribute('aria-disabled')).toBe('true'));
 expect(button).toHaveProperty('disabled',false);expect(document.activeElement).toBe(button);
 fireEvent.click(button);expect(share).toHaveBeenCalledTimes(1);
 settle?.();await waitFor(()=>expect(button.getAttribute('aria-disabled')).toBeNull());
});
