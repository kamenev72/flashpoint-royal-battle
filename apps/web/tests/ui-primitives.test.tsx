import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,render,screen,waitFor,fireEvent} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {Button} from '../src/components/ui/button';
import {Chip} from '../src/components/ui/chip';
import {Badge} from '../src/components/ui/badge';
import {Dialog,DialogTrigger,DialogContent,DialogTitle,DialogDescription,DialogClose} from '../src/components/ui/dialog';
import {Tabs,TabsList,TabsTrigger,TabsContent,TabsCount} from '../src/components/ui/tabs';
import {ToggleGroup,ToggleGroupItem} from '../src/components/ui/toggle-group';
import {Disclosure} from '../src/components/ui/disclosure';
import {ToastProvider,Toast,ToastTitle,ToastClose,ToastViewport} from '../src/components/ui/toast';
import {TooltipProvider,Tooltip,TooltipTrigger,TooltipContent} from '../src/components/ui/tooltip';
import {EnglandFlag,ArgentinaFlag,NeutralFlag} from '../src/display/flags';
import {Catalog} from '../e2e/fixtures/ds3-catalog';
import {BrandMark} from '../src/components/brand/brand-mark';
import {SlantBar} from '../src/components/ui/slant-bar';
import {DataState} from '../src/components/data-state';
import {InfoIcon} from '../src/components/icons';
// Vitest disables CSS transforms; supply the actual candidate bytes for the raw
// catalog inventory import. This smoke test does not assert browser styling.
vi.mock('../src/styles/tokens.css?raw',async()=>{const [{readFileSync},{resolve}]=await Promise.all([import('node:fs'),import('node:path')]);return {default:readFileSync(resolve(import.meta.dirname,'../src/styles/tokens.css'),'utf8')};});
afterEach(cleanup);
test('button and chip preserve disabled admission and keyboard activation',async()=>{
 const user=userEvent.setup(),click=vi.fn();render(<><Button disabled onClick={click}>Buy</Button><Chip onClick={click}>All markets</Chip></>);
 await user.click(screen.getByRole('button',{name:'Buy'}));expect(click).not.toHaveBeenCalled();
 await user.tab();expect(document.activeElement).toBe(screen.getByRole('button',{name:'All markets'}));await user.keyboard('{Enter}');expect(click).toHaveBeenCalledTimes(1);
});
test('disabled slotted actions block child handlers as well as native navigation',async()=>{
 const user=userEvent.setup(),click=vi.fn();render(<Button asChild disabled><a href="#buy" onClick={click}>Unavailable buy</a></Button>);
 await user.click(screen.getByRole('link',{name:'Unavailable buy'}));expect(click).not.toHaveBeenCalled();
});
test('profit and loss indicators have an independent sign cue',()=>{render(<><Badge variant="profit">12%</Badge><Badge variant="loss">8%</Badge></>);expect(screen.getByText('12%').textContent).toContain('+');expect(screen.getByText('8%').textContent).toContain('−');});
test('dialog traps focus and Escape returns focus to its trigger',async()=>{
 const user=userEvent.setup();render(<Dialog><DialogTrigger asChild><Button>Settings</Button></DialogTrigger><DialogContent><DialogTitle>Trade settings</DialogTitle><DialogDescription>Choose your settings.</DialogDescription><Button>First</Button><DialogClose asChild><Button>Close</Button></DialogClose></DialogContent></Dialog>);
 await user.click(screen.getByRole('button',{name:'Settings'}));expect(screen.getByRole('dialog').getAttribute('aria-labelledby')).toBeTruthy();
 expect(document.activeElement).toBe(screen.getByRole('button',{name:'First'}));await user.keyboard('{Shift>}{Tab}{/Shift}');expect(document.activeElement).toBe(screen.getByRole('button',{name:'Close'}));
 await user.keyboard('{Escape}');await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());expect(document.activeElement).toBe(screen.getByRole('button',{name:'Settings'}));
});
test('single toggle group is a radio group with arrow-key selection and disabled skip',async()=>{
 const user=userEvent.setup();render(<ToggleGroup type="single" defaultValue="one" aria-label="Outcome"><ToggleGroupItem value="one">One</ToggleGroupItem><ToggleGroupItem value="two" disabled>Two</ToggleGroupItem><ToggleGroupItem value="three">Three</ToggleGroupItem></ToggleGroup>);
 expect(screen.getByRole('radiogroup',{name:'Outcome'})).toBeTruthy();expect(screen.getByRole('radio',{name:'One'}).getAttribute('aria-checked')).toBe('true');
 // Radix defers roving focus; keep the real key held until that focus arrives.
 await user.tab();await user.keyboard('{ArrowRight>}');await waitFor(()=>expect(screen.getByRole('radio',{name:'Three'}).getAttribute('aria-checked')).toBe('true'));await user.keyboard('{/ArrowRight}');
});
test('tabs use keyboard navigation to activate associated panels',async()=>{
 const user=userEvent.setup();render(<Tabs defaultValue="all"><TabsList aria-label="Period"><TabsTrigger value="all">All time</TabsTrigger><TabsTrigger value="week">7 days</TabsTrigger></TabsList><TabsContent value="all">All results</TabsContent><TabsContent value="week">Weekly results</TabsContent></Tabs>);
 await user.tab();await user.keyboard('{ArrowRight}');await waitFor(()=>expect(screen.getByRole('tabpanel').textContent).toBe('Weekly results'));
});
test('disclosure uses native details and a named summary',()=>{render(<Disclosure summary="Breakdown"><p>Exact amounts</p></Disclosure>);const summary=screen.getByText('Breakdown');expect(summary.tagName).toBe('SUMMARY');expect(summary.closest('details')?.hasAttribute('open')).toBe(false);fireEvent.click(summary);expect(summary.closest('details')?.hasAttribute('open')).toBe(true);});
test('toast offers explicit dismissal without taking focus',async()=>{
 const user=userEvent.setup();render(<ToastProvider duration={Infinity}><Button>Keep focus</Button><Toast defaultOpen><ToastTitle>Link copied</ToastTitle><ToastClose asChild><Button>Dismiss</Button></ToastClose></Toast><ToastViewport/></ToastProvider>);
 await user.click(screen.getByRole('button',{name:'Keep focus'}));expect(document.activeElement?.textContent).toBe('Keep focus');fireEvent.click(screen.getByRole('button',{name:'Dismiss'}));await waitFor(()=>expect(screen.queryByText('Link copied')).toBeNull());
});
test('routine toast announcements are polite',async()=>{
 render(<ToastProvider duration={Infinity}><Toast defaultOpen><ToastTitle>Link copied</ToastTitle></Toast><ToastViewport/></ToastProvider>);
 await waitFor(()=>expect(document.querySelector('[role="status"]')?.getAttribute('aria-live')).toBe('polite'));
});
test('tooltip is reachable by focus and dismissible with Escape',async()=>{
 const user=userEvent.setup();render(<TooltipProvider delayDuration={0}><Tooltip><TooltipTrigger asChild><Button aria-label="About fees"><InfoIcon/></Button></TooltipTrigger><TooltipContent>Fees are included</TooltipContent></Tooltip></TooltipProvider>);
 await user.tab();await waitFor(()=>expect(screen.getByRole('tooltip').textContent).toBe('Fees are included'));await user.keyboard('{Escape}');await waitFor(()=>expect(screen.queryByRole('tooltip')).toBeNull());
});
test('flags expose correct identities and decorative icons stay hidden',()=>{render(<><EnglandFlag/><ArgentinaFlag/><NeutralFlag/><InfoIcon/></>);for(const name of ['England','Argentina','Team'])expect(screen.getByRole('img',{name})).toBeTruthy();expect(document.querySelector('svg[aria-hidden="true"]')).toBeTruthy();});


