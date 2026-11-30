/** The SDK runner names why `node --test` stopped instead of exiting silently (FP-079). */
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {stopReport} from '../tools/run-tests.mjs';

/** A real child that prints TAP lines through synchronous writes, then runs `end`. */
function child(end: string, options: {maxBuffer?: number} = {}) {
  const source = `const {writeSync}=require('node:fs');writeSync(1,'TAP version 13\\nok 1 - first\\nok 2 - second\\n');${end}`;
  return spawnSync(process.execPath, ['-e', source], {encoding: 'utf8', ...options});
}

test('run_tests_exit_zero_reports_nothing', () => {
  assert.equal(stopReport('node --test', child('')), null);
});

test('run_tests_killed_child_reports_signal_and_last_tap_line', () => {
  const run = child(`process.kill(process.pid,'SIGKILL');setTimeout(()=>{},10000);`);
  assert.equal(run.signal, 'SIGKILL');
  assert.equal(stopReport('node --test', run), 'node --test stopped: status none, signal SIGKILL, error none; last TAP line: "ok 2 - second"');
});

test('run_tests_output_over_the_buffer_reports_enobufs', () => {
  const run = child(`writeSync(1,'ok 3 - more\\n'.repeat(4096));setTimeout(()=>{},10000);`, {maxBuffer: 1024});
  const report = stopReport('node --test', run);
  assert.equal(run.signal, 'SIGTERM');
  // Which bytes spawnSync kept depends on pipe chunk sizes, so the kept last line is not pinned.
  assert.match(report ?? '', /^node --test stopped: status none, signal SIGTERM, error spawnSync \S+ ENOBUFS; last TAP line: "/);
});

test('run_tests_spawn_failure_reports_the_error', () => {
  const run = spawnSync('/nonexistent/fp079-runner', [], {encoding: 'utf8'});
  assert.equal(stopReport('node --test', run), 'node --test stopped: status none, signal none, error spawnSync /nonexistent/fp079-runner ENOENT');
});

test('run_tests_failing_suite_reports_status_and_summary_line', () => {
  const run = child(`writeSync(1,'not ok 3 - third\\n# fail 1\\n\\n');process.exitCode=1;`);
  assert.equal(stopReport('node --test', run), 'node --test stopped: status 1, signal none, error none; last TAP line: "# fail 1"');
});

test('run_tests_uncaptured_stdout_and_long_lines', () => {
  assert.equal(stopReport('tsc', {status: 2, signal: null, stdout: null}), 'tsc stopped: status 2, signal none, error none');
  assert.equal(stopReport('node --test', {status: 1, signal: null, stdout: '\n\n'}), 'node --test stopped: status 1, signal none, error none; last TAP line: none');
  const report = stopReport('node --test', {status: 1, signal: null, stdout: 'x'.repeat(600)});
  assert.equal(report, `node --test stopped: status 1, signal none, error none; last TAP line: "${'x'.repeat(500)}…"`);
});
