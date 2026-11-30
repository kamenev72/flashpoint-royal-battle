// What anyone can check from the Battle account (model/verify.ts): the money and the rules
// recomputed from the account's own fields, on devnet also the vault's balance, and
// sha256(journal) == Battle.match_id. Amounts here are the program's base units (6 decimals), so
// every number can be compared with the account bytes. On devnet the program, battle and vault
// addresses link to Solana Explorer.
import {FLASHPOINT_BATTLE_PROGRAM_ADDRESS} from '@flashpoint/client/battle/generated';
import {battleCopy as copy} from '../copy';
import {hex, type JournalView} from '../model/journal-view';
import {verifyBattle} from '../model/verify';
import type {VaultRead} from '../source/devnet-read';
import type {BattleAccount} from '../source/types';

export type VerifySource = Readonly<{kind: 'model'; seed: number} | {kind: 'devnet'; slot: bigint; vault: VaultRead | null}>;

export function explorerUrl(address: string): string {
  return `https://explorer.solana.com/address/${address}?cluster=devnet`;
}

function Account({label, address}: Readonly<{label: string; address: string}>) {
  return <span className="battle-verify-account">{label}{' '}
    <a className="battle-mono battle-hash" href={explorerUrl(address)} target="_blank" rel="noreferrer noopener">{address}</a></span>;
}

export function VerifyPanel({battle, address, journal, source}: Readonly<{battle: BattleAccount; address: string; journal: JournalView | null; source: VerifySource}>) {
  const results = verifyBattle(battle, source.kind === 'devnet' ? source.vault : null);
  const matchId = hex(battle.matchId);
  return <section className="battle-card battle-verify" aria-labelledby="battle-verify-title">
    <h3 id="battle-verify-title" className="battle-card-label">{copy.verify.title}</h3>
    <p className="battle-micro">{copy.verify.units}</p>
    <ul className="battle-verify-checks">
      {results.map(r => <li key={r.id} data-check={r.id} data-status={r.status}>
        <span className="battle-verify-name">{copy.verify.checks[r.id]}</span>{' '}
        <strong className="battle-check" data-ok={r.status === 'pass' ? 'true' : r.status === 'fail' ? 'false' : undefined}>{copy.verify.status[r.status]}</strong>
        <span className="battle-mono battle-muted battle-verify-terms">{r.detail}</span>
      </li>)}
    </ul>
    <dl className="battle-verify-facts">
      <div>
        <dt>{copy.verify.journal}</dt>
        {journal ? <dd><span className="battle-mono battle-hash">{copy.verify.sha} {journal.sha256}</span>{' '}
          <strong data-ok={journal.sha256 === matchId ? 'true' : 'false'} className="battle-check">{journal.sha256 === matchId ? `✓ ${copy.verify.matches}` : `✗ ${copy.verify.differs}`}</strong></dd>
          : <dd>{copy.verify.noJournal} <span className="battle-mono battle-hash battle-muted">match_id {matchId}</span></dd>}
      </div>
      <div>
        <dt>{copy.verify.source}</dt>
        {source.kind === 'model'
          ? <dd>{copy.verify.model(source.seed)} <span className="battle-muted">{copy.verify.battle} <span className="battle-mono battle-hash">{address}</span>.</span></dd>
          : <dd className="battle-verify-accounts">
            <span>{copy.verify.devnet(source.slot)}</span>
            <Account label={copy.verify.program} address={FLASHPOINT_BATTLE_PROGRAM_ADDRESS}/>
            <Account label={copy.verify.battle} address={address}/>
            <Account label={copy.verify.vault} address={battle.vault}/>
          </dd>}
      </div>
    </dl>
  </section>;
}
