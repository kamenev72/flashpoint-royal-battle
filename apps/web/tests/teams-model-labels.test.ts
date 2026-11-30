// FP-060 1c: the MODEL relabels in display/teams.ts ("Who wins? · Full match" / Draw, "Who takes the lead? · before FT" /
// Nobody) are chosen by term shape. Protocol-shaped keeper rows (opening_seq >= 1, current-period questions) must keep
// the protocol labels "Who scores next?" / "No goal" and "Will X equalize…?" / Yes, No.
import {expect,test} from 'vitest';
import type {ImmutableTerms,NativeTermsInput} from '@flashpoint/client';
import base from '../e2e/fixtures/fp020-public.json';
import {marketDisplay} from '../src/display/teams';
import {nativeProjection} from './fixtures/synthetic-wallet';

type Terms=NativeTermsInput['original_terms'];
const verifiedFor=(row:NativeTermsInput)=>({marketId:row.market_id,termsHash:row.terms_hash} as ImmutableTerms);
const MODEL=/Who wins\?|Who takes the lead\?|Draw|Nobody/;
function shaped(row:NativeTermsInput,patch:Partial<Terms>,question?:Partial<Terms['question']>):NativeTermsInput {
 return {...row,original_terms:{...row.original_terms,...patch,question:{...row.original_terms.question,...question}}};
}
const label=(row:NativeTermsInput)=>{const d=marketDisplay(row,verifiedFor(row));return [d.question,...d.outcomes.map(o=>o.label)].join(' | ');};

test('keeper fixture rows keep the protocol question and outcome labels',()=>{
 const rows=[...(base as unknown as {markets:NativeTermsInput[]}).markets,...nativeProjection.markets];expect(rows.length).toBeGreaterThan(0);
 for(const row of rows){const text=label(row);expect(text).not.toMatch(MODEL);expect(text).toMatch(/^(Who scores next\? · (1st|2nd) half \| .+ \| .+ \| No goal|Will .+ equalize before (half|full)-time\? \| Yes \| No)$/);}
});

test('protocol-shaped next-goal rows never take the MODEL winner or lead labels',()=>{
 const ng=(base as unknown as {markets:NativeTermsInput[]}).markets.find(row=>row.original_terms.question.predicate===1)!;
 const cases:[Partial<Terms>,Partial<Terms['question']>][]=[
  // A first-half question opened at a level non-zero score in the first half (the keeper's current period).
  [{opening_seq:'3',opening_clock_ms:'2280000',observed_birth_score:[1,1]},{period:1}],
  // A second-half question opened in the second half at a level score.
  [{opening_seq:'9',opening_clock_ms:'3000000',observed_birth_score:[1,1]},{period:2}],
  // A second-half question opened at 0-0 (any clock) and at the first sequence.
  [{opening_seq:'1',opening_clock_ms:'2700000',observed_birth_score:[0,0]},{period:2}],
  [{opening_seq:'1',opening_clock_ms:'2880000',observed_birth_score:[2,1]},{period:2}],
 ];
 for(const [patch,question] of cases){
  const text=label(shaped(ng,patch,question));
  expect(text,JSON.stringify(patch)).not.toMatch(MODEL);expect(text).toMatch(/^Who scores next\? · (1st|2nd) half \| .+ \| .+ \| No goal$/);
 }
 // Positive controls: the two MODEL shapes (opening_seq 0; period-2 row opened in the first half at a level score).
 expect(label(shaped(ng,{opening_seq:'0',opening_clock_ms:'0',observed_birth_score:[0,0]},{period:2}))).toMatch(/^Who wins\? · Full match \| .+ \| .+ \| Draw$/);
 expect(label(shaped(ng,{opening_seq:'3',opening_clock_ms:'2280000',observed_birth_score:[1,1]},{period:2}))).toMatch(/^Who takes the lead\? · before FT \| .+ \| .+ \| Nobody$/);
});
