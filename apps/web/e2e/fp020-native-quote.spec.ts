/** Fresh native quote obligations retained from FP-003 without frozen reports. */
import {test,expect} from '@playwright/test';
import {spawnSync} from 'node:child_process';
import {resolve,dirname} from 'node:path';
import {fileURLToPath} from 'node:url';

test('fresh_native_quote_preserves_poststate_signatures_and_positive_finality',async()=>{
 test.setTimeout(270000);
 const root=resolve(dirname(fileURLToPath(import.meta.url)),'../../..');
 const result=spawnSync('/usr/bin/python3',['-B','apps/web/e2e/fixtures/fp020-quote-context.py'],{cwd:root,encoding:'utf8',timeout:240000,maxBuffer:2000000});
 expect(result.error,'fresh localhost quote owner completed within its bound').toBeUndefined();
 expect(result.signal).toBeNull();expect(result.status,result.stderr).toBe(0);
 const report=JSON.parse(result.stdout);
 expect(report.schema).toBe('flashpoint.fp003.quote/v1');expect(report.evidence_class).toBe('simulated');expect(report.n).toBe(12);expect(report.cases).toHaveLength(12);
 expect(report.cleanup).toBe(true);expect(report.loopback_only).toBe(true);
 expect(report.cases.every((entry:any)=>entry.actual_poststate===true&&entry.signature_length===64&&Number.isSafeInteger(entry.finalized_slot)&&entry.finalized_slot>0)).toBe(true);
 for(const id of ['stale','paused','deadline']){
  expect(report.negative_cases.filter((entry:any)=>entry.id===id)).toHaveLength(1);
  expect(report.negative_cases.find((entry:any)=>entry.id===id)).toMatchObject({evidence:'actual-SBF',rejected:true});
 }
 expect(report.source_state_control).toEqual({intervened:true,rejected:true});
});
