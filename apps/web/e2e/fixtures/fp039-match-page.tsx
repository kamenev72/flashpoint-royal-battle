/** Local-only MODEL entry; the canonical controller owns every replay change. */
import type {MarketsProjection} from '@flashpoint/client';
import {socialFixture} from '../../tests/fixtures/social';
import base from './fp020-public.json';
import {ANALYTICS_ENDPOINT,MODEL_GENESIS,WALLET} from './fp039-constants';
import {installSocialModel} from '../../src/social/social-view';
import {createModelSocial} from './fp039-social';
import {createBridge,modelApiEndpoint,modelLocation} from './fp039-bridge';
import {createEnginePort} from './fp039-engine-port';
import {mountModelMatch} from './fp039-mount';
import {buildModelSeed} from './fp039-seed';
import {createTimelineState} from './fp039-timeline';

export async function start():Promise<void>{
 const located=modelLocation(location.href),root=document.getElementById('root');
 if(!root)throw Error('MODEL root missing');
 if(located.redirect){location.replace(located.redirect);return;}
 if(!located.allowed){root.textContent='MODEL preview is not available on this host.';return;}
 history.replaceState(history.state,'',located.url!);
 const timeline=await createTimelineState(),port=createEnginePort(timeline),seed=await buildModelSeed(base as MarketsProjection,timeline);
 const fixture=await socialFixture({marketId:timeline.markets[0].marketId,fixtureId:timeline.markets[0].row.original_terms.fixture_id});
 const session=await fixture.auth.login(),sessionStart=fixture.now*1000;let frameTime=0;
 // operator 2026-10-14 round 2: fictional MODEL SocialFi data (rolling snapshots); auth/edits/share stay with the shared fixture.
 const social=await createModelSocial({wallet:WALLET,endpoint:ANALYTICS_ENDPOINT,genesis:MODEL_GENESIS,base:fixture.fetch});installSocialModel(social.model);
 // One injected clock: auth's bound public fixture time plus rAF elapsed time.
 const now=()=>sessionStart+frameTime;
 const raf=(run:FrameRequestCallback)=>requestAnimationFrame(timestamp=>{frameTime=timestamp;run(now());});
 const bridge=createBridge({port,seed,marketsEndpoint:modelApiEndpoint(location.origin),initial:timeline.stops[timeline.stopAt(located.initialMinute??0,located.initialMinute===null||located.initialMinute===0?'post':undefined)],now,raf,caf:cancelAnimationFrame,sessionExpiresAt:Number(session.expiresAt)*1000});
 const nativeFetch=window.fetch.bind(window);
 window.fetch=(input,init)=>{
  const url=new URL(input instanceof Request?input.url:String(input),location.origin);
  if(url.origin===ANALYTICS_ENDPOINT)return social.fetch(url.href,init);
  if(url.origin===location.origin&&url.pathname==='/markets')return Promise.resolve(Response.json(bridge.projected()));
  if(url.origin===location.origin&&(url.pathname.startsWith('/fonts/')||url.pathname.startsWith('/assets/')||url.pathname.startsWith('/e2e/fixtures/')))return nativeFetch(input,init);
  return Promise.reject(Error('Nonlocal MODEL request refused'));
 };
 window.fp039=bridge.port;
 mountModelMatch(root,bridge,fixture.auth);
 window.addEventListener('pagehide',()=>{bridge.dispose();window.fetch=nativeFetch;installSocialModel(null);},{once:true});
}
