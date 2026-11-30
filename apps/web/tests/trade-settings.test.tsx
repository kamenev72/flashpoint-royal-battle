import {useState} from 'react';
import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {DialogTrigger} from '../src/components/ui/dialog';
import {TradeSettings,parseSlippagePercent,formatSlippagePercent,loadTradeSettings,saveTradeSettings,useTradeSettings,TRADE_SETTINGS_KEY} from '../src/purchases/trade-settings';
afterEach(()=>{cleanup();vi.restoreAllMocks();localStorage.clear();});
test.each([['0',0],['20',2000],['20.00',2000],['1.25',125],['0.07',7],['1',100],['5',500],['10',1000]])('exact percent %s maps to %i', (text,bps)=>expect(parseSlippagePercent(text)).toBe(bps));
test.each(['0.007','20.01','1e-3','-1','21','','.5','1.',' 1','1,25','Infinity'])('custom_input_rejects_out_of_range_and_fractional_bps: %s',text=>expect(parseSlippagePercent(text)).toBeNull());
test('formatter preserves integer precision',()=>{expect(formatSlippagePercent(7)).toBe('0.07');expect(formatSlippagePercent(125)).toBe('1.25');expect(formatSlippagePercent(1000)).toBe('10');});
test.each(['bad','2001','-1','1.25','null','{}'])('corrupt persisted %s falls back',raw=>{localStorage.setItem(TRADE_SETTINGS_KEY,raw);expect(loadTradeSettings()).toBe(1000);});
test('storage is optional and writes only validated bps',()=>{
 expect(loadTradeSettings(null)).toBe(1000);expect(saveTradeSettings(7,null)).toBe(true);
 const storage={getItem:()=>{throw Error('blocked');},setItem:()=>{throw Error('blocked');}};
 expect(loadTradeSettings(storage)).toBe(1000);expect(saveTradeSettings(7,storage)).toBe(false);
 expect(saveTradeSettings(2001)).toBe(false);expect(localStorage.getItem(TRADE_SETTINGS_KEY)).toBeNull();
 expect(saveTradeSettings(7)).toBe(true);expect(loadTradeSettings()).toBe(7);
});
function Harness({disabled=false,two=false}:{disabled?:boolean;two?:boolean}){
 const [value,setValue]=useState(1000);return <><output>{value}</output><TradeSettings value={value} onChange={setValue} disabled={disabled}>{two?<><DialogTrigger asChild><button>Gear</button></DialogTrigger><DialogTrigger asChild><button>Max slippage 10 %</button></DialogTrigger></>:undefined}</TradeSettings></>;
}
test('presets custom invalid input and reset invoke the controlled owner',()=>{
 render(<Harness/>);fireEvent.click(screen.getByRole('button',{name:'Trade settings'}));
 const dialog=screen.getByRole('dialog');expect(dialog.getAttribute('aria-describedby')).toBeTruthy();
 expect(dialog.textContent).not.toMatch(/MEV|tip|priority|auto.?approve|quick amount/i);
 for(const [label,bps] of [['1 %',100],['5 %',500],['10 %',1000],['20 %',2000]] as const){fireEvent.click(screen.getByRole('button',{name:label}));expect(screen.getByRole('status',{hidden:true}).textContent).toBe(String(bps));}
 const input=screen.getByRole('textbox',{name:'Custom max slippage (%)'});
 fireEvent.change(input,{target:{value:'0.07'}});expect(screen.getByRole('status',{hidden:true}).textContent).toBe('7');
 for(const value of ['0.007','20.01','1e-3']){fireEvent.change(input,{target:{value}});expect(screen.getByRole('alert')).toBeTruthy();expect(screen.getByRole('status',{hidden:true}).textContent).toBe('7');}
 fireEvent.click(screen.getByRole('button',{name:'Reset to defaults'}));expect(screen.getByRole('status',{hidden:true}).textContent).toBe('1000');expect((input as HTMLInputElement).value).toBe('10');
});
test('hook owns validated persisted UI preference and resets across mount',()=>{
 function Hook(){const {bps,setBps}=useTradeSettings();return <><output>{bps}</output><button onClick={()=>setBps(7)}>Seven</button><button onClick={()=>setBps(2001)}>Invalid</button><button onClick={()=>setBps(1000)}>Reset</button></>;}
 const first=render(<Hook/>);expect(screen.getByRole('status').textContent).toBe('1000');fireEvent.click(screen.getByText('Seven'));fireEvent.click(screen.getByText('Invalid'));expect(loadTradeSettings()).toBe(7);first.unmount();render(<Hook/>);expect(screen.getByRole('status').textContent).toBe('7');fireEvent.click(screen.getByText('Reset'));expect(loadTradeSettings()).toBe(1000);
});
test('two actual keyboard triggers share one dialog and restore actual focus',async()=>{
 const user=userEvent.setup();render(<Harness two/>);
 for(const name of ['Gear','Max slippage 10 %']){const trigger=screen.getByRole('button',{name});trigger.focus();await user.keyboard('{Enter}');expect(screen.getAllByRole('dialog')).toHaveLength(1);await user.keyboard('{Escape}');await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());expect(document.activeElement).toBe(trigger);}
});
test('pending disables triggers and open mutation callbacks, but permits Done',()=>{
 const change=vi.fn();const children=<><DialogTrigger asChild><button>Gear</button></DialogTrigger><DialogTrigger asChild><button>Max slippage 10 %</button></DialogTrigger></>;
 const view=render(<TradeSettings value={1000} onChange={change}>{children}</TradeSettings>);fireEvent.click(screen.getByText('Gear'));
 view.rerender(<TradeSettings value={1000} onChange={change} disabled>{children}</TradeSettings>);
 const dialog=screen.getByRole('dialog');for(const button of within(dialog).getAllByRole('button').filter(b=>b.textContent!=='Done'&&b.getAttribute('aria-label')!=='Close trade settings')){expect((button as HTMLButtonElement).disabled).toBe(true);fireEvent.click(button);}
 const input=within(dialog).getByRole('textbox');expect((input as HTMLInputElement).disabled).toBe(true);fireEvent.change(input,{target:{value:'1'}});expect(change).not.toHaveBeenCalled();
 fireEvent.click(screen.getByText('Done'));fireEvent.click(screen.getByText('Gear'));expect(screen.queryByRole('dialog')).toBeNull();
});
