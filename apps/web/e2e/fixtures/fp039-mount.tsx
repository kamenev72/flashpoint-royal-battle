/** Real App, local cache and a metadata-only MODEL wallet dialog. */
import {useSyncExternalStore} from 'react';
import {createRoot} from 'react-dom/client';
import {QueryClientProvider} from '@tanstack/react-query';
import {Dialog} from 'radix-ui';
import {App} from '../../src/app';
import type {AuthController} from '../../src/wallet/auth-controller';
import {ANALYTICS_ENDPOINT,WALLET} from './fp039-constants';
import {formatTokensQ64} from '../../src/display/tokens';
import type {Bridge} from './fp039-bridge';
import type {TimelineState} from './fp039-timeline';
import '../../src/styles/app.css';
import '../../src/styles/ds33.css';
import './fp039-wallet.css';

function money(micro:bigint):string{
 const cents=micro/10000n;return `${cents/100n}.${String(cents%100n).padStart(2,'0')}`;
}
/** The MODEL replay props of App: the canonical time control (with engine economics) and the
 * 5-minute payout delta. */
export function modelAppProps(bridge:Bridge){
 const deltaCache=new WeakMap<TimelineState,Map<string,ReadonlyMap<number,bigint|null>>>();
 const delta5=(marketId:string):ReadonlyMap<number,bigint|null>=>{
  const state=bridge.port.timeline(),key=state.keyOf(marketId);if(!key)return new Map();
  const snapshot=bridge.control.getSnapshot(),at=snapshot.committed,stop=state.stopAt(at.minute,at.sub??undefined),tick=snapshot.tick??0,binding=key+':'+stop+':'+tick;
  let cache=deltaCache.get(state);if(!cache){cache=new Map();deltaCache.set(state,cache);}
  let values=cache.get(binding);if(!values){values=new Map(state.market(key,stop,tick).outcomes.map((_outcome,index)=>[index,state.payoutDelta5(key,stop,index,tick)]));cache.set(binding,values);}return values;
 };
 // MODEL rows price every born market from the engine at the committed stop and tick (same source as the ticket's chain).
 const economicsOf=(marketId:string)=>{const state=bridge.port.timeline(),key=state.keyOf(marketId);if(!key)return null;const snapshot=bridge.control.getSnapshot(),at=snapshot.committed,model=state.market(key,state.stopAt(at.minute,at.sub??undefined),snapshot.tick??0);return model.status==='unborn'?null:model;};
 const control=Object.freeze({...bridge.control,economicsOf});
 return Object.freeze({timeControl:control,modelPayoutDelta5:delta5});
}
export function mountModelMatch(root:HTMLElement,bridge:Bridge,auth:AuthController):void{
 const runtime=Object.freeze({...bridge.runtime,walletSlot:<span className="fp039-wallet-label">Simulated wallet · no funds move</span>});
 // This stable element preserves App identity when only wallet chrome changes.
 const app=<App endpoint={bridge.marketsEndpoint} runtime={runtime} socialEndpoint={ANALYTICS_ENDPOINT} auth={auth} {...modelAppProps(bridge)} demoMode="local-rehearsal" onSnapshotMetrics={bridge.setMetrics}/>;
 function ModelMatch(){
  const shell=useSyncExternalStore(bridge.subscribeShell,bridge.shell,bridge.shell),request=shell.walletRequest;
  return <QueryClientProvider client={bridge.client}>{app}
   <Dialog.Root open={request!==null} onOpenChange={open=>{if(!open)bridge.resolveWallet(false);}}>
    <Dialog.Portal><Dialog.Overlay className="review-overlay"/>
     <Dialog.Content className="fp039-wallet-dialog">
      <div className="fp039-wallet-top"><span className="fp039-wallet-brand" aria-hidden="true">F</span><span>Simulated wallet</span><span className="fp039-wallet-model">MODEL</span></div>
      <p className="fp039-wallet-account">{WALLET.slice(0,4)}…{WALLET.slice(-4)} · TEST USDC</p>
      <Dialog.Title className="fp039-wallet-title">Simulated wallet request</Dialog.Title>
      <p className="fp039-wallet-question">{request?.question}</p>
      <dl className="fp039-wallet-details"><dt>Request</dt><dd>Buy {request?.outcomeLabel}</dd><dt>Amount</dt><dd>{request?money(request.gross):'—'} TEST USDC</dd><dt>Price frozen at</dt><dd>{request?.minute}</dd>{request?.tokensQ64!==undefined&&<><dt>Tokens</dt><dd>{formatTokensQ64(request.tokensQ64)}</dd></>}<dt>Balance change</dt><dd>None · simulation</dd></dl>
      <Dialog.Description className="fp039-wallet-note">Metadata simulation only. No funds move. No signature, transaction or balance change is proved.</Dialog.Description>
      <div className="fp039-wallet-actions"><button type="button" className="fp039-wallet-cancel" onClick={()=>bridge.resolveWallet(false)}>Cancel</button><button type="button" className="fp039-wallet-confirm" onClick={()=>bridge.resolveWallet(true)}>Confirm simulation</button></div>
     </Dialog.Content>
    </Dialog.Portal>
   </Dialog.Root>
  </QueryClientProvider>;
 }
 createRoot(root).render(<ModelMatch/>);
}
