// Piggy bank -> boost (model/kop.ts, decision 2026-12-07), MODEL only: the match piggy bank, the
// player's points, the last scored round and the boost (live: the split if the match ended now; at
// full time: the boost for the next match, with what it does to the next ticket). Money is exact
// (MoneyValue) and static, as everywhere on the page.
import {formatUsdc} from '@flashpoint/client';
import {MoneyValue} from '../../components/money-value';
import {battleCopy as copy} from '../copy';
import {decimals} from '../model/kop';
import type {KopState} from '../source/model-source';

/** Exact USDC text (6 decimals) of a micro amount, as MoneyValue shows it. */
const usdc = (micro: number) => `${formatUsdc(BigInt(Math.floor(micro)), 'en')} USDC`;

export function KopPanel({kop, showRule}: Readonly<{kop: KopState; showRule: boolean}>) {
  const me = kop.me;
  const last = [...kop.results].reverse().find(r => me && (me.roundPoints.has(r.k) || me.linePicks.has(r.k) || r.rate > 0)) ?? null;
  const lastLine = last && me
    ? me.roundPoints.has(last.k)
      ? copy.kop.lastRound(last.k, decimals(me.roundPoints.get(last.k)!, 1), last.rate >= 3)
      : copy.kop.noPoints(last.k)
    : null;
  const seat = me ? (kop.ticketMicro + me.boostMicro) / kop.ticketMicro : 1;
  return <section className="battle-card battle-kop" aria-labelledby="battle-kop-title" data-finished={kop.finished ? '' : undefined}>
    <h3 id="battle-kop-title" className="battle-card-label">{copy.kop.title}</h3>
    {showRule ? <p className="battle-note">{copy.kop.rule}</p> : null}
    <dl className="battle-kop-facts">
      <div><dt>{copy.kop.piggy}</dt><dd><MoneyValue amount={BigInt(Math.floor(kop.piggyMicro))} unit="USDC"/></dd></div>
      {me ? <div><dt>{copy.kop.points}</dt><dd className="battle-mono">{decimals(me.points, 1)}</dd></div> : null}
      {me ? <div><dt>{kop.finished ? copy.kop.boostFinal : copy.kop.boostNow}</dt><dd className="battle-kop-boost"><MoneyValue amount={BigInt(Math.floor(me.boostMicro))} unit="USDC"/></dd></div> : null}
    </dl>
    {lastLine && last ? <p className="battle-kop-last" data-none={me?.roundPoints.has(last.k) ? undefined : ''}>{lastLine}</p> : null}
    {me && kop.finished && me.boostMicro > 0
      ? <div className="battle-kop-next">
          <p className="battle-card-label">{copy.kop.nextTitle}</p>
          <p className="battle-note">{copy.kop.next(usdc(kop.ticketMicro), usdc(me.boostMicro), decimals(seat, 2))}</p>
          <p className="battle-note">{copy.kop.boostNote}</p>
        </div>
      : null}
    <p className="battle-micro">{copy.moneyNote}</p>
  </section>;
}

/** The ticket split line for the lobby: what part of the ticket is the seat and the piggy bank. */
export function KopTicket({kop}: Readonly<{kop: KopState}>) {
  return <p className="battle-note">{copy.kop.split(usdc(kop.seatMicro), usdc(kop.piggyPerTicket))}</p>;
}
