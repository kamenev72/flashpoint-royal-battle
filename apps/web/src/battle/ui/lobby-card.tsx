// Lobby: entry, players, join countdown and Join, for not_joined / joining / joined_waiting /
// join_closed / awaiting_start. The pot before kickoff is tickets x entry (Battle.pot stays 0 on
// chain until start). Money is exact (MoneyValue), never animated.
import {MoneyValue} from '../../components/money-value';
import {Button} from '../../components/ui/button';
import {battleCopy as copy} from '../copy';
import type {UiState} from '../model/screen-state';
import type {ChainClock} from '../source/types';
import type {KopState} from '../source/model-source';
import {Countdown} from './countdown';
import {KopTicket} from './kop-panel';
import {Lives} from './lives';

type LobbyState = Extract<UiState, Readonly<{kind: 'not_joined' | 'joining' | 'joined_waiting' | 'join_closed' | 'awaiting_start'}>>;

export function LobbyCard({ui, clock, onJoin, model, wallet, kop = null}: Readonly<{ui: LobbyState; clock: ChainClock; onJoin: () => void; model: boolean; wallet: boolean; kop?: KopState | null}>) {
  const v = ui.view;
  const open = ui.kind === 'not_joined' || ui.kind === 'joining' || ui.kind === 'joined_waiting';
  const entered = v.player.kind === 'entered';
  return <section className="battle-card battle-lobby" aria-labelledby="battle-lobby-title">
    <h3 id="battle-lobby-title" className="battle-card-label">{copy.lobby.title}</h3>
    <dl className="battle-lobby-facts">
      <div><dt>{kop ? copy.kop.ticket : copy.lobby.entry}</dt><dd className="battle-lobby-entry"><MoneyValue amount={kop ? BigInt(kop.ticketMicro) : v.entryAmount} unit="USDC"/></dd></div>
      <div><dt>{copy.lobby.players}</dt><dd>{v.players} <span className="battle-muted">· {copy.lobby.minimum(v.minPlayers)}</span></dd></div>
    </dl>
    {kop ? <KopTicket kop={kop}/> : null}
    {open ? <Countdown deadline={v.joinDeadline} clock={clock} stale={false} label={copy.lobby.closesIn} name={copy.lobby.title} size="lg"/> : <p className="battle-note">{copy.lobby.closed}</p>}
    <p className="battle-note">{copy.lobby.kickoff}</p>
    {(ui.kind === 'join_closed' || ui.kind === 'awaiting_start') && ui.willCancel ? <p className="battle-warning">{copy.lobby.willCancel}</p> : null}
    {entered && v.player.kind === 'entered'
      ? <p className="battle-lobby-joined"><Lives lives={v.player.lives} max={v.player.maxLives}/> <span>{copy.lobby.joined(v.player.tickets)}</span></p>
      : open && !wallet ? <p className="battle-note">{copy.lobby.noWallet}</p>
      : open ? <div className="battle-actions">
          <Button variant="primary" loading={ui.kind === 'joining'} onClick={onJoin} data-action-key="join">{ui.kind === 'joining' ? copy.lobby.joinBusy : copy.lobby.join}</Button>
        </div> : null}
    <p className="battle-micro">{model ? copy.moneyNote : copy.devnetMoneyNote}</p>
  </section>;
}
