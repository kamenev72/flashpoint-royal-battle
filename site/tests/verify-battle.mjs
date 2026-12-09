// Check of the Battle page that site/build-battle.sh writes into site/battle/ (FP-066 step 6).
//
// Serves site/ on a random 127.0.0.1 port with the vercel.json rewrites, answers the devnet JSON-RPC
// from the golden accounts apps/web/e2e/fixtures/battle-devnet-accounts.json, aborts and records every
// other request outside the local server, and checks in Chromium at 1440x900 and 320x640:
//  - /battle/ lists the devnet battles of reports/battle/devnet-runs.md and links the MODEL preview;
//  - /battle/?battle=<address> reads the stubbed battle (genesis once, then getMultipleAccounts only),
//    shows full time and passes every verify check, vault included; no wallet action is offered;
//  - /battle/?model runs the MODEL arena (Play, demo wallet connect and confirm, Start match replay, the first
//    question opens; SIMULATION label), ?model&table
//    the MODEL lobby with its label;
//  - fonts and brand images load from the site root, the bundle from /battle/assets/, nothing 404s;
//  - every file SOURCE.sha256.txt lists is served with that sha256; journals and page sources newer than
//    the build, or a build from uncommitted changes, are reported as notes, not failed: only
//    site/build-battle.sh (FP-066) refreshes the page;
//  - no page errors, no request off the local server except the stubbed devnet RPC.
// Run from the worktree root:  source scripts/env.sh && node site/tests/verify-battle.mjs [--shots DIR]
import http from 'node:http';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {readFile, mkdir} from 'node:fs/promises';
import {extname, join, normalize, resolve, dirname} from 'node:path';
import {fileURLToPath} from 'node:url';
import pw from 'playwright';

const argv = process.argv.slice(2);
const shotsAt = argv.indexOf('--shots');
const shots = shotsAt < 0 ? '' : argv[shotsAt + 1];
const root = resolve(join(dirname(fileURLToPath(import.meta.url)), '..'));
const repo = resolve(root, '..');
const vercel = JSON.parse(await readFile(join(root, 'vercel.json'), 'utf8'));
const rewrites = vercel.rewrites.map(r => [new RegExp('^' + r.source.replace(/:[a-z]+/g, '[^/]+') + '$'), r.destination]);
const TYPES = {'.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.webp': 'image/webp', '.woff2': 'font/woff2', '.svg': 'image/svg+xml', '.json': 'application/json', '.txt': 'text/plain'};
const RPC = 'https://api.devnet.solana.com/';
const GENESIS = 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG';
const accounts = JSON.parse(await readFile(join(repo, 'apps/web/e2e/fixtures/battle-devnet-accounts.json'), 'utf8'));
const report = await readFile(join(repo, 'reports/battle/devnet-runs.md'), 'utf8');
const listed = report.split('\n').filter(line => /^\|\s*Battle account\s*\|/.test(line)).flatMap(line => [...line.matchAll(/`([1-9A-HJ-NP-Za-km-z]{32,44})`/g)].map(m => m[1]));

