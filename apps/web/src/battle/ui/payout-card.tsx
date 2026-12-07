// Settlement: claim (final_claim / final_claimed / final_out / final_watch), the pending full
// time (ended, optional permissionless finalize) and refunds (cancelled). Amounts are exact
// (components/money-value.tsx) and static: no animated or intermediate money values. In MODEL
// every settlement card carries the test-money note next to the amount (DS3 §7).
import {MoneyValue} from '../../components/money-value';
import {Button} from '../../components/ui/button';
import {CheckIcon} from '../../components/icons';
import {battleCopy as copy} from '../copy';
import type {UiState} from '../model/screen-state';

type PayoutState = Extract<UiState, Readonly<{kind: 'final_claim' | 'final_claimed' | 'final_out' | 'final_watch' | 'ended' | 'cancelled'}>>;

export type PayoutActions = Readonly<{onClaim: () => void; onRefund: () => void; onFinalize: () => void}>;

function Amount({label, amount}: Readonly<{label: string; amount: bigint | null}>) {
  return <div className="battle-amount"><p className="battle-card-label">{label}</p><p className="battle-amount-value"><MoneyValue amount={amount} unit="USDC"/></p></div>;
}

function Done({children}: Readonly<{children: string}>) {
  return <p className="battle-done"><CheckIcon/> <span>{children}</span></p>;
}

/** `kopRefund`: the MODEL piggy-bank share refunded after a cancel (model/kop.ts), null without the piggy bank. */
export function PayoutCard({ui, actions, model, kopRefund = null}: Readonly<{ui: PayoutState; actions: PayoutActions; model: boolean; kopRefund?: bigint | null}>) {
  const v = ui.view, p = v.player;
  const outAt = p.kind === 'entered' ? p.outAtRound : null;
  let body;
  switch (ui.kind) {
    case 'final_claim':
      body = <>
        <Amount label={copy.payout.prize} amount={ui.prize}/>
        <div className="battle-actions">
          <Button variant="primary" loading={ui.pending} onClick={actions.onClaim} data-action-key="claim">{ui.pending ? copy.payout.claimBusy : copy.payout.claim}</Button>
        </div>
        <p className="battle-note">{copy.payout.splitNote}</p>
      </>;
      break;
    case 'final_claimed':
      body = <><Amount label={copy.payout.prize} amount={ui.prize}/><Done>{model ? copy.payout.claimedModel : copy.payout.claimed}</Done></>;
      break;
    case 'final_out':
    case 'final_watch':
      body = <>
        {ui.kind === 'final_out' ? <p className="battle-note">{copy.payout.outIn(outAt)}</p> : null}
        <Amount label={copy.payout.perSurvivor} amount={ui.prize}/>
        <p className="battle-note">{copy.payout.survivors(v.alive, v.aliveTickets)} · {copy.payout.splitNote}</p>
      </>;
      break;
    case 'ended':
      body = <>
        {ui.estimate === null ? <p className="battle-note">{copy.payout.noSurvivors}</p> : <Amount label={copy.payout.estimate} amount={ui.estimate}/>}
        <p className="battle-note">{copy.payout.estimateNote} {copy.payout.survivors(v.alive, v.aliveTickets)}.</p>
        {ui.finalizeAvailable || ui.pending
          ? <div className="battle-actions">
              <Button variant="secondary" loading={ui.pending} onClick={actions.onFinalize} data-action-key="finalize">{ui.pending ? copy.payout.finalizeBusy : copy.payout.finalize}</Button>
              <p className="battle-note">{copy.payout.finalizeNote}</p>
            </div>
          : p.kind === 'entered' && !p.out ? <p className="battle-note">{copy.payout.finalizeSoon}</p> : null}
      </>;
      break;
    case 'cancelled':
      body = <>
        <p className="battle-note">{copy.cancel[ui.reason] ?? copy.cancelUnknown}</p>
        {ui.refund !== null
          ? <>
              <Amount label={copy.payout.refundAmount} amount={ui.refund}/>
              <div className="battle-actions">
                <Button variant="primary" loading={ui.pending} onClick={actions.onRefund} data-action-key="refund">{ui.pending ? copy.payout.refundBusy : copy.payout.refund}</Button>
              </div>
            </>
          : ui.refunded ? <><Amount label={copy.payout.refundAmount} amount={p.kind === 'entered' ? v.entryAmount * BigInt(p.tickets) : v.entryAmount}/><Done>{copy.payout.refunded}</Done></>
          : <p className="battle-note">{copy.payout.refundWatch}</p>}
        {kopRefund !== null && kopRefund > 0n ? <Amount label={copy.kop.refund} amount={kopRefund}/> : null}
      </>;
      break;
  }
  return <section className="battle-card battle-payout" data-kind={ui.kind} aria-labelledby="battle-payout-title">
    <h3 id="battle-payout-title" className="battle-card-label">{ui.kind === 'cancelled' ? copy.payout.refundTitle : copy.payout.title}</h3>
    {body}
    <p className="battle-micro">{model ? copy.moneyNote : copy.devnetMoneyNote}</p>
  </section>;
}
