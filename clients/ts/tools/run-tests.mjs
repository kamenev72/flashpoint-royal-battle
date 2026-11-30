/** Compile fresh SDK output and require real, unskipped mandatory tests. */
import { accessSync, readdirSync, rmSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn, spawnSync } from 'node:child_process';

/** Only this child's pipes and process group are owned here; callers own its DTOs. */
export async function startNativeMoneyFixture({root,target,env}) {
  if (typeof root !== 'string' || typeof target !== 'string' || !target.startsWith('/') || !env || typeof env !== 'object') throw Error('Explicit native paths and environment required');
  const child=spawn(target,['--money-server'],{cwd:root,env,detached:true,stdio:['pipe','pipe','pipe']});
  let buffer='',stderr='',failure=null,ended=false,code=null,queue=[],waiters=[],closeTimer;
  const exit=new Promise(resolveExit=>child.once('close',(status)=>{ended=true;code=status;resolveExit(status);rejectAll(Error('Native child ended before response'));}));
  function rejectAll(error){failure??=error;for(const waiter of waiters.splice(0)){clearTimeout(waiter.timer);waiter.reject(failure);}}
  function stop(){if(child.pid&&!ended){try{process.kill(-child.pid,'SIGTERM');}catch{}setTimeout(()=>{if(!ended)try{process.kill(-child.pid,'SIGKILL');}catch{}},2000).unref();}}
  const parentExit=()=>{if(child.pid&&!ended)try{process.kill(-child.pid,'SIGKILL');}catch{}};
  const parentSignal=()=>{stop();void exit.finally(()=>process.exit(143));};
  const release=()=>{process.removeListener('exit',parentExit);process.removeListener('SIGTERM',parentSignal);process.removeListener('SIGINT',parentSignal);};
  process.once('exit',parentExit);process.once('SIGTERM',parentSignal);process.once('SIGINT',parentSignal);
  child.once('error',error=>{rejectAll(error);stop();});
  child.stdout.setEncoding('utf8');child.stderr.setEncoding('utf8');
  child.stderr.on('data',part=>{stderr+=part;if(Buffer.byteLength(stderr)>131072){rejectAll(Error('Native stderr bound'));stop();}});
  child.stdout.on('data',part=>{
    buffer+=part;
    if(Buffer.byteLength(buffer)>2097152){rejectAll(Error('Native response bound'));stop();return;}
    for(;;){const end=buffer.indexOf('\n');if(end<0)break;const line=buffer.slice(0,end);buffer=buffer.slice(end+1);
      if(!line||Buffer.byteLength(line)>2097152){rejectAll(Error('Native newline framing'));stop();return;}
      const waiter=waiters.shift();if(waiter){clearTimeout(waiter.timer);waiter.resolve(line);}else{queue.push(line);if(queue.length>1){rejectAll(Error('Unsolicited native response'));stop();return;}}
    }
  });
  function next(timeoutMs=120000){
    if(failure)return Promise.reject(failure);if(queue.length)return Promise.resolve(queue.shift());if(ended)return Promise.reject(Error('Native child closed'));
    return new Promise((resolveLine,reject)=>{const waiter={resolve:resolveLine,reject,timer:null};waiter.timer=setTimeout(()=>{rejectAll(Error('Native response deadline'));stop();},timeoutMs);waiters.push(waiter);});
  }
  let tail=Promise.resolve();
  function request(input){
    const body=JSON.stringify(input);
    if(!input||Object.getPrototypeOf(input)!==Object.prototype||Object.values(input).some(value=>typeof value!=='string')||Buffer.byteLength(body)>4096||body.includes('\n'))return Promise.reject(Error('Native string request bound'));
    const operation=tail.then(async()=>{if(failure)throw failure;if(ended)throw Error('Native child closed');const response=next();await new Promise((yes,no)=>child.stdin.write(body+'\n',error=>error?no(error):yes()));return response;});
    tail=operation.catch(()=>{});return operation;
  }
  try{
    const ready=await next();
    return Object.freeze({ready,request,pid:child.pid,
      async close(input){const response=await request(input);child.stdin.end();let timer;try{await Promise.race([exit,new Promise((_,reject)=>{timer=setTimeout(()=>{stop();reject(Error('Native close deadline'));},15000);closeTimer=timer;})]);}finally{clearTimeout(timer);if(closeTimer===timer)closeTimer=undefined;}let absent=false;try{process.kill(-child.pid,0);}catch(error){absent=error.code==='ESRCH';}if(code!==0||!absent||buffer||queue.length)throw Error('Native normal close or owned-group absence unproved');release();return {response,exitCode:code,cleanup:absent,stderr};},
      /** @param {Record<string,string>} [input] Explicit caller-owned close DTO. */
      async abort(input){
        if(input!==undefined){
          let timer;
          try{return await Promise.race([this.close(input),new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('Native close deadline')),15000);})]);}
          catch{rejectAll(Error('Native graceful close unproved'));clearTimeout(closeTimer);closeTimer=undefined;}
          finally{clearTimeout(timer);}
        }
        stop();let timer;try{await Promise.race([exit,new Promise(resolveAbort=>{timer=setTimeout(resolveAbort,5000);})]);}finally{clearTimeout(timer);}let absent=false;try{process.kill(-child.pid,0);}catch(error){absent=error.code==='ESRCH';}if(absent)release();
        // A killed group does not prove that the child's normal scratch cleanup ran.
        return input===undefined?{exitCode:code,cleanup:absent,stderr}:{exitCode:code,cleanup:false,ownedGroupAbsent:absent,stderr};
      }
    });
  }catch(error){stop();void exit.finally(release);throw error;}
}