test('loading button blocks keyboard and pointer reentry and exposes busy state',async()=>{
 const user=userEvent.setup(),click=vi.fn();render(<Button loading onClick={click}>Buy Yes</Button>);const button=screen.getByRole('button',{name:'Buy Yes'});
 expect(button.getAttribute('aria-busy')).toBe('true');expect(button.hasAttribute('disabled')).toBe(true);await user.click(button);await user.keyboard('{Enter}');expect(click).not.toHaveBeenCalled();
});

test('primary Slot retains child and parent handlers only when enabled',async()=>{
 const user=userEvent.setup(),parent=vi.fn(),child=vi.fn();
 const {rerender}=render(<Button asChild variant="primary" onClick={parent}><a href="#ready" onClick={child}>Open result</a></Button>);
 await user.click(screen.getByRole('link',{name:'Open result'}));expect(parent).toHaveBeenCalledTimes(1);expect(child).toHaveBeenCalledTimes(1);
 rerender(<Button asChild variant="primary" loading onClick={parent}><a href="#ready" onClick={child}>Open result</a></Button>);
 const link=screen.getByRole('link',{name:'Open result'});expect(link.getAttribute('aria-busy')).toBe('true');expect(link.tabIndex).toBe(-1);
 await user.click(link);fireEvent.click(link);expect(parent).toHaveBeenCalledTimes(1);expect(child).toHaveBeenCalledTimes(1);
});
test('outcome identity stays with the ID when order changes and selection has a check and marker',()=>{
 const {rerender}=render(<ToggleGroup type="single" value="no" aria-label="Binary"><ToggleGroupItem value="yes" data-outcome-role="yes">YES</ToggleGroupItem><ToggleGroupItem value="no" data-outcome-role="no">NO</ToggleGroupItem></ToggleGroup>);
 const no=screen.getByRole('radio',{name:'NO'});expect(no.getAttribute('aria-checked')).toBe('true');expect(no.textContent).toContain('✓');expect(no.querySelector('.ui-outcome-marker')?.textContent).toBe('■');
 rerender(<ToggleGroup type="single" value="no" aria-label="Binary"><ToggleGroupItem value="no" data-outcome-role="no">NO</ToggleGroupItem><ToggleGroupItem value="yes" data-outcome-role="yes">YES</ToggleGroupItem></ToggleGroup>);
 expect(screen.getByRole('radio',{name:'NO'}).getAttribute('data-outcome-role')).toBe('no');expect(screen.getByRole('radio',{name:'YES'}).getAttribute('data-outcome-role')).toBe('yes');
});
test('multi outcome pressed state and label are retained without color-only selection',async()=>{
 const user=userEvent.setup();render(<ToggleGroup type="multiple" defaultValue={['c']} aria-label="Visible outcomes"><ToggleGroupItem value="d" data-outcome-role="d">Abandoned</ToggleGroupItem><ToggleGroupItem value="c" data-outcome-role="c">Team C</ToggleGroupItem></ToggleGroup>);
 expect(screen.getByRole('button',{name:'Team C'}).getAttribute('aria-pressed')).toBe('true');expect(screen.getByRole('button',{name:'Abandoned'}).querySelector('.ui-outcome-marker')?.textContent).toBe('◆');
 await user.click(screen.getByRole('button',{name:'Abandoned'}));expect(screen.getByRole('button',{name:'Abandoned'}).getAttribute('aria-pressed')).toBe('true');
});
test('tabs support Home and End while disabled triggers remain unavailable',async()=>{
 const user=userEvent.setup();render(<Tabs defaultValue="a"><TabsList aria-label="Details"><TabsTrigger value="a">Holders</TabsTrigger><TabsTrigger value="b" disabled>Comments</TabsTrigger><TabsTrigger value="c">Activity</TabsTrigger></TabsList><TabsContent value="a">Holders rows</TabsContent><TabsContent value="b">Unavailable comments</TabsContent><TabsContent value="c">Activity rows</TabsContent></Tabs>);
 await user.tab();await user.keyboard('{End}');await waitFor(()=>expect(screen.getByRole('tabpanel').textContent).toBe('Activity rows'));await user.keyboard('{Home}');await waitFor(()=>expect(screen.getByRole('tabpanel').textContent).toBe('Holders rows'));expect(screen.getByRole('tab',{name:'Comments'}).hasAttribute('disabled')).toBe(true);
});
test('tab counters are decorative, never part of the tab name, and absent without a verified value',()=>{
 render(<Tabs defaultValue="a"><TabsList aria-label="Data"><TabsTrigger value="a">Holders<TabsCount value="1,082"/></TabsTrigger><TabsTrigger value="b">Comments<TabsCount value={null}/></TabsTrigger></TabsList><TabsContent value="a">Rows</TabsContent><TabsContent value="b">None</TabsContent></Tabs>);
 const holders=screen.getByRole('tab',{name:'Holders'});expect(holders.textContent).toBe('Holders1,082');
 expect(holders.querySelector('.ui-tabs-count')?.getAttribute('aria-hidden')).toBe('true');
 expect(screen.getByRole('tab',{name:'Comments'}).querySelector('.ui-tabs-count')).toBeNull();
});
test('status badges name every state and unavailable data never becomes zero',()=>{
 render(<>{(['live','paused','closed','resolved','void','pending'] as const).map(status=><Badge key={status} status={status}/>)}<DataState kind="unknown">Source gap</DataState></>);
 for(const status of ['LIVE','PAUSED','CLOSED','RESOLVED','VOID','PENDING'])expect(screen.getByText(status)).toBeTruthy();
 expect(screen.getByRole('status').textContent).toContain('UNAVAILABLE');expect(screen.getByRole('status').textContent).not.toContain('0');
});
test('brand is live text and local decorative image; bars preserve supplied display values',()=>{
 const {container}=render(<><a href="/markets"><BrandMark/></a><SlantBar label="Fee split" segments={[{id:'platform',label:'Platform',fraction:.5,displayValue:'Exact owner value',role:'platform'},{id:'cashback',label:'Cashback',fraction:.5,displayValue:'Second owner value',role:'cashback'}]}/></>);
 expect(screen.getByRole('link',{name:'FLASHPOINT'})).toBeTruthy();expect(container.querySelector('img')?.getAttribute('src')).toBe('/brand/flashpoint-f-lava.png');expect(container.querySelector('img')?.alt).toBe('');expect(screen.getByText('Exact owner value')).toBeTruthy();
});
test('invalid or duplicated bar geometry is visibly unavailable',()=>{
 const bad={id:'same',label:'One',fraction:NaN,displayValue:'Unavailable',role:'ours'} as const;
 const {rerender}=render(<SlantBar label="Invalid" segments={[bad]}/>);expect(screen.getByRole('status').textContent).toBe('Bar unavailable');
 rerender(<SlantBar label="Invalid" segments={[{...bad,fraction:.5},{...bad,fraction:.5}]}/>);expect(screen.getByRole('status').textContent).toBe('Bar unavailable');
});

