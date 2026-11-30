/** Cross-owner controls use the real MODEL engine and production presentation helpers. */
import {webcrypto} from 'node:crypto';
import {beforeAll,describe,expect,it} from 'vitest';
import {MarketsProjectionSchema,type AnalyticsHistoryRow,type MarketsProjection} from '@flashpoint/client';
import base from '../e2e/fixtures/fp020-public.json';
import {createTimelineState,type TimelineState} from '../e2e/fixtures/fp039-timeline';
import {followTarget,positionRank,termsIdentity,type MatchMoment} from '../src/markets/time-control';
import {momentStops,stepStop} from '../src/markets/scrub-model';
import {winsNowMultipleBps} from '../src/purchases/payout-estimate';
import {CURRENT_MONEY_SELECTORS,CURRENT_ROI_SELECTOR,CURRENT_QUESTION_SELECTOR,CURRENT_RULES_QUESTION_SELECTOR,findLeaks,findSurfaceLeaks,type CurrentMoneyContext,type DOMSurface} from './fixtures/chart-history';
const modules=import.meta.glob('../e2e/fixtures/fp039-*.ts');
async function owner<T>(name:string):Promise<T>{const load=modules[`../e2e/fixtures/fp039-${name}.ts`];expect(load,`U9 ${name} owner is missing`).toBeTypeOf('function');return await load() as T;}
let state:TimelineState;
beforeAll(async()=>{Object.defineProperty(globalThis,'crypto',{value:webcrypto,configurable:true});state=await createTimelineState();});
async function fixture(){const {buildModelSeed}=await owner<typeof import('../e2e/fixtures/fp039-seed')>('seed');return {seed:await buildModelSeed(base as MarketsProjection,state)};}
describe('FP039 parity between engine, store and production UI',()=>{
 it('future_price_scan_qualifies_only_unique_exact_current_money_text_and_keeps_rejected_surfaces',()=>{
  const selector=CURRENT_MONEY_SELECTORS.delta5,text='▲ +1.23 in 5′';
  const current:CurrentMoneyContext={frameIndex:37,committedIndex:37,expected:[{selector,text}]};
  const money:DOMSurface={kind:'text',value:text,selector,elementId:1,parentText:text,childElementCount:0,selectorCount:1,attributeName:null};
  expect(findSurfaceLeaks([money],['1.23'],current),'exact committed delta is current money').toEqual([]);
  const rejected:Readonly<{name:string;surfaces:readonly DOMSurface[];context:CurrentMoneyContext}>[]=[
   {name:'same price attribute on qualified parent',surfaces:[money,{...money,kind:'attribute',value:'1.23',attributeName:'data-price'}],context:current},
   ...['aria-label','aria-valuetext','title','alt'].map(attributeName=>({name:`bare price in ${attributeName} is still scanned`,surfaces:[money,{...money,kind:'attribute' as const,value:'Curve price 1.23',attributeName}],context:current})),
   {name:'outside chart price',surfaces:[money,{...money,value:'Curve price 1.23 TEST USDC/share',parentText:'Curve price 1.23 TEST USDC/share',selector:'.market-chart-price',elementId:2}],context:current},
   {name:'hidden arbitrary price',surfaces:[money,{...money,value:'1.23',parentText:'1.23',selector:'#hidden-price',elementId:2}],context:current},
   {name:'mixed future price in money parent',surfaces:[{...money,value:text+' · Curve price 1.23',parentText:text+' · Curve price 1.23'}],context:current},
   {name:'unexpected additional child',surfaces:[{...money,childElementCount:1}],context:current},
   {name:'different engine expectation',surfaces:[money],context:{...current,expected:[{selector,text:'▲ +1.24 in 5′'}]}},
   {name:'partial money text cannot qualify',surfaces:[{...money,value:'1.23'}],context:current},
   {name:'duplicate money node',surfaces:[money,{...money,elementId:2}],context:current},
   {name:'duplicate text on one money node',surfaces:[money,{...money}],context:current},
   {name:'duplicate empty money node counted by collector',surfaces:[{...money,selectorCount:2}],context:current},
   {name:'duplicate engine expectation',surfaces:[money],context:{...current,expected:[{selector,text},{selector,text}]}},
   {name:'unknown committed stop',surfaces:[money],context:{...current,committedIndex:-1}},
   {name:'behind frame never qualifies',surfaces:[money],context:{...current,frameIndex:36}},
   {name:'unlisted FX role never qualifies',surfaces:[{...money,selector:'.your-position-chip-fx'}],context:{...current,expected:[{selector:'.your-position-chip-fx',text}]}},
  ];
  for(const control of rejected)expect(findSurfaceLeaks(control.surfaces,['1.23'],control.context),control.name).toEqual(['1.23']);
  expect(findSurfaceLeaks([money],['1.23'],{...current,frameIndex:38}),'committed past at or before frame remains valid').toEqual([]);
  expect(findLeaks(text,['1.23']),'legacy matcher remains strict').toEqual(['1.23']);
 });
 it('future_price_surface_scan_preserves_intrinsic_attribute_units_without_cash_qualification',()=>{
  const current:CurrentMoneyContext={frameIndex:37,committedIndex:37,expected:[]};
  const attribute:DOMSurface={kind:'attribute',value:'',selector:CURRENT_MONEY_SELECTORS.payout,elementId:1,parentText:'',childElementCount:0,selectorCount:1,attributeName:'title'};
  for(const value of ['Current change +1.23%','Currently pays 1.23×','Currently pays ×1.23'])expect(findSurfaceLeaks([{...attribute,value}],['1.23'],current),value).toEqual([]);
  for(const value of ['Curve price 1.23','Current change +1.23% · Curve price 1.23','Currently pays 1.23× · Curve price 1.23'])expect(findSurfaceLeaks([{...attribute,value}],['1.23'],current),value).toEqual(['1.23']);
  expect(findSurfaceLeaks([{...attribute,value:'1.23',attributeName:'data-price'}],['1.23'],current)).toEqual(['1.23']);
  expect(findSurfaceLeaks([{...attribute,value:'Currently pays 1.23×'}],['1.23×'],current)).toEqual(['1.23×']);
  expect(findLeaks('Currently pays 1.23×',['1.23']),'legacy attribute matcher remains strict').toEqual(['1.23']);
 });
 it('future_price_surface_scan_qualifies_the_closed_current_cash_roles_only',()=>{
  const cases=[{selector:CURRENT_MONEY_SELECTORS.pool,text:'1.23'},{selector:CURRENT_MONEY_SELECTORS.payout,text:'≈ $1.23'},{selector:CURRENT_MONEY_SELECTORS.gain,text:'+$1.23 · +4%'},{selector:CURRENT_MONEY_SELECTORS.delta5,text:'▲ +$1.23 in 5′'}];
  for(const {selector,text} of cases){
   const money:DOMSurface={kind:'text',value:text,selector,elementId:1,parentText:text,childElementCount:0,selectorCount:1,attributeName:null},current:CurrentMoneyContext={frameIndex:37,committedIndex:37,expected:[{selector,text}]};
   expect(findSurfaceLeaks([money],['1.23'],current),selector).toEqual([]);
   expect(findSurfaceLeaks([money],['1.23'],{...current,expected:[]}),`${selector} requires engine expectation`).toEqual(['1.23']);
  }
 });
 it('future_price_scan_distinguishes_percent_units_and_keeps_mixed_price_attribute_controls',()=>{
  const options={numericUnit:'scalar' as const};
  expect(findLeaks('Change +3.8%', ['3.8'],options)).toEqual([]);
  expect(findLeaks('pays 1.65× · ×1.65', ['1.65'],options)).toEqual([]);
  expect(findLeaks('pays 1.65×', ['1.65×'],options)).toEqual(['1.65×']);
  expect(findLeaks('pays 1.65× · Curve price 1.65', ['1.65'],options)).toEqual(['1.65']);
  expect(findLeaks('Curve price 3.8 TEST USDC/share', ['3.8'],options)).toEqual(['3.8']);
  expect(findLeaks('data-price="3.8"', ['3.8'],options)).toEqual(['3.8']);
  expect(findLeaks('Change +3.8% · Curve price 3.8', ['3.8'],options)).toEqual(['3.8']);
  expect(findLeaks('Won · 70108515031090073554', ['Won','70108515031090073554'],options)).toEqual(['Won','70108515031090073554']);
  expect(findLeaks('Change +3.8%', ['3.8'])).toEqual(['3.8']);
 });
 it('future_whole_price_scan_rejects_identity_count_and_amount_preset_but_catches_price_surfaces',()=>{
  const current:CurrentMoneyContext={frameIndex:0,committedIndex:0,expected:[]};
  const surface:DOMSurface={kind:'text',value:'',selector:'span',elementId:1,parentText:'',childElementCount:0,selectorCount:0,attributeName:null};
  const marketId='a9a48f5cb6e7ad19c5942fae4f69cff5bf5c9de178b41135fb16affa8750190a';
  const unrelated:DOMSurface[]=[
   {...surface,kind:'attribute',attributeName:'data-market-id',value:marketId},
   {...surface,kind:'attribute',selector:'.ds35-mm-outcomes',attributeName:'data-count',value:'3'},
   {...surface,kind:'attribute',selector:'.ticket-outcomes',attributeName:'data-count',value:'3'},
   {...surface,kind:'attribute',selector:'svg[data-point-count]',attributeName:'data-point-count',value:'3'},
   {...surface,kind:'attribute',selector:'.market-chart-end',attributeName:'data-replay-head',value:'2'},
   {...surface,selector:'dd',value:marketId,parentText:marketId},
   {...surface,selector:'button',value:'5',parentText:'+5',numericUnit:'quick-usdc-amount'},
   {...surface,selector:'b',value:'5',parentText:'5',numericUnit:'percent'},
   {...surface,selector:'b',value:'6',parentText:'6',numericUnit:'rate'},
   {...surface,selector:'td',value:'68′ · #5',parentText:'68′ · #5',numericUnit:'chart-event-sequence'},
   {...surface,selector:'a',value:'T-6',parentText:'T-6',numericUnit:'trader-ordinal'},
   {...surface,selector:'a',kind:'attribute',attributeName:'title',value:'MODEL trader 6 · 43MJSYxTcRNCH5FqdSgM6PjKz9U4Jrtu9MzXd71xczWp',numericUnit:'trader-ordinal'},
   {...surface,selector:'span',value:'2 new markets',parentText:'2 new markets',numericUnit:'replay-event'},
  ];
  expect(findSurfaceLeaks(unrelated,['3','5','6'],current)).toEqual([]);
  const question={...surface,selector:CURRENT_QUESTION_SELECTOR,value:'Will Participant 2 equalize?',parentText:'Will Participant 2 equalize?',selectorCount:1},questionContext={...current,question:'Will Participant 2 equalize?',rulesQuestion:'Will Participant 2 equalize?'};
  for(const selector of [CURRENT_QUESTION_SELECTOR,CURRENT_RULES_QUESTION_SELECTOR]){
   const node={...question,selector};
   expect(findSurfaceLeaks([node],['2'],questionContext),`${selector} admits only the current question ordinal`).toEqual([]);
   expect(findSurfaceLeaks([{...node,value:node.value+' · Curve price 3.000 USDC',parentText:node.value+' · Curve price 3.000 USDC'}],['3.000'],questionContext),`${selector} mixed future price`).toEqual(['3.000']);
   expect(findSurfaceLeaks([node],['2'],{...questionContext,question:null,rulesQuestion:null}),`${selector} prebirth question is rejected`).toEqual(['2']);
  }
  const distinct={...questionContext,question:'Will Argentina equalize?',rulesQuestion:'Will Participant 2 equalize?'};
  expect(findSurfaceLeaks([{...question,selector:CURRENT_RULES_QUESTION_SELECTOR}],['2'],distinct),'the verified SDK terms question has its own exact role').toEqual([]);
  expect(findSurfaceLeaks([{...question,selector:CURRENT_RULES_QUESTION_SELECTOR,value:question.value+' · Curve price 3.000',parentText:question.parentText+' · Curve price 3.000'}],['3.000'],distinct),'the SDK question cannot hide a mixed future price').toEqual(['3.000']);
  const priceSurfaces:DOMSurface[]=[
   {...surface,value:'3',selector:'.ticket-outcome-price'},
   {...surface,kind:'attribute',attributeName:'aria-label',value:'Curve price 3 USDC per 1K tokens'},
   {...surface,kind:'attribute',attributeName:'title',value:'Curve price 3 USDC per 1K tokens'},
   {...surface,selector:'desc',value:'Y axis ticks: 3 USDC per 1K tokens'},
   {...surface,kind:'attribute',attributeName:'data-price',value:'3'},
   {...surface,kind:'attribute',attributeName:'data-gross-micro',value:'3'},
  ];
  for(const leaked of priceSurfaces)expect(findSurfaceLeaks([...unrelated,leaked],['3'],current),`${leaked.selector}/${leaked.attributeName}`).toEqual(['3']);
  for(const selector of ['.trade-amount-chips','.ds35-scrub','.market-area-question','.analytics-wallet']){
   const container={...surface,selector,value:'',parentText:'',childElementCount:1,numericUnit:'quick-usdc-amount' as const};
   const child={...surface,selector:'span',value:'Curve price 3 USDC per 1K tokens',parentText:'Curve price 3 USDC per 1K tokens',numericUnit:undefined,elementId:2};
   const attribute={...child,kind:'attribute' as const,attributeName:'data-price',value:'3',numericUnit:'quick-usdc-amount' as const};
   expect(findSurfaceLeaks([container,child],['3'],current),`${selector} nested price text`).toEqual(['3']);
   expect(findSurfaceLeaks([container,attribute],['3'],current),`${selector} nested financial attribute`).toEqual(['3']);
  }
  for(const attributeName of ['data-count','data-point-count','data-replay-head'])expect(findSurfaceLeaks([{...surface,kind:'attribute',attributeName,value:'3'}],['3'],current),`${attributeName} outside its structural owner`).toEqual(['3']);
  expect(findSurfaceLeaks([{...surface,selector:'a',kind:'attribute',attributeName:'title',value:'MODEL trader 6 · 43MJSYxTcRNCH5FqdSgM6PjKz9U4Jrtu9MzXd71xczWp · Curve price 6',numericUnit:'trader-ordinal'}],['6'],current),'trader identity title cannot mask a trailing price').toEqual(['6']);
  const minimum:DOMSurface={...surface,selector:'dd',moneyRole:'ticket-minimum',value:'1,862 tokens',parentText:'1,862 tokens'};
  const minimumCurrent={...current,minimumTokens:'1,862'};
  expect(findSurfaceLeaks([minimum],['1,862'],minimumCurrent),'only the independently priced current minimum is qualified').toEqual([]);
  for(const rejected of [{...minimum,kind:'attribute' as const,attributeName:'data-price',value:'1,862'},{...minimum,moneyRole:undefined},{...minimum,value:'1,862 tokens · Curve price 1,862',parentText:'1,862 tokens · Curve price 1,862'}])expect(findSurfaceLeaks([rejected],['1,862'],minimumCurrent),'minimum token rejection control').toEqual(['1,862']);
  expect(findSurfaceLeaks([{...minimum,value:'1,863 tokens',parentText:'1,863 tokens'}],['1,863'],minimumCurrent),'another minimum cannot inherit this preview').toEqual(['1,863']);
  expect(findSurfaceLeaks([minimum,{...minimum,elementId:2}],['1,862'],minimumCurrent),'duplicate minimum roles cannot qualify').toEqual(['1,862']);
  expect(findSurfaceLeaks([minimum],['1,862'],current),'stale or unbound minimum cannot qualify').toEqual(['1,862']);
  expect(findSurfaceLeaks([{...surface,selector:'.ticket-outcomes',kind:'attribute',attributeName:'data-count',value:'2 · Curve price 3'}],['3'],current),'appended price inside structural data-count remains scanned').toEqual(['3']);
  expect(findSurfaceLeaks([{...surface,selector:'svg[data-point-count]',kind:'attribute',attributeName:'data-point-count',value:'2 · Curve price 3'}],['3'],current),'appended price inside structural data-point-count remains scanned').toEqual(['3']);
  expect(findSurfaceLeaks([{...surface,selector:'.market-chart-end',kind:'attribute',attributeName:'data-replay-head',value:'2 · Curve price 3'}],['3'],current),'appended price inside replay-head remains scanned').toEqual(['3']);
  const birth={...surface,selector:'li',value:'12′ · Goal England · 1–0, 2 new markets',parentText:'12′ · Goal England · 1–0, 2 new markets'},born={...current,birthPhrases:['2 new markets']};
  expect(findSurfaceLeaks([birth],['2'],born),'current engine-admitted birth count is not a price').toEqual([]);
  expect(findSurfaceLeaks([{...birth,value:birth.value+' · Curve price 2',parentText:birth.parentText+' · Curve price 2'}],['2'],born),'birth count cannot mask appended price').toEqual(['2']);
  const impact:DOMSurface={...surface,selector:'p',moneyRole:'ticket-impact',value:'Price impact: 5 bps',parentText:'Price impact: 5 bps'},impactCurrent={...current,impactText:'Price impact: 5 bps'};
  expect(findSurfaceLeaks([impact],['5'],impactCurrent),'independently estimated current impact is not a future price').toEqual([]);
  expect(findSurfaceLeaks([{...impact,value:'Price impact: 5 bps · Curve price 5',parentText:'Price impact: 5 bps · Curve price 5'}],['5'],impactCurrent),'impact role cannot mask appended price').toEqual(['5']);
  expect(findSurfaceLeaks([impact],['5'],current),'an unbound impact cannot qualify').toEqual(['5']);
  const count:DOMSurface={...surface,selector:'span',tabCountRole:'holders',value:'6',parentText:'6'},countCurrent={...current,tabCounts:{positions:'1',holders:'6',activity:'4'}};
  expect(findSurfaceLeaks([count],['6'],countCurrent),'current MODEL holder count is not a price').toEqual([]);
  for(const rejected of [{...count,value:'7',parentText:'7'},{...count,value:'6 · Curve price 6',parentText:'6 · Curve price 6'},{...count,kind:'attribute' as const,attributeName:'data-price',value:'6'}])expect(findSurfaceLeaks([rejected],[rejected.value==='7'?'7':'6'],countCurrent),'holder count rejects a mismatched or financial surface').toHaveLength(1);
  expect(findSurfaceLeaks([count,{...count,elementId:2}],['6'],countCurrent),'duplicate holder count role is not qualified').toEqual(['6']);
 });
 it('Y tick qualification requires independently admitted exact and visual values on each typed surface',()=>{
  const axis=[{exact:'2',visual:'2.00'}],current:CurrentMoneyContext={frameIndex:12,committedIndex:12,expected:[],axis};
  const text:DOMSurface={kind:'text',selector:'text',axisIndex:0,value:'2.00',parentText:'2.00',childElementCount:0,elementId:1,selectorCount:0,attributeName:null};
  const aria:DOMSurface={...text,kind:'attribute',attributeName:'aria-label',value:'2 USDC per 1K tokens'};
  const title:DOMSurface={...text,selector:'title',value:'Y axis 2 USDC per 1K tokens'};
  const desc:DOMSurface={...text,selector:'desc',value:'Past price 1.500. Y axis ticks: 2 USDC per 1K tokens.',axisIndex:undefined};
  expect(findSurfaceLeaks([text,aria,title,desc],['2','2.00'],current)).toEqual([]);
  for(const bad of [{...text,value:'2.001',parentText:'2.001'},{...aria,value:'2.001 USDC per 1K tokens'},{...title,value:'Y axis 2.001 USDC per 1K tokens'},{...desc,value:'Y axis ticks: 2.001 USDC per 1K tokens.'}])expect(findSurfaceLeaks([bad],['2.001'],current),bad.selector).toEqual(['2.001']);
  expect(findSurfaceLeaks([{...text,axisIndex:1}],['2.00'],current),'extra axis tick is never qualified').toEqual(['2.00']);
  expect(findSurfaceLeaks([title,aria],['2'],{...current,frameIndex:11,committedIndex:12}),'a causal preview Y axis is verified against its preview, even while commit catches up').toEqual([]);
 });
 it('current_committed_roi_and_quote_are_qualified_only_at_their_engine_bound_cells',()=>{
  const roi:DOMSurface={kind:'text',value:'×2.37',selector:CURRENT_ROI_SELECTOR,elementId:1,parentText:'×2.37',childElementCount:0,selectorCount:8,attributeName:null,rowWallet:'wallet-a',rowView:'positions'};
  const context:CurrentMoneyContext={frameIndex:2,committedIndex:2,expected:[],roi:[{wallet:'wallet-a',view:'positions',text:'×2.37'}]};
  expect(findSurfaceLeaks([roi],['×2.37'],context)).toEqual([]);
  for(const rejected of [
   {name:'wrong wallet',surface:{...roi,rowWallet:'wallet-b'}},
   {name:'wrong view',surface:{...roi,rowView:'holders' as const}},
   {name:'price outside ROI cell',surface:{...roi,selector:'.market-chart-price'}},
   {name:'price in financial attribute',surface:{...roi,kind:'attribute' as const,attributeName:'data-price'}},
   {name:'mixed parent',surface:{...roi,parentText:'×2.37 · Curve price 2.37'}},
  ])expect(findSurfaceLeaks([rejected.surface],['×2.37'],context),rejected.name).toEqual(['×2.37']);
  expect(findSurfaceLeaks([roi,{...roi,elementId:2}],['×2.37'],context),'duplicate wallet ROI cannot qualify').toEqual(['×2.37']);
  expect(findSurfaceLeaks([roi],['×2.37'],{...context,committedIndex:3}),'future ROI cannot qualify').toEqual(['×2.37']);
  const average:DOMSurface={kind:'text',value:'17.554',selector:CURRENT_MONEY_SELECTORS.ticketAvg,elementId:3,parentText:'$17.554 / 1K tokens',childElementCount:1,selectorCount:1,attributeName:null};
  const quote={...context,expected:[{selector:CURRENT_MONEY_SELECTORS.ticketAvg,text:'17.554',parentText:'$17.554 / 1K tokens',childElementCount:1}]};
  expect(findSurfaceLeaks([average],['17.554'],quote)).toEqual([]);
  expect(findSurfaceLeaks([{...average,parentText:'$17.554 / 1K tokens · future price 17.554'}],['17.554'],quote)).toEqual(['17.554']);
  expect(findSurfaceLeaks([average,{...average,kind:'attribute',attributeName:'title',value:'Curve price 17.554'}],['17.554'],quote)).toEqual(['17.554']);
 });
 it('Follow fallback and births agree with the engine at every one of the 99 stops',async()=>{
  const {seed}=await fixture();expect(state.stops).toHaveLength(99);let selected:string|null=null,from=state.stops[0];
  for(const stop of state.stops){
   const target=followTarget({markets:seed.markets,from,to:stop,selectedId:selected,follow:true});
   expect(target,`Follow at ${stop.minute}/${stop.sub}`).toBe(state.fallbackMarket(stop.index)===null?null:seed.ids.get(state.fallbackMarket(stop.index)!)!);
   expect(seed.markets.filter(m=>positionRank(m.birth)===positionRank(stop)).map(m=>seed.specOf.get(m.marketId))).toEqual(state.born(stop.index));
   expect(followTarget({markets:seed.markets,from:stop,to:stop,selectedId:null,follow:false})).toBe(target);selected=target;from=stop;
  }
 });
 it('wins-now multiples equal SideView at every open stop for every market and outcome',()=>{
  let checks=0;
  for(const stop of state.stops)for(const key of state.existing(stop.index)){
   const market=state.market(key,stop.index);if(market.status!=='open')continue;
   for(const side of state.sides(key,stop.index)){checks++;expect(winsNowMultipleBps({reserveR:market.reserveR,supply:market.outcomes[side.outcome].s,price:side.priceQ64}),`${key}/${stop.index}/${side.outcome}`).toBe(side.multipleBps);}
  }
  expect(checks).toBeGreaterThan(100);
 });
 it('content pushes equal discrete-key changes with ten total snapshots including the initial one',async()=>{
  const {seed}=await fixture(),{buildProjectionContent,createProjectionPusher}=await owner<typeof import('../e2e/fixtures/fp039-projection')>('projection'),writes:MarketsProjection[]=[],pusher=createProjectionPusher(p=>writes.push(p));
  pusher.pushIfChanged(state.stops[0],buildProjectionContent(seed,state,0));const initial=writes.length;let previous=state.discreteKey(0),changes=0;
  for(const stop of state.stops){const key=state.discreteKey(stop.index);if(key!==previous)changes++;previous=key;pusher.pushIfChanged(stop,buildProjectionContent(seed,state,stop.index));}
  expect(writes.length-initial).toBe(changes);expect(changes).toBe(9);expect(writes).toHaveLength(10);
  expect(pusher.pushes().map(p=>p.key)).toEqual(['0-','0+','12+','38+','45+','46','68+','88+','89+','90+']);
 });
 it('second cutoff and stop membership select the same events including a user pre-stop entry',()=>{
  const after=state.withEntry({market:'eq-arg-h1',outcome:0,grossMicro:25000000n,stop:state.stopAt(38,'pre'),id:'membership-pre'}).state;
  for(const timeline of [state,after])for(const stop of timeline.stops)for(const market of timeline.markets){
   const cutoff=stop.minute*60-(stop.sub==='pre'?1:0),events=timeline.history(market.key);
   expect(events.filter(event=>event.second<=cutoff)).toEqual(timeline.visibleHistory(market.key,stop.index));
  }
 });
 it('native terms cache identity survives a real schema parse and JSON key reordering',async()=>{
  const {seed}=await fixture(),{buildProjectionContent}=await owner<typeof import('../e2e/fixtures/fp039-projection')>('projection');
  const dto={...buildProjectionContent(seed,state,state.stopAt(70)),cursor:{seq:'123'},context_slot:'123'},parsed=MarketsProjectionSchema.parse(JSON.parse(JSON.stringify(dto)));
  for(const row of parsed.markets){const original=seed.rows.get(seed.specOf.get(row.market_id)!)!;expect(termsIdentity(row)).toBe(termsIdentity(original));const reordered={...row,original_terms:Object.fromEntries(Object.entries(row.original_terms).reverse()) as typeof row.original_terms};expect(termsIdentity(reordered)).toBe(termsIdentity(original));}
 });
 it('stepMoment uses the scrubber moment-stop owner for both directions at all 99 stops',async()=>{
  const {seed}=await fixture(),{createEnginePort}=await owner<typeof import('../e2e/fixtures/fp039-engine-port')>('engine-port'),{createBridge}=await owner<typeof import('../e2e/fixtures/fp039-bridge')>('bridge'),port=createEnginePort(state),bridge=createBridge({port,seed,marketsEndpoint:'http://127.0.0.1:4180',initial:state.stops[0]});
  try{const moments=bridge.control.getMoments() as readonly MatchMoment[],stops=momentStops(moments);
   for(const at of state.stops)for(const direction of [-1,1] as const){bridge.control.seek(at.minute,at.sub===null?{phase:'commit'}:{phase:'commit',sub:at.sub});const target=stepStop(stops,at,direction);bridge.control.stepMoment(direction);expect(bridge.control.getSnapshot().committed).toEqual(target?.at??at);}
  }finally{bridge.dispose();}
 });
 it('real analytics activity, holders and results contain only committed economic events',async()=>{
  const {seed}=await fixture(),{createEnginePort}=await owner<typeof import('../e2e/fixtures/fp039-engine-port')>('engine-port'),{createModelAnalytics}=await owner<typeof import('../e2e/fixtures/fp039-analytics')>('analytics'),port=createEnginePort(state),analytics=createModelAnalytics({port,seed,sessionStartUnix:1791892800n});
  for(const stop of state.stops)for(const key of state.existing(stop.index)){
   const data=analytics.dataAt(seed.ids.get(key)!,stop.index),events=state.visibleHistory(key,stop.index),grossByWallet=new Map<string,bigint>();
   const history=data.history.rows as readonly AnalyticsHistoryRow[];
   expect(data.activity.rows.every(row=>row.kind==='activity'&&Number(row.causal_id.slot)<=stop.index)).toBe(true);
   expect(data.activity.rows).toHaveLength(events.filter(event=>event.kind==='buy').length);
   for(const row of history)if(row.authority!==null&&Number(row.causal_id.slot)<=stop.index)grossByWallet.set(row.authority,(grossByWallet.get(row.authority)??0n)+BigInt(row.gross_micro??'0'));
   for(const collection of [data.positions,...data.holdersByOutcome.values()])for(const row of collection.rows){expect('wallet' in row).toBe(true);if('wallet' in row&&'gross_micro' in row)expect(row.gross_micro).toBe(String(grossByWallet.get(row.wallet)??0n));}
   if(state.market(key,stop.index).result===null){expect(data.profits.rows).toHaveLength(0);expect(data.multiples.rows).toHaveLength(0);}
  }
 });
});
