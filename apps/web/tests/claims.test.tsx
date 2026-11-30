import React from 'react';
import {webcrypto} from 'node:crypto';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {QueryClient,QueryClientProvider} from '@tanstack/react-query';
import {address} from '@solana/kit';
import type {NativeTermsInput} from '@flashpoint/client';
import {referralClaimEnabled} from '../src/flows/claim-flow';
import {ClaimPanel} from '../src/claims/claim-panel';
import {App,type AppClaims} from '../src/app';
import type {ClaimRuntime} from '../src/claims/claim-runtime';
import projection from '../../../clients/ts/tests/fixtures/market-projection.json';
beforeEach(()=>{vi.stubGlobal('crypto',webcrypto);history.replaceState(null,'','/');});
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});
const recipient='11111111111111111111111111111111';
function referralDraft(){fireEvent.change(screen.getByLabelText('Recipient token account'),{target:{value:recipient}});fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:'10'}});}
test('missing Position never becomes ready but a genuine known referral balance can request review',async()=>{
 const prepare=vi.fn(async()=>{});render(<ClaimPanel status="unavailable" referralBalance={20_000_000n} onPrepare={prepare}/>);referralDraft();
 expect((screen.getByRole('button',{name:'Review referral'}) as HTMLButtonElement).disabled).toBe(false);
 expect(screen.queryByRole('button',{name:'Claim position'})).toBeNull();fireEvent.click(screen.getByRole('button',{name:'Review referral'}));await waitFor(()=>expect(prepare).toHaveBeenCalledWith({kind:'claim_referral',recipient:address(recipient),amount:10_000_000n}));
});
test.each([null,9_999_999n])('unknown or insufficient referral ledger %s never requests review',balance=>{
 const prepare=vi.fn(async()=>{});render(<ClaimPanel status="unavailable" referralBalance={balance} onPrepare={prepare}/>);referralDraft();expect((screen.getByRole('button',{name:'Review referral'}) as HTMLButtonElement).disabled).toBe(true);fireEvent.click(screen.getByRole('button',{name:'Review referral'}));expect(prepare).not.toHaveBeenCalled();
});
test.each(['9.999999','20.000001'])('referral amount %s outside native ledger bounds remains disabled',amount=>{
 const prepare=vi.fn(async()=>{});render(<ClaimPanel status="unavailable" referralBalance={20_000_000n} onPrepare={prepare}/>);referralDraft();fireEvent.change(screen.getByLabelText('Referral amount, USDC'),{target:{value:amount}});expect((screen.getByRole('button',{name:'Review referral'}) as HTMLButtonElement).disabled).toBe(true);fireEvent.click(screen.getByRole('button',{name:'Review referral'}));expect(prepare).not.toHaveBeenCalled();
});
test('the valve is its own warned action, offered only when records are unavailable and the valve is open',async()=>{
 const prepare=vi.fn(async()=>{}),market=address(recipient);
 const view=render(<ClaimPanel status="unavailable" reason="Your buy records are not available yet, so this claim cannot be checked. Try again later." market={market} bonus={{valve:true}} onPrepare={prepare}/>);
 expect(screen.getByText(/The valve pays without your buy records/)).toBeTruthy();expect(screen.queryByRole('button',{name:'Check your payout'})).toBeNull();
 fireEvent.click(screen.getByRole('button',{name:'Claim without records (valve)'}));await waitFor(()=>expect(prepare).toHaveBeenCalledWith({kind:'settle_position',market,allow:{valve:true}}));
 for(const props of [{status:'unavailable' as const,bonus:{valve:false}},{status:'unavailable' as const},{status:'ready' as const,bonus:{valve:true}}]){
  view.rerender(<ClaimPanel {...props} market={market} onPrepare={prepare}/>);expect(screen.queryByRole('button',{name:'Claim without records (valve)'})).toBeNull();
 }
});
test('App sends a valve draft only for an offered valve',async()=>{
 const query=new QueryClient({defaultOptions:{queries:{retry:false}}}),catalogue=projection.markets.map(row=>({market_id:row.market_id,question_key:row.question_key,terms_hash:row.terms_hash,original_terms:row.original_terms}) as NativeTermsInput);
 const prepare=vi.fn(async()=>{throw Error('native review unavailable');});const runtime={invalidate:()=>{},read:()=>null,prepare,list:async()=>[],track:async()=>{throw Error('not used');},resend:async()=>{throw Error('not used');},submit:async()=>{throw Error('not used');}} satisfies ClaimRuntime;
 const claims:AppClaims={runtime,market:address(recipient),marketId:projection.markets[0]!.market_id,status:'unavailable',reason:'records unavailable',bonus:{valve:true},referralBalance:null,pendingUnswept:null};
 const view=render(<QueryClientProvider client={query}><App endpoint={null} catalogue={catalogue} claims={claims}/></QueryClientProvider>);
 const valve=await screen.findByRole('button',{name:'Claim without records (valve)'},{timeout:10_000});await act(async()=>fireEvent.click(valve));
 expect(prepare).toHaveBeenCalledWith({kind:'settle_position',market:address(recipient),allow:{valve:true}});
 // A plain claim is not offered while the claim is not ready.
 expect(screen.queryByRole('button',{name:'Check your payout'})).toBeNull();
 view.rerender(<QueryClientProvider client={query}><App endpoint={null} catalogue={catalogue} claims={{...claims,bonus:undefined}}/></QueryClientProvider>);
 expect(screen.queryByRole('button',{name:'Claim without records (valve)'})).toBeNull();expect(prepare).toHaveBeenCalledOnce();view.unmount();query.clear();
});
test('App admits referral separately and rechecks ledger drift during the input render',async()=>{
 const query=new QueryClient({defaultOptions:{queries:{retry:false}}}),row=projection.markets[1]!,input={market_id:row.market_id,question_key:row.question_key,terms_hash:row.terms_hash,original_terms:row.original_terms} as NativeTermsInput;
 const prepare=vi.fn(async()=>{throw Error('native review unavailable');});const runtime={invalidate:()=>{},read:()=>null,prepare,list:async()=>[],track:async()=>{throw Error('not used');},resend:async()=>{throw Error('not used');},submit:async()=>{throw Error('not used');}} satisfies ClaimRuntime;
 const claims:AppClaims={runtime,market:address(recipient),marketId:row.market_id,status:'unavailable',referralBalance:20_000_000n,pendingUnswept:null};
 const view=render(<QueryClientProvider client={query}><App endpoint={null} catalogue={[input]} claims={claims}/></QueryClientProvider>);referralDraft();await act(async()=>fireEvent.click(screen.getByRole('button',{name:'Review referral'})));expect(prepare).toHaveBeenCalledOnce();
 view.rerender(<QueryClientProvider client={query}><App endpoint={null} catalogue={[input]} claims={{...claims,referralBalance:null}}/></QueryClientProvider>);referralDraft();fireEvent.click(screen.getByRole('button',{name:'Review referral'}));expect(prepare).toHaveBeenCalledOnce();view.unmount();query.clear();
});

// Referral ledger admission is independent of Position availability.
test('shared_referral_predicate_accepts_unavailable_position_and_rejects_malformed_native_bounds',()=>{
 const draft={kind:'claim_referral',recipient:address(recipient),amount:10_000_000n} as const;
 const claims={status:'unavailable',referralBalance:20_000_000n} as const;
 expect(referralClaimEnabled(claims,draft)).toBe(true);
 for(const delta of [{referralBalance:null},{referralBalance:0n},{referralBalance:9_999_999n},
  {referralBalance:-1n},{referralBalance:18446744073709551616n},
  {referralBalance:'20000000'},{referralBalance:20000000},{status:'loading'}]){
  expect(referralClaimEnabled({...claims,...delta} as any,draft)).toBe(false);
 }
 for(const delta of [{amount:0n},{amount:9_999_999n},{amount:20_000_001n},
  {amount:18446744073709551616n},{amount:10000000},{recipient:'not-an-address'}]){
  expect(referralClaimEnabled(claims,{...draft,...delta} as any)).toBe(false);
 }
});
