import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {AppShell} from '../src/components/app-shell';
import {HowItWorksSteps} from '../src/components/how-it-works';

const storageKey='flashpoint.how-it-works.dismissed.v1';
afterEach(()=>{cleanup();vi.restoreAllMocks();localStorage.clear();});
function shell(){return render(<AppShell walletSlot={<button>Wallet</button>}><p>Market content</p></AppShell>);}

test('intro is initially concise and the explanation opens only on request',()=>{
 shell();
 expect(screen.getByRole('region',{name:'How it works'}).textContent).toContain('Buy an outcome. Hold to settlement.');
 expect(screen.queryByRole('dialog')).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'Learn more'}));
 const dialog=screen.getByRole('dialog',{name:'How it works'});
 expect(dialog.getAttribute('aria-describedby')).toBeTruthy();
 expect(dialog.textContent).toContain('test USDC');
 expect(dialog.textContent).toContain('cannot sell');
 expect(dialog.textContent).toContain('held until settlement');
 expect(dialog.textContent).toContain('Estimates can change');
 expect(dialog.textContent).toContain('not guaranteed');
 expect(dialog.textContent).not.toMatch(/\bbps\b|\bslot\b|finalized|commitment|genesis|terms hash|\bepoch\b|\bRPC\b/i);
});

test('dismissal persists across mounting and the header explanation stays available',()=>{
 const first=shell();fireEvent.click(screen.getByRole('button',{name:'Dismiss how it works'}));
 expect(screen.queryByRole('region',{name:'How it works'})).toBeNull();
 expect(localStorage.getItem(storageKey)).toBe('1');
 first.unmount();shell();
 expect(screen.queryByRole('region',{name:'How it works'})).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'How it works'}));
 expect(screen.getByRole('dialog',{name:'How it works'})).toBeTruthy();
});

test('unavailable storage does not break initial render or dismissal',()=>{
 vi.spyOn(Storage.prototype,'getItem').mockImplementation(()=>{throw Error('Storage blocked');});
 vi.spyOn(Storage.prototype,'setItem').mockImplementation(()=>{throw Error('Storage blocked');});
 shell();expect(screen.getByRole('region',{name:'How it works'})).toBeTruthy();
 fireEvent.click(screen.getByRole('button',{name:'Dismiss how it works'}));
 expect(screen.queryByRole('region',{name:'How it works'})).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'How it works'}));
 expect(screen.getByRole('dialog',{name:'How it works'})).toBeTruthy();
});

test('modal has an explicit close action and Escape restores the header trigger',async()=>{
 const user=userEvent.setup();shell();
 const trigger=screen.getByRole('button',{name:'How it works'});
 await user.click(trigger);
 const dialog=screen.getByRole('dialog',{name:'How it works'}),close=within(dialog).getByRole('button',{name:'Close'});
 expect(document.activeElement).toBe(close);
 await user.keyboard('{Tab}');expect(document.activeElement).toBe(close);
 await user.keyboard('{Escape}');await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());
 expect(document.activeElement).toBe(trigger);
 await user.click(trigger);await user.click(screen.getByRole('button',{name:'Close'}));
 await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());
});

test('hub steps are three static ordered columns that keep the buy-only promise',()=>{
 render(<HowItWorksSteps/>);
 const region=screen.getByRole('region',{name:'How Flashpoint works'}),steps=within(region).getAllByRole('listitem');
 expect(region.querySelector('ol')).toBeTruthy();
 expect(steps.map(step=>step.querySelector('.how-step-key')?.textContent)).toEqual(['01 · Goal','02 · Buy early','03 · Settle']);
 expect(within(region).getAllByRole('heading',{level:3}).map(heading=>heading.textContent)).toEqual(['Every goal opens a new market','Earlier entry buys more tokens','Winners share the final pool']);
 expect(region.textContent).toContain("Positions can't be sold.");
 expect(region.textContent).not.toMatch(/guarantee|risk-free|\bbps\b|\bslot\b|\bepoch\b/i);
 expect(within(region).queryByRole('button')).toBeNull();
});

test('trusted_resolver_disclosure',async()=>{
 const user=userEvent.setup();shell();await user.click(screen.getByRole('button',{name:'How it works'}));
 const dialog=screen.getByRole('dialog',{name:'How it works'});
 expect(within(dialog).getByText('Flashpoint’s operator submits the result. There is no dispute mechanism in this prototype.')).toBeTruthy();
 await user.keyboard('{Escape}');await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull());
 render(<HowItWorksSteps/>);
 expect(within(screen.getByRole('region',{name:'How Flashpoint works'})).getByText('Flashpoint’s operator submits the result. There is no dispute mechanism in this prototype.')).toBeTruthy();
});
