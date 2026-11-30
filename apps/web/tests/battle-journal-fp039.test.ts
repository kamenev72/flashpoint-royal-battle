import {describe, expect, it} from 'vitest';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {deriveBirths, parseJournal, schedule, type JournalEvent} from '@flashpoint/client/battle/journal';
import {FP039_MATCH} from '../e2e/fixtures/fp039-match-script';

// The SDK owns the journal file (FP-066); this test binds its facts to the scripted match the demo plays.
const text=readFileSync(resolve(import.meta.dirname,'../../../clients/ts/src/battle/journal/journals/fp039.json'),'utf8');

describe('FP039 battle journal (MODEL)', () => {
 it('parses through the @flashpoint/client/battle/journal export and carries the scripted facts', () => {
  const r=parseJournal(text);
  if(!r.ok)throw new Error(JSON.stringify(r.error));
  const j=r.journal,events=j.events;
  expect([j.journal_id,j.evidence,j.source.ref]).toEqual(['fp039','model','apps/web/e2e/fixtures/fp039-match-script.ts']);
  expect(j.teams).toEqual(FP039_MATCH.teams);
  const goals=events.filter((e):e is Extract<JournalEvent,{kind:'goal'}>=>e.kind==='goal');
  const scripted=FP039_MATCH.events.flatMap(e=>e.kind==='goal'?[e]:[]);
  expect(goals.map(g=>[g.clock_s/60,g.team])).toEqual(scripted.map(g=>[g.minute,g.side]));
  // A scripted review window is a goal under VAR from the start: var_start at the goal, var_end (stands) at review.until.
  for(const g of scripted){
   const goal=goals.find(x=>x.clock_s===g.minute*60)!;
   const after=events.slice(goal.seq,goal.seq+2);
   if(g.review===null){expect(after.some(e=>e.kind==='var_start'&&e.ref===goal.seq)).toBe(false);continue;}
   expect(after.map(e=>[e.kind,e.clock_s,'ref' in e?e.ref:null,'decision' in e?e.decision:null])).toEqual([['var_start',goal.clock_s,goal.seq,null],['var_end',g.review.until*60,goal.seq,'stands']]);
  }
  expect(events.filter(e=>e.kind==='half_time'||e.kind==='full_time').map(e=>[e.kind,e.clock_s])).toEqual([['half_time',45*60],['full_time',90*60]]);
  expect(deriveBirths(j,schedule(j,0)).births).toHaveLength(8);
 });
});
