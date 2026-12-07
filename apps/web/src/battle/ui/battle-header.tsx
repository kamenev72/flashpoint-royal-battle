// Page header: brand, title, mode badge, rules and the wallet slot. In MODEL mode the wallet is a
// labelled placeholder for the simulated signer, and the MODEL label sits right under the header on
// every view. The devnet viewer has no wallet at all (decision 2026-11-28 #3): its badge and label
// say it reads Solana devnet and moves test tokens only.
import {BrandMark} from '../../components/brand/brand-mark';
import {Badge} from '../../components/ui/badge';
import {shortAddress} from '../../display/format';
import {battleCopy as copy} from '../copy';
import {RulesDialog} from './rules-dialog';

export type WalletSlot = Readonly<{kind: 'model'; address: string | null} | {kind: 'devnet'}>;

export function BattleHeader({wallet, kop = false}: Readonly<{wallet: WalletSlot; kop?: boolean}>) {
  const model = wallet.kind === 'model';
  return <>
    <header className="battle-header">
      {/* Decorative here: the heading names the page "Flashpoint Battle" and shows "Battle" next to the wordmark. */}
      <BrandMark aria-hidden="true"/>
      <h1 className="battle-title"><span className="ui-visually-hidden">{copy.titleBrand} </span>{copy.titleShort}</h1>
      <Badge variant="neutral" className="battle-model-badge">{model ? copy.modelBadge : copy.devnetBadge}</Badge>
      <div className="battle-header-tools">
        <RulesDialog model={model} kop={kop}/>
        <p className="battle-wallet">
          {wallet.kind === 'devnet' ? copy.wallet.devnet
            : wallet.address === null ? copy.wallet.spectator
            : <><span className="battle-wallet-kind">{copy.wallet.model}</span> <span className="battle-wallet-address">{shortAddress(wallet.address)}</span></>}
        </p>
      </div>
    </header>
    <p className="battle-model-label">{model ? copy.modelLabel : copy.devnetLabel}</p>
  </>;
}