const server = http.createServer(async (req, res) => {
  let path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  for (const [re, to] of rewrites) if (re.test(path)) { path = to; break; }
  if (path.endsWith('/')) path += 'index.html';
  const file = normalize(join(root, path));
  if (!file.startsWith(root + '/') || file.includes('/tests/')) { res.writeHead(403).end(); return; }
  try { res.writeHead(200, {'content-type': TYPES[extname(file)] ?? 'application/octet-stream'}).end(await readFile(file)); }
  catch { res.writeHead(404).end(); }
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const origin = `http://127.0.0.1:${server.address().port}`;

const failures = [];
const check = (ok, what) => { console.log((ok ? 'ok   ' : 'FAIL ') + what); if (!ok) failures.push(what); };
const browser = await pw.chromium.launch();
const context = await browser.newContext({viewport: {width: 1440, height: 900}});
const foreign = [], errors = [], missing = [], rpcCalls = [], loaded = [];
const CORS = {'access-control-allow-origin': '*'};
await context.route(u => u.origin !== origin, route => {
  const url = route.request().url();
  if (url !== RPC) { foreign.push(url); return route.abort(); }
  const request = JSON.parse(route.request().postData() ?? '{}');
  rpcCalls.push(request.method);
  const keys = request.params?.[0] ?? [];
  const result = request.method === 'getGenesisHash' ? GENESIS : request.method === 'getMultipleAccounts'
    ? {context: {slot: accounts.slot}, value: keys.map(k => {
      const row = accounts.rows[k];
      return row ? {owner: row.owner, data: [row.data, 'base64'], executable: false, lamports: 1, rentEpoch: 0, space: Buffer.from(row.data, 'base64').length} : null;
    })}
    : undefined;
  if (result === undefined) { foreign.push('unexpected RPC method ' + request.method); return route.fulfill({json: {jsonrpc: '2.0', id: request.id, error: {code: -32601, message: 'not stubbed'}}, headers: CORS}); }
  return route.fulfill({json: {jsonrpc: '2.0', id: request.id, result}, headers: CORS});
});
const page = await context.newPage();
page.on('pageerror', e => errors.push(e.message));
page.on('response', r => { if (r.status() >= 400) missing.push(r.status() + ' ' + r.url()); else loaded.push(new URL(r.url()).pathname); });

try {
  // The list of devnet battles.
  await page.goto(origin + '/battle/');
  await page.getByRole('heading', {level: 2, name: 'Battles on Solana devnet'}).waitFor({timeout: 20_000});
  const links = await page.locator('a[href^="?battle="]').evaluateAll(as => as.map(a => a.getAttribute('href').slice('?battle='.length)));
  check(links.length >= 2 && links.every(a => listed.includes(a)), `/battle/ links ${links.length} battles, each recorded in devnet-runs.md`);
  check(await page.getByText('Solana devnet · read only · no wallet · test tokens, not real money').isVisible(), 'devnet label');
  check(await page.getByRole('link', {name: 'Open the MODEL preview'}).getAttribute('href') === '?model', 'link to the MODEL preview');
  const html = await (await fetch(origin + '/battle/')).text();
  check(html.includes('<title>Flashpoint Battle</title>'), '/battle/ title');
  check(/src="\/battle\/assets\/battle-[A-Za-z0-9_-]+\.js"/.test(html), 'bundle loads from /battle/assets/');
  check(/href="\/fonts\//.test(html) && !/\/battle\/fonts\//.test(html), 'font preloads stay at the site root');
  if (shots) { await mkdir(shots, {recursive: true}); await page.screenshot({path: join(shots, 'battle-index.png'), fullPage: true}); }

  // One battle read from the stubbed devnet.
  await page.goto(origin + `/battle/?battle=${accounts.battle}`);
  await page.getByRole('heading', {level: 2, name: 'Full time: prizes are fixed'}).waitFor({timeout: 20_000});
  const statuses = await page.locator('[data-check]').evaluateAll(items => items.map(i => `${i.getAttribute('data-check')}:${i.getAttribute('data-status')}`));
  check(statuses.length === 8 && !statuses.some(s => s.endsWith(':fail')) && statuses.includes('vault:pass'), 'verify checks: ' + statuses.join(' '));
  check(await page.getByRole('button', {name: /join|claim|refund|lock in|finalize/i}).count() === 0, 'no wallet action offered');
  check(rpcCalls[0] === 'getGenesisHash' && rpcCalls.slice(1).every(m => m === 'getMultipleAccounts'), 'RPC: genesis once, then getMultipleAccounts only: ' + [...new Set(rpcCalls)].join(','));
  check(loaded.some(p => /^\/fonts\/.+\.woff2$/.test(p)), 'fonts load from /fonts/');
  if (shots) await page.screenshot({path: join(shots, 'battle-devnet-final.png'), fullPage: true});
  await page.setViewportSize({width: 320, height: 640});
  check(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), '320 px: no horizontal scroll');
  if (shots) await page.screenshot({path: join(shots, 'battle-devnet-final-320.png'), fullPage: true});
  await page.setViewportSize({width: 1440, height: 900});

  // MODEL from the same bundle: the arena at ?model (Play, labelled as a simulation, starts the match),
  // the full MODEL screen at ?model&table.
  await page.goto(origin + '/battle/?model');
  const play = page.getByRole('button', {name: /Play/});
  await play.waitFor({timeout: 20_000});
  check(await page.getByText('SIMULATION', {exact: true}).isVisible(), 'SIMULATION label on /battle/?model');
  if (shots) await page.screenshot({path: join(shots, 'battle-arena-start.png')});
  await play.click();
  const tour = page.getByRole('dialog', {name: 'How Royal Battle works'});
  await tour.waitFor({timeout: 10_000});
  check(true, 'the first Play opens the rules walkthrough');
  await tour.getByRole('button', {name: 'Skip'}).click();
  await page.getByRole('button', {name: 'Next'}).click();
  await page.getByRole('button', {name: 'Connect'}).click();
  await page.getByRole('button', {name: /Join the battle/}).click({timeout: 10_000});
  await page.getByRole('button', {name: 'Confirm'}).click();
  await page.getByRole('button', {name: /Start match replay/}).click({timeout: 30_000});
  await page.locator('.arena-q[data-state="round_open"]').first().waitFor({timeout: 30_000});
  check(true, 'the arena opens the first question after wallet, approve and Start match replay');
  if (shots) await page.screenshot({path: join(shots, 'battle-arena-question.png')});
  await page.goto(origin + '/battle/?model&table');
  await page.getByRole('heading', {level: 2, name: 'Join the battle'}).waitFor({timeout: 20_000});
  check(await page.getByText('MODEL · not on chain · scripted match · simulated players').isVisible(), 'MODEL label on /battle/?model&table');
  if (shots) await page.screenshot({path: join(shots, 'battle-model-lobby.png'), fullPage: true});

  // The committed build is whole: every file SOURCE.sha256.txt lists is served with that sha256. The
  // journals (and the page) may be older than their sources: that is said, not failed, because only
  // site/build-battle.sh (FP-066) refreshes site/battle, and the operator deploys when he chooses.
  const recorded = (await (await fetch(origin + '/battle/SOURCE.sha256.txt')).text()).split('\n').map(l => l.match(/^([0-9a-f]{64})  (battle\/\S+)$/)).filter(Boolean);
  check(recorded.length >= 6, `SOURCE.sha256.txt lists ${recorded.length} files`);
  for (const [, sha, path] of recorded) check(createHash('sha256').update(Buffer.from(await (await fetch(origin + '/' + path)).arrayBuffer())).digest('hex') === sha, `/${path} matches SOURCE.sha256.txt`);
  for (const [name, source] of [['fp039.json', 'clients/ts/src/battle/journal/journals/fp039.json'], ['eng-arg.json', 'clients/ts/src/battle/journal/journals/eng-arg.json'], ['fp065-localhost.json', 'tools/battle/journals/fp065-localhost.json']]) {
    const served = Buffer.from(await (await fetch(origin + '/battle/journals/' + name)).arrayBuffer());
    if (!served.equals(await readFile(join(repo, source)))) console.log(`note /battle/journals/${name} is older than ${source}: rebuild with site/build-battle.sh before the next deploy`);
  }
  // The page's sources at build time against HEAD: a newer source is a note (rebuild before the next deploy), not a failure.
  const sourceText = await readFile(join(root, 'battle/SOURCE.sha256.txt'), 'utf8');
  if (/^commit \S+ dirty$/m.test(sourceText)) console.log('note site/battle was built from uncommitted changes: rebuild from a clean tree before the next deploy');
  for (const [, path, id] of sourceText.matchAll(/^source (\S+) ([0-9a-f]{40})/gm)) {
    let now = '';
    try { now = execFileSync('git', ['-C', repo, 'rev-parse', `HEAD:${path}`], {encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore']}).trim(); } catch { now = 'missing'; }
    if (now !== id) console.log(`note ${path} changed since site/battle was built: rebuild with site/build-battle.sh before the next deploy`);
  }
} catch (e) {
  failures.push('exception: ' + e.message);
  console.log('FAIL ' + e.message);
}
check(errors.length === 0, 'no page errors' + (errors.length ? ': ' + errors.join(' | ') : ''));
check(missing.length === 0, 'nothing missing' + (missing.length ? ': ' + missing.join(' | ') : ''));
check(foreign.length === 0, 'no request off the local server but the stubbed RPC' + (foreign.length ? ': ' + foreign.join(' | ') : ''));
await browser.close();
server.close();
console.log(failures.length ? `\n${failures.length} FAILED` : '\nall checks passed');
process.exit(failures.length ? 1 : 0);
