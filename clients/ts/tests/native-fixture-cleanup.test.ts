/** Public synthetic children exercise the existing pipe/group owner, never a validator. */
import test, {type TestContext} from 'node:test';
import assert from 'node:assert/strict';
import {existsSync,mkdirSync,mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {startNativeMoneyFixture} from '../tools/run-tests.mjs';

const root=resolve(dirname(fileURLToPath(import.meta.url)),'../../../..');
const closeInput={schema:'flashpoint.fp003.money/v1',op:'close'};
const closed={schema:'flashpoint.fp003.money/v1',kind:'closed',cleanup:true};
type Mode='graceful'|'nonresponsive'|'refused';
type CleanupResult={response?:string;exitCode:number|null;cleanup:boolean;stderr:string;ownedGroupAbsent?:boolean};
type CleanupFixture=Omit<Awaited<ReturnType<typeof startNativeMoneyFixture>>,'abort'> & {abort(input?:Record<string,string>):Promise<CleanupResult>};

function groupAbsent(pid:number):boolean{
 try{process.kill(-pid,0);return false;}catch(error){return (error as NodeJS.ErrnoException).code==='ESRCH';}
}
async function synthetic(mode:Mode){
 const base=join(root,'.fp/failure-cleanup');mkdirSync(base,{recursive:true});
 const directory=mkdtempSync(join(base,'synthetic-')),scratch=join(directory,'scratch'),target=join(directory,'child.mjs'),requests=join(directory,'requests.jsonl');
 const source=`#!${process.execPath}
import {appendFileSync,mkdirSync,rmSync,writeFileSync} from 'node:fs';
import {createInterface} from 'node:readline';
const scratch=${JSON.stringify(scratch)},requests=${JSON.stringify(requests)},mode=${JSON.stringify(mode)};
mkdirSync(scratch);writeFileSync(scratch+'/sentinel','public synthetic cleanup sentinel');
setInterval(()=>{},1000);
process.stdout.write('ready\\n');
createInterface({input:process.stdin}).on('line',line=>{
 appendFileSync(requests,line+'\\n');
 const input=JSON.parse(line);
 if(JSON.stringify(input)!==${JSON.stringify(JSON.stringify(closeInput))})throw Error('Unexpected synthetic request');
 if(mode==='nonresponsive')return;
 if(mode==='refused'){process.stdout.write('refused\\n');return;}
 rmSync(scratch,{recursive:true});
 process.stdout.write(${JSON.stringify(JSON.stringify(closed)+'\n')},()=>process.exit(0));
});
`;
 writeFileSync(target,source,{mode:0o700});
 const fixture=await startNativeMoneyFixture({root:directory,target,env:{...process.env}}) as CleanupFixture;
 assert.equal(fixture.ready,'ready');assert.ok(fixture.pid);
 return {fixture,directory,scratch,requests,pid:fixture.pid as number};
}
function observe(t:TestContext,child:Awaited<ReturnType<typeof synthetic>>,mode:Mode,result:Record<string,unknown>,elapsedMs:number){
 const requests=existsSync(child.requests)?readFileSync(child.requests,'utf8').trim().split('\n').map(line=>JSON.parse(line)):[];
 const proof={mode,closeRequests:requests.length,scratchAbsent:!existsSync(child.scratch),ownedGroupAbsent:groupAbsent(child.pid),exitCode:result.exitCode,cleanup:result.cleanup,elapsedMs};
 t.diagnostic(JSON.stringify(proof));return {proof,requests};
}
async function dispose(child:Awaited<ReturnType<typeof synthetic>>){
 await child.fixture.abort();assert.equal(groupAbsent(child.pid),true,'synthetic child group must be absent before removing its own files');
 rmSync(child.directory,{recursive:true,force:true});
}

test('failure_cleanup_uses_existing_close_once_before_aborting',{timeout:25000},async t=>{
 const child=await synthetic('graceful'),started=Date.now();
 try{
  const result=await child.fixture.abort(closeInput),{proof,requests}=observe(t,child,'graceful',result,Date.now()-started);
  assert.equal(proof.closeRequests,1);assert.deepEqual(requests,[closeInput]);
  assert.equal(proof.scratchAbsent,true);assert.equal(proof.ownedGroupAbsent,true);
  assert.equal(result.exitCode,0);assert.equal(result.cleanup,true);assert.deepEqual(JSON.parse(result.response!),closed);
 }finally{await dispose(child);}
});

for(const mode of ['nonresponsive','refused'] as const)test(`failure_cleanup_${mode}_close_is_bounded_and_not_claimed_clean`,{timeout:25000},async t=>{
 const child=await synthetic(mode),started=Date.now(),original=Error('Original synthetic scenario refusal');
 let result:Record<string,unknown>|undefined;
 try{
  await assert.rejects(async()=>{try{throw original;}finally{result=await child.fixture.abort(closeInput);}},error=>error===original);
  const {proof,requests}=observe(t,child,mode,result!,Date.now()-started);
  assert.equal(proof.closeRequests,1);assert.deepEqual(requests,[closeInput]);
  assert.equal(proof.scratchAbsent,false);assert.equal(proof.ownedGroupAbsent,true);
  assert.equal(result!.cleanup,false);assert.equal(result!.ownedGroupAbsent,true);assert.equal(result!.exitCode,null);
  assert.ok(proof.elapsedMs<22000,'existing 15s graceful and 5s abort bounds must remain finite');
 }finally{await dispose(child);}
});

test('no_input_abort_retains_legacy_group_only_result',{timeout:10000},async t=>{
 const child=await synthetic('graceful'),started=Date.now();
 try{
  const result=await child.fixture.abort(),{proof}=observe(t,child,'graceful',result,Date.now()-started);
  assert.deepEqual(Object.keys(result).sort(),['cleanup','exitCode','stderr']);
  assert.equal(proof.closeRequests,0);assert.equal(proof.scratchAbsent,false);assert.equal(proof.ownedGroupAbsent,true);
  assert.equal(result.exitCode,null);assert.equal(result.cleanup,true);
 }finally{await dispose(child);}
});