export const localhostFamilies=Object.freeze([
 'finalized_balances_match_receipt_and_claim_once','void_refunds_gross_without_social_api',
 'position_cannot_redirect','referral_manual_threshold_recipient',
 'browser_position_claimed_by_injected_cli','unknown_reload_no_second_buy'
]);

/** Why a spawnSync child did not exit 0: its status, signal, spawn error and, when its stdout was captured, its last TAP line; null on exit 0. */
export function stopReport(label, run) {
  if (!run.error && !run.signal && run.status === 0) return null;
  const last = typeof run.stdout === 'string' ? run.stdout.split('\n').map(line => line.trimEnd()).filter(Boolean).at(-1) : undefined;
  const tail = typeof run.stdout !== 'string' ? '' : '; last TAP line: ' + (last === undefined ? 'none' : JSON.stringify(last.length > 500 ? last.slice(0, 500) + '…' : last));
  return `${label} stopped: status ${run.status ?? 'none'}, signal ${run.signal ?? 'none'}, error ${run.error ? run.error.message || run.error.code : 'none'}${tail}`;
}

function main(){

const sdk = dirname(dirname(fileURLToPath(import.meta.url)));
const localhost = process.argv.includes('--localhost');
const mandatory = ['admission', 'abi-vectors', 'amounts'];
for (const name of [...mandatory, ...(localhost ? ['localhost-money'] : [])]) accessSync(join(sdk, 'tests', name + '.test.ts'));
rmSync(join(sdk, 'dist'), {recursive:true, force:true});
const compile = spawnSync('tsc', ['-p', 'tsconfig.test.json'], {cwd:sdk, stdio:'inherit'});
// exitCode and return, not process.exit: exit drops pipe writes still queued (asynchronous on macOS).
if (compile.error || compile.status !== 0) { process.stderr.write(stopReport('tsc', compile) + '\n'); process.exitCode = compile.status || 1; return; }
const tests = localhost ? ['localhost-money.test.js'] : readdirSync(join(sdk, 'dist/tests')).filter(name => name.endsWith('.test.js') && name !== 'localhost-money.test.js');
if (!tests.length) throw new Error('Empty SDK suite');
const run = spawnSync(process.execPath, ['--test', '--test-reporter=tap', ...tests.map(name => join(sdk,'dist/tests',name))], {cwd:sdk, encoding:'utf8'});
process.stdout.write(run.stdout ?? ''); process.stderr.write(run.stderr ?? '');
const stopped = stopReport('node --test', run);
if (stopped) { process.stderr.write(stopped + '\n'); process.exitCode = run.status || 1; return; }
const lines = run.stdout.split('\n');
const passes = lines.filter(line => /^ok \d+ - /.test(line) && !/# (?:SKIP|TODO)/i.test(line));
const passedNames = new Set(passes.map(line => line.replace(/^ok \d+ - /, '')));
const required = localhost ? localhostFamilies : ['all_abi_units_match_rust_vectors','changed_idl_or_generator_options_fail_drift','u64_u128_overflow_bad_grammar_and_extra_precision_rejected'];
if (lines.some(line => /^ok .*# (?:SKIP|TODO)/i.test(line)) || !passes.some(line => !line.includes('.test.js')) || required.some(name => !passedNames.has(name))) {
  throw new Error('Mandatory SDK tests absent or skipped');
}
if(localhost&&required.some(name=>passes.filter(line=>line.replace(/^ok \d+ - /,'')===name).length!==1))throw Error('Duplicate localhost assertion family');
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url))main();
