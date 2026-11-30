import {webcrypto} from 'node:crypto';
import {test,expect,vi} from 'vitest';
import {verifyNativeTerms,type NativeTermsInput} from '@flashpoint/client';
import {nativeProjection} from './fixtures/synthetic-wallet';
import {isPublicReconstruction,matchTeams,marketDisplay} from '../src/display/teams';
const threshold='9223372036854775808';
test.each(['91','1000','9223372036854775807'])('local fixture %s stays neutral',fixture_id=>{
 const source={source_id:7,fixture_id};expect(isPublicReconstruction(source)).toBe(false);
 expect(matchTeams(source)).toEqual({names:['Team 1','Team 2'],flags:['NeutralFlag','NeutralFlag'],publicReplay:false,date:null,caption:'Local test data'});
});
test('public identity controls names, flags, date and replay together',()=>{
 const source={source_id:7,fixture_id:threshold};expect(isPublicReconstruction(source)).toBe(true);
 const teams=matchTeams(source);expect(teams).toEqual({names:['England','Argentina'],flags:['EnglandFlag','ArgentinaFlag'],publicReplay:true,date:'2026-07-15',caption:'Replay of a real 2026 match'});
 expect(Object.isFrozen(teams)&&Object.isFrozen(teams.names)&&Object.isFrozen(teams.flags)).toBe(true);
 expect(isPublicReconstruction({...source,source_id:8})).toBe(false);
 expect(isPublicReconstruction(source,{items:[{},{}]})).toBe(false);
 expect(JSON.stringify(teams)).not.toContain('Participant');
});
test('actual SDK verified native questions map labels without changing canonical objects',async()=>{
 vi.stubGlobal('crypto',webcrypto);
 for(const row of nativeProjection.markets){
  const verified=await verifyNativeTerms(row),before=JSON.stringify([row,verified]);
  const display=marketDisplay(row,verified);
  expect(display.question).toBe(row.original_terms.question.predicate===1?'Who scores next? · 1st half':'Will Team 2 equalize before half-time?');
  expect(display.outcomes.map(o=>o.label)).toEqual(row.original_terms.question.predicate===1?['Team 1','Team 2','No goal']:['Yes','No']);
  expect(JSON.stringify(display)).not.toContain('Participant');expect(Object.isFrozen(display)).toBe(true);
  expect(JSON.stringify([row,verified])).toBe(before);
  for(const input of [{...row,market_id:'f'.repeat(64)},{...row,terms_hash:'f'.repeat(64)}])expect(marketDisplay(input,verified)).toEqual({question:'Awaiting verification',outcomes:[],verified:false});
  expect(marketDisplay(row,null)).toEqual({question:'Awaiting verification',outcomes:[],verified:false});
 }
});
// These are pure presentation controls; only the native fixture above proves SDK verification.
test('structured display branches: both periods and equalizer sides with public names',()=>{
 const base=nativeProjection.markets[0]!;
 for(const period of [1,2] as const)for(const side of [1,2] as const)for(const predicate of [0,1] as const){
  const input:NativeTermsInput={...base,original_terms:{...base.original_terms,source_id:7,fixture_id:threshold,question:{...base.original_terms.question,period,side,predicate}}};
  const snapshot={question:'canonical',period:'canonical',rules:'canonical',outcomes:[],score:null,evidence:'tracking-only' as const,marketId:input.market_id,termsHash:input.terms_hash};
  const display=marketDisplay(input,snapshot);
  expect(display.question).toBe(predicate===1?`Who scores next? · ${period===1?'1st':'2nd'} half`:`Will ${side===1?'England':'Argentina'} equalize before ${period===1?'half-time':'full-time'}?`);
  expect(display.outcomes.map(o=>o.label)).toEqual(predicate===1?['England','Argentina','No goal']:['Yes','No']);
 }
});