test('live catalog mounts real primitives with explicitly illustrative data and no provider calls',()=>{
 const fetch=vi.spyOn(globalThis,'fetch');render(<Catalog/>);
 expect(screen.getByRole('heading',{level:1}).textContent).toBe('Night Match · DS3.2');
 expect(screen.getByRole('radiogroup',{name:'Binary outcomes'})).toBeTruthy();expect(screen.getByRole('radiogroup',{name:'K4 design fixture'})).toBeTruthy();
 expect(screen.getByRole('textbox',{name:'Amount USDC'})).toBeTruthy();expect(screen.getByText(/ILLUSTRATIVE · PROTOTYPE DATA/)).toBeTruthy();expect(fetch).not.toHaveBeenCalled();fetch.mockRestore();
});


test.each(['disabled','loading'] as const)('blocked_slotted_capture_and_activation_%s',mode=>{
 const action=vi.fn();render(<Button asChild {...{[mode]:true}} onClickCapture={action} onKeyDown={action} onPointerDown={action} onKeyUp={action} onPointerUp={action} onTouchEnd={action}><a href="#guarded" aria-disabled={false} tabIndex={0} onClickCapture={action} onClick={action} onKeyDown={action} onPointerDown={action} onKeyUpCapture={action} onKeyUp={action} onPointerUpCapture={action} onPointerUp={action} onMouseUp={action} onTouchEnd={action}>Guarded navigation</a></Button>);
 const link=screen.getByRole('link',{name:'Guarded navigation'});
 fireEvent.click(link);fireEvent.keyDown(link,{key:'Enter'});fireEvent.pointerDown(link);fireEvent.keyUp(link,{key:'Enter'});fireEvent.pointerUp(link);fireEvent.mouseUp(link);fireEvent.touchEnd(link);
 expect(action).not.toHaveBeenCalled();expect(link.getAttribute('aria-disabled')).toBe('true');expect(link.getAttribute('tabindex')).toBe('-1');
 if(mode==='loading')expect(link.getAttribute('aria-busy')).toBe('true');
});

