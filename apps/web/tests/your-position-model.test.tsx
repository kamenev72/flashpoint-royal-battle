import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {YourPosition,type YourPositionProps} from '../src/purchases/your-position';
afterEach(()=>cleanup());
const Q=1n<<64n,marketId='a'.repeat(64),outcomes=[{index:0,label:'Yes'},{index:1,label:'No'}];
const model={atLabel:'41′',entries:[{id:'future',outcome:0,grossMicro:25000000n,sharesQ64:null,curvePriceQ64:null,minuteLabel:'72′',active:false}],invalid:false,winningLabel:null,resetDisabled:false,totalEntries:1,onReset:()=>{}};
const props=(extra:Record<string,unknown>={}):YourPositionProps=>({positions:null,wallet:'MODEL-WALLET',outcomes,model,...extra});
test('model_ghost_has_time_and_reset_without_future_shares_or_price',()=>{
 const ui=render(<YourPosition {...props()}/>);expect(screen.getByRole('region',{name:'Your position'})).toBeTruthy();expect(screen.getByText(/Not filled yet/)).toBeTruthy();expect(ui.container.querySelector('.your-position-note')!.textContent).toContain('72′');expect(ui.container.innerHTML).not.toMatch(/22951|7\.777|curve price|USDC\/share/);expect(ui.container.querySelector('.your-position-pay')).toBeNull();
});
test('model_reset_is_reachable_for_buys_in_other_markets_and_requires_confirmation',()=>{
 const reset=vi.fn(),ui=render(<YourPosition {...props({model:{...model,entries:[],totalEntries:3,onReset:reset}})}/>);expect(screen.getByText(/3 in other markets/)).toBeTruthy();fireEvent.click(screen.getByRole('button',{name:'Reset my buys'}));expect(reset).not.toHaveBeenCalled();expect(screen.getByRole('group',{name:'Confirm reset'})).toBeTruthy();fireEvent.click(screen.getByRole('button',{name:'Remove all'}));expect(reset).toHaveBeenCalledTimes(1);ui.rerender(<YourPosition {...props({model:{...model,entries:[],totalEntries:3,resetDisabled:true,onReset:reset}})}/>);expect((screen.getByRole('button',{name:'Reset my buys'}) as HTMLButtonElement).disabled).toBe(true);
});
test('model_invalid_capture_is_visibly_unavailable',()=>{
 render(<YourPosition {...props({model:{...model,invalid:true}})}/>);expect(screen.getByText('MODEL position unavailable')).toBeTruthy();expect(document.querySelector('.your-position-pay,.your-position-result')).toBeNull();
});
