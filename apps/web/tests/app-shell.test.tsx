import {useState} from 'react';
import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {App,type PurchaseRuntime} from '../src/app';
import {AppShell} from '../src/components/app-shell';
import {operationFixture} from './fixtures/operations';

afterEach(()=>{cleanup();vi.restoreAllMocks();localStorage.clear();history.replaceState(null,'','/');});

test.each([
 ['local-rehearsal','Local · test USDC'],
 ['devnet','Devnet · test USDC'],
 [undefined,'Test USDC'],
] as const)('network badge derives only from optional %s mode', (demoMode,label)=>{
 render(<AppShell demoMode={demoMode} walletSlot={<span>Wallet</span>}><p>Market content</p></AppShell>);
 expect(screen.getByLabelText('Network').textContent).toBe(label);
});

test.each(['markets','leaderboard','profile'] as const)('one navigation preserves links and active %s section',activeSection=>{
 render(<AppShell activeSection={activeSection} profileHref="/profile/11111111111111111111111111111111" walletSlot={<span>Wallet</span>}><p>Market content</p></AppShell>);
 const navigation=screen.getByRole('navigation',{name:'Main navigation'});
 const links=within(navigation).getAllByRole('link');
 expect(links.map(link=>link.textContent)).toEqual(['Live','Leaderboard','Profile']);
 expect(links.map(link=>link.getAttribute('href'))).toEqual(['/markets','/leaderboard','/profile/11111111111111111111111111111111']);
 expect(links.filter(link=>link.getAttribute('aria-current')==='page').map(link=>link.textContent)).toEqual([activeSection==='markets'?'Live':activeSection==='profile'?'Profile':'Leaderboard']);
 expect(screen.getAllByRole('navigation',{name:'Main navigation'})).toHaveLength(1);
});

test('profile navigation has no invented wallet fallback',()=>{
 render(<AppShell activeSection="profile" walletSlot={<span>11111111111111111111111111111111</span>}><p>Content</p></AppShell>);
 expect(screen.queryByRole('link',{name:'Profile'})).toBeNull();
 expect(within(screen.getByRole('navigation',{name:'Main navigation'})).getAllByRole('link')).toHaveLength(2);
});

test('network and route changes preserve the supplied wallet slot state',()=>{
 function Wallet(){const [clicks,setClicks]=useState(0);return <button onClick={()=>setClicks(value=>value+1)}>Wallet clicks {clicks}</button>;}
 const wallet=<Wallet/>;
 const view=render(<AppShell walletSlot={wallet}><p>Content</p></AppShell>);
 fireEvent.click(screen.getByRole('button',{name:'Wallet clicks 0'}));
 const control=screen.getByRole('button',{name:'Wallet clicks 1'});
 view.rerender(<AppShell walletSlot={wallet} demoMode="devnet" activeSection="leaderboard"><p>Content</p></AppShell>);
 expect(screen.getByRole('button',{name:'Wallet clicks 1'})).toBe(control);
 expect(control.closest('.wallet-slot')).toBeTruthy();
});

test('footer explains test money and the buy-only holding limit',()=>{
 render(<AppShell walletSlot={<span>Wallet</span>}><p>Content</p></AppShell>);
 expect(screen.getByRole('contentinfo').textContent).toBe('Test USDC · not real money · not financial advice · buy-only, held to settlement');
 expect(screen.getByRole('link',{name:'Skip to content'}).getAttribute('href')).toBe('#main-content');
 expect(screen.getByRole('main').id).toBe('main-content');
});

test('App passes optional network mode without the old global local paragraph',()=>{
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 try {
  render(<QueryClientProvider client={client}><App endpoint={null} demoMode="devnet"/></QueryClientProvider>);
  expect(screen.getByLabelText('Network').textContent).toBe('Devnet · test USDC');
  expect(screen.queryByText('Local mode · test tokens')).toBeNull();
 } finally {cleanup();client.clear();}
});

test('Activity keeps one UNKNOWN tracking owner available on market and social surfaces',async()=>{
 const record=operationFixture('confirmed',true),saved=structuredClone(record),track=vi.fn(async()=>{}),submit=vi.fn(),quote=vi.fn();
 const runtime:PurchaseRuntime={invalidate:()=>{},getChain:async()=>{throw Error('No terms');},list:async()=>[record],track,submit,quote};
 const client=new QueryClient({defaultOptions:{queries:{retry:false,gcTime:0}}});
 try {
  render(<QueryClientProvider client={client}><App endpoint={null} runtime={runtime}/></QueryClientProvider>);
  const activity=screen.getByRole('region',{name:'Activity'});
  await within(activity).findByText('Status unknown');
  fireEvent.click(within(activity).getByRole('button',{name:'Activity'}));
  const drawer=screen.getByRole('dialog',{name:'Activity'});
  const control=within(drawer).getByRole('button',{name:'Check status'});
  expect(within(drawer).getByText('Transaction details').closest('details')?.open).toBe(false);
  fireEvent.click(control);await waitFor(()=>expect(track).toHaveBeenCalledWith(record.id));
  expect(record).toEqual(saved);expect(quote).not.toHaveBeenCalled();expect(submit).not.toHaveBeenCalled();
  await waitFor(()=>expect(control.hasAttribute('disabled')).toBe(false));
  fireEvent.click(within(drawer).getByRole('button',{name:'Close'}));
  fireEvent.click(screen.getByRole('link',{name:'Leaderboard'}));
  expect(location.pathname).toBe('/leaderboard');
  expect(screen.queryByRole('region',{name:'Operations'})).toBeNull();
  expect(screen.queryByRole('button',{name:'Check status'})).toBeNull();
  expect(activity.closest('[hidden][inert]')).toBeNull();
  fireEvent.click(within(activity).getByRole('button',{name:'Activity'}));
  expect(screen.getAllByRole('region',{name:'Operations'})).toHaveLength(1);
  const socialControl=screen.getByRole('button',{name:'Check status'});
  fireEvent.click(socialControl);await waitFor(()=>expect(track).toHaveBeenCalledTimes(2));
  await waitFor(()=>expect(socialControl.hasAttribute('disabled')).toBe(false));
  fireEvent.click(within(screen.getByRole('dialog',{name:'Activity'})).getByRole('button',{name:'Close'}));
  fireEvent.click(screen.getByRole('link',{name:'Live'}));
  expect(location.pathname).toBe('/markets');
  fireEvent.click(within(activity).getByRole('button',{name:'Activity'}));
  expect(screen.getAllByRole('button',{name:'Check status'})).toHaveLength(1);
  expect(track.mock.calls).toEqual([[record.id],[record.id]]);
 } finally {cleanup();client.clear();}
});

test('DS3.3 header keeps brand, sections, network, How it works and wallet in one slim bar order',()=>{
 render(<AppShell demoMode="local-rehearsal" walletSlot={<span>Wallet</span>}><p>Content</p></AppShell>);
 const header=screen.getByRole('banner');
 const order=[within(header).getByRole('link',{name:'FLASHPOINT'}),within(header).getByRole('navigation',{name:'Main navigation'}),within(header).getByLabelText('Network'),within(header).getByRole('button',{name:'How it works'}),within(header).getByText('Wallet')];
 for(let i=1;i<order.length;i++)expect(order[i-1]!.compareDocumentPosition(order[i]!)&Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
 expect(within(header).getByLabelText('Network').querySelector('.shell-network-dot')?.getAttribute('aria-hidden')).toBe('true');
});