test('blocked_button_keeps_tab_escape_and_hover_but_refuses_parent_release',()=>{
 const action=vi.fn(),hover=vi.fn();render(<Button loading onKeyUp={action} onPointerUp={action} onMouseUp={action} onPointerEnter={hover}>Busy</Button>);
 const button=screen.getByRole('button',{name:'Busy'});
 fireEvent.keyUp(button,{key:'Enter'});fireEvent.pointerUp(button);fireEvent.mouseUp(button);
 expect(fireEvent.keyDown(button,{key:'Tab'})).toBe(true);expect(fireEvent.keyDown(button,{key:'Enter'})).toBe(false);
 fireEvent.pointerEnter(button);expect(action).not.toHaveBeenCalled();expect(hover).toHaveBeenCalledTimes(1);
});

test('blocked_slotted_non_dom_callback_is_skipped_without_throwing',()=>{
 const open=vi.fn();
 function Child({onOpenChange,...rest}:{onOpenChange?:(open:boolean)=>void}&React.ComponentProps<'span'>){return <span {...rest} role="button" tabIndex={0} onClick={()=>onOpenChange?.(true)}>Menu</span>;}
 render(<Button asChild disabled><Child onOpenChange={open}/></Button>);
 expect(()=>fireEvent.click(screen.getByRole('button',{name:'Menu'}))).not.toThrow();expect(open).not.toHaveBeenCalled();
});
