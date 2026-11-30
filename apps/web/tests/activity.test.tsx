import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {Activity} from '../src/operations/activity';
import {OperationList} from '../src/operations/operation-list';
import {ClaimPanel} from '../src/claims/claim-panel';
import {ClaimReview} from '../src/claims/claim-review';
import {App,type PurchaseRuntime} from '../src/app';
import {operationFixture} from './fixtures/operations';
import {claimFixture,claimKey} from './fixtures/positions';

afterEach(()=>{cleanup();history.replaceState(null,'','/');});
test.each([
 ['reserved','Waiting for wallet'],['signed','Sending…'],['RPCaccepted','Sending…'],
 ['processed','Confirming…'],['confirmed','Confirming…'],['finalized','Confirmed'],['failed','Failed'],
] as const)('human %s retains exact native details behind a closed disclosure', (state,label)=>{
 const record=operationFixture(state);
 render(<OperationList records={[record]} onTrack={async()=>{}}/>);
 expect(screen.getByRole('heading',{name:label})).toBeTruthy();
 const details=screen.getByText('Transaction details').closest('details')!;
 expect(details.open).toBe(false);expect(details.textContent).toContain(record.id);
 expect(screen.getByLabelText('State').closest('details')).toBe(details);
 fireEvent.click(within(details).getByText('Transaction details'));expect(details.open).toBe(true);
 expect(within(details).getByLabelText('State').textContent).toBe(state);
 expect(within(details).getByLabelText('Progress').textContent).toBe(record.progress);
 if(state==='processed'||state==='confirmed')expect(screen.getByText('Still waiting for final confirmation.')).toBeTruthy();
 if(state==='failed')expect(screen.getByRole('alert').textContent).toBe('This transaction failed.');
 expect(screen.queryByRole('button',{name:'Check status'})===null).toBe(state==='finalized'||state==='failed');
});
test('UNKNOWN has only exact-id checking with one pending owner and a visible safe failure',async()=>{
 const record=operationFixture('confirmed',true);let reject!:(error:Error)=>void;
 const track=vi.fn(()=>new Promise<void>((_resolve,fail)=>{reject=fail;}));
 render(<Activity records={[record]} onTrack={track}/>);
 fireEvent.click(screen.getByRole('button',{name:'Activity'}));
 const drawer=screen.getByRole('dialog',{name:'Activity'}),operations=within(drawer).getByRole('region',{name:'Operations'});
 expect(within(operations).getByRole('heading',{name:'Status unknown'})).toBeTruthy();
 expect(within(operations).getAllByRole('button').map(button=>button.textContent)).toEqual(['Check status']);
 const button=within(operations).getByRole('button',{name:'Check status'});
 fireEvent.click(button);fireEvent.click(button);expect(track).toHaveBeenCalledTimes(1);expect(track).toHaveBeenCalledWith(record.id);
 fireEvent.click(within(drawer).getByRole('button',{name:'Close'}));expect(screen.getByRole('dialog',{name:'Activity'})).toBe(drawer);expect(button.hasAttribute('disabled')).toBe(true);
 reject(Error('synthetic raw read error'));
 await waitFor(()=>expect(button.hasAttribute('disabled')).toBe(false));
 expect(within(operations).getByText('Could not check the status. Try checking again.').getAttribute('role')).toBe('alert');
 const details=within(operations).getByText('Transaction details').closest('details')!;
 expect(details.open).toBe(false);expect(within(details).getByText('synthetic raw read error')).toBeTruthy();
});
test('toasts announce only actual same-id state transitions, not durable load or projection copies',()=>{
 const record=operationFixture('signed');const props={onTrack:async()=>{}};
 const view=render(<Activity records={[]} {...props}/>);
 view.rerender(<Activity records={[record]} {...props}/>);expect(screen.queryAllByTestId('activity-toast')).toHaveLength(0);
 view.rerender(<Activity records={[{...record}]} {...props}/>);expect(screen.queryAllByTestId('activity-toast')).toHaveLength(0);
 const confirmed=operationFixture('confirmed');view.rerender(<Activity records={[confirmed]} {...props}/>);
 expect(screen.getAllByTestId('activity-toast')).toHaveLength(1);expect(screen.getByTestId('activity-toast').textContent).toContain('Confirming…');
 view.rerender(<Activity records={[{...confirmed,status:{...confirmed.status!,slot:'43'}}]} {...props}/>);
 expect(screen.getAllByTestId('activity-toast')).toHaveLength(1);
 view.rerender(<Activity records={[operationFixture('finalized')]} {...props}/>);
 expect(screen.getAllByTestId('activity-toast')).toHaveLength(2);expect(screen.queryByRole('button',{name:'Share'})).toBeNull();
});
test('social shell keeps one drawer and one tracking action',async()=>{
 history.replaceState(null,'','/leaderboard');const record=operationFixture('confirmed',true),track=vi.fn(async()=>{});
 const runtime:PurchaseRuntime={invalidate:()=>{},getChain:async()=>{throw Error('synthetic');},quote:vi.fn(),submit:vi.fn(),list:async()=>[record],track};
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 try{render(<QueryClientProvider client={client}><App endpoint={null} runtime={runtime}/></QueryClientProvider>);
  await screen.findByText('Status unknown');expect(screen.getByRole('button',{name:'Activity'}).closest('[hidden]')).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'Activity'}));expect(screen.getAllByRole('region',{name:'Operations'})).toHaveLength(1);
  fireEvent.click(screen.getByRole('button',{name:'Check status'}));await waitFor(()=>expect(track).toHaveBeenCalledWith(record.id));expect(track).toHaveBeenCalledTimes(1);
 }finally{cleanup();client.clear();}
});
test('claim cards distinguish not prepared, validated winnings/refund, known zero and unknown referral',()=>{
 const props={status:'ready' as const,market:claimKey(1),onPrepare:async()=>{}};
 const view=render(<ClaimPanel {...props}/>);
 expect(screen.getByRole('button',{name:'Check your payout'})).toBeTruthy();expect(screen.getAllByText('Not ready yet')).toHaveLength(2);expect(screen.queryByText(/You won/)).toBeNull();
 view.rerender(<ClaimPanel {...props} position={{amount:100_000_001n,winnings:100_000_001n,refund:0n}} referralBalance={0n} pendingUnswept={0n}/>);
 expect(screen.getByText('You won $100.000001')).toBeTruthy();expect(screen.getByText('Referral earnings $0')).toBeTruthy();expect(screen.queryByText('Not ready yet')).toBeNull();
 view.rerender(<ClaimPanel {...props} position={{amount:2_000_001n,winnings:0n,refund:2_000_001n}}/>);expect(screen.getByText('Refund $2.000001')).toBeTruthy();
 view.rerender(<ClaimPanel {...props} position={{amount:0n,winnings:0n,refund:0n}}/>);expect(screen.getByText('Payout $0')).toBeTruthy();expect(screen.getByRole('button',{name:'Check your payout'}).hasAttribute('disabled')).toBe(false);expect(screen.queryByText(/You won/)).toBeNull();
});
test('referral preserves recipient, exact ten-USDC threshold and excludes unswept funds',()=>{
 render(<ClaimPanel status="settled" referralBalance={10_000_000n} pendingUnswept={99_000_000n} onPrepare={async()=>{}}/>);
 const button=screen.getByRole('button',{name:'Review referral'});expect(button.hasAttribute('disabled')).toBe(true);
 fireEvent.change(screen.getByLabelText('Recipient token account'),{target:{value:claimKey(4)}});
 for(const value of ['9.999999','10.000001']){fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value}});expect(button.hasAttribute('disabled')).toBe(true);}
 fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:'10.000000'}});expect(button.hasAttribute('disabled')).toBe(false);
});
test('claim review shows human verified amount and keeps the complete raw amounts closed',async()=>{
 const f=await claimFixture('zero'),q=await f.runtime.prepare(f.draft);
 render(<ClaimReview review={q.review} currentFingerprint={q.review.fingerprint} onSign={async()=>{}}/>);
 fireEvent.click(screen.getByRole('button',{name:'Review claim'}));expect(screen.getByText('Payout $0')).toBeTruthy();
 const details=screen.getByText('Transaction details').closest('details')!;expect(details.open).toBe(false);
 expect(within(details).getAllByText('0.000000 USDC').length).toBeGreaterThan(0);
 expect(within(details).getAllByText('0.000005000 SOL').length).toBeGreaterThan(0);
 expect(screen.getByRole('button',{name:'Sign claim'}).hasAttribute('disabled')).toBe(false);
 fireEvent.click(within(details).getByText('Transaction details'));expect(details.open).toBe(true);
});
