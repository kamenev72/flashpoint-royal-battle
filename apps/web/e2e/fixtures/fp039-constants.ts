/** Public, local-only MODEL display and timing constants. */
import {address,getAddressDecoder} from '@solana/kit';
import {minuteLabel,positionRank,type MatchTimeControl,type TimeAt} from '../../src/markets/time-control';
import {MAX_ENTRY_GROSS,MODEL_COPY} from './fp039-timeline';
/** Hosts the MODEL entry runs on. vite.demo.config.ts defines __FP039_DEMO_HOSTS__ for the public demo
 * build; every other build (dev server, vitest) keeps the literal loopback host only. */
declare const __FP039_DEMO_HOSTS__:readonly string[]|undefined;
export const DEMO_HOSTS:readonly string[]=Object.freeze(typeof __FP039_DEMO_HOSTS__==='undefined'?['127.0.0.1']:[...__FP039_DEMO_HOSTS__]);
export const WALLET=address('11111111111111111111111111111111');
export const ANALYTICS_ENDPOINT='http://127.0.0.1:9911';
export const MODEL_GENESIS=getAddressDecoder().decode(new Uint8Array(32).fill(11));
export const KICKOFF_UNIX=BigInt(Date.UTC(2026,6,15,19,0,0)/1000);
export const HOLD_COMMIT_MS=150;
/** Operator 2026-10-25: the default replay runs 2× slower than in FP-039 (1× = 1 s per minute stop); 4× stays 4× the base. */
export const MS_PER_KEY=Object.freeze({1:1000,4:250} as const);
export const EVENT_DWELL=3,PILL_WINDOW_MINUTES=5,SESSION_TTL_MS=43200000;
export const MAX_GROSS=MAX_ENTRY_GROSS,RESULT_MIN_GROSS=10000000n,PUSH_SEQ_START=100;
export const EVIDENCE:MatchTimeControl['evidence']=Object.freeze({label:MODEL_COPY.banner,currency:MODEL_COPY.currency,wallet:MODEL_COPY.wallet});
export const compareKey=(a:TimeAt,b:TimeAt):number=>positionRank(a)-positionRank(b);
export function keyId(at:TimeAt):string{positionRank(at);return `${at.minute}${at.sub==='pre'?'-':at.sub==='post'?'+':''}`;}
export const keyLabel=minuteLabel;
