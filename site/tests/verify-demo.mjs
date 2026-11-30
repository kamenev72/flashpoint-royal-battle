// Check of the MODEL demo bundle that site/build-demo.sh writes into site/ (FP-062).
//
// Serves site/ on a random 127.0.0.1 port with the vercel.json rewrites, aborts and records every
// request outside it, and checks in Chromium at 1440x900:
//  - /demo/?t=30 loads the wrapper, its iframe loads /demo/app.html and boots the replay at 30';
//  - the prototype layout (replay timeline and controls, market rows, Follow, MODEL hub) and the honesty labels render;
//  - Buy during Play: the wallet dialog freezes the price at the pressed minute, the replay keeps running;
//  - /demo/app.html and the app routes opened outside the iframe go to /demo/; title and noindex;
//  - no page errors, no request outside the local server.
// Run from the worktree root:  source scripts/env.sh && node site/tests/verify-demo.mjs [--shots DIR]
import http from 'node:http';
import {readFile, mkdir} from 'node:fs/promises';
import {extname, join, normalize, resolve, dirname} from 'node:path';
import {fileURLToPath} from 'node:url';
import pw from 'playwright';

const argv = process.argv.slice(2);
const shotsAt = argv.indexOf('--shots');
const shots = shotsAt < 0 ? '' : argv[shotsAt + 1];
const root = resolve(join(dirname(fileURLToPath(import.meta.url)), '..'));
const vercel = JSON.parse(await readFile(join(root, 'vercel.json'), 'utf8'));
const rewrites = vercel.rewrites.map(r => [new RegExp('^' + r.source.replace(/:[a-z]+/g, '[^/]+') + '$'), r.destination]);
const TYPES = {'.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.webp': 'image/webp', '.woff2': 'font/woff2', '.svg': 'image/svg+xml'};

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
const foreign = [], errors = [], missing = [];
await context.route(u => u.origin !== origin, r => { foreign.push(r.request().url()); return r.abort(); });
const page = await context.newPage();
page.on('pageerror', e => errors.push(e.message));
page.on('response', r => { if (r.status() >= 400) missing.push(r.status() + ' ' + r.url()); });

try {
  await page.goto(origin + '/demo/?t=30');
  const frameEl = page.locator('iframe#app');
  await frameEl.waitFor();
  const frame = page.frameLocator('iframe#app');
  await frame.locator('[data-script-ready]').waitFor({timeout: 20_000});
  const f = page.frames().find(x => x.url().includes('/demo/app.html'));
  check(!!f && new URL(f.url()).pathname === '/demo/app.html', 'wrapper iframe loads /demo/app.html');
  check(await f.evaluate(() => window.fp039.state().minute) === 30, "replay boots at 30'");
  check(await f.evaluate(() => window.fp039.state().speed) === 1, 'default speed 1x');
  for (const [sel, what] of [['.market-screen[data-time-control][data-ds-density="compact"]', 'MODEL hub'], ['[aria-label="Match replay timeline"]', 'replay timeline'],
    ['[aria-label="Replay controls"]', 'replay controls'], ['.trade-buy-action', 'ticket Buy']])
    check(await frame.locator(sel).first().isVisible(), 'layout: ' + what);
  for (const label of ['Who wins? · Full match', 'Will Argentina equalize before half-time?', 'Follow new markets', 'MODEL · SCRIPTED REPLAY', 'MODEL · TEST USDC', 'Simulated wallet · no funds move', 'England', 'Argentina'])
    check(await frame.getByText(label).first().isVisible(), 'label: ' + label);
  check(await page.getByText('Invented events, real team names').first().isVisible(), 'wrapper banner: invented events, test USDC, no real money');
  if (shots) { await mkdir(shots, {recursive: true}); await page.screenshot({path: join(shots, 'demo-30.png')}); }

  // Buy during Play (operator 2026-10-25, FP-060 Decisions): no pause, price frozen at the pressed minute.
  const state = () => f.evaluate(() => window.fp039.state());
  await frame.getByRole('textbox', {name: /Amount TEST USDC/}).fill('25');
  await frame.getByRole('button', {name: 'Play replay'}).click();
  const buy = frame.locator('.trade-buy-action');
  await buy.waitFor();
  for (let i = 0; i < 100 && !(await buy.isEnabled()); i++) await page.waitForTimeout(100);
  await buy.click();
  const dialog = frame.getByRole('dialog');
  await dialog.waitFor();
  check(/no funds move/i.test(await dialog.textContent()), 'wallet dialog says no funds move');
  const frozen = Number((await dialog.locator('dt:text("Price frozen at") + dd').textContent()).replace(/[^0-9]/g, ''));
  for (let i = 0; i < 100 && (await state()).minute <= frozen; i++) await page.waitForTimeout(100);
  check((await state()).minute > frozen && (await state()).playing, `replay keeps playing past the frozen minute ${frozen}'`);
  if (shots) await page.screenshot({path: join(shots, 'demo-buy-dialog.png')});
  await dialog.getByRole('button', {name: 'Confirm simulation'}).click();
  for (let i = 0; i < 50 && (await f.evaluate(() => window.fp039.journal().length)) < 1; i++) await page.waitForTimeout(100);
  const entry = await f.evaluate(() => { const t = window.fp039.timeline(); return {n: window.fp039.journal().length, minute: t.stops[t.entries[0]?.stop]?.minute}; });
  check(entry.n === 1 && entry.minute === frozen, `simulated buy recorded at the frozen minute (${entry.minute}')`);
  check((await state()).playing, 'still playing after the buy');

  // Leaderboard inside the iframe carries the fictional-traders label.
  const board = await context.newPage();
  board.on('pageerror', e => errors.push(e.message));
  await board.goto(origin + '/demo/');
  const boardFrame = board.frameLocator('iframe#app');
  await boardFrame.getByRole('link', {name: 'Leaderboard'}).first().click();
  await boardFrame.getByText('PROTOTYPE DATA · FICTIONAL TRADERS').first().waitFor({timeout: 10_000}).catch(() => {});
  check(await boardFrame.getByText('PROTOTYPE DATA · FICTIONAL TRADERS').first().isVisible(), 'leaderboard label: PROTOTYPE DATA · FICTIONAL TRADERS');
  if (shots) await board.screenshot({path: join(shots, 'demo-leaderboard.png')});

  // Wrapper behaviour of app.html outside the iframe.
  const head = await (await fetch(origin + '/demo/app.html')).text();
  check(head.includes('<title>Flashpoint demo · England vs Argentina (scripted)</title>'), 'app.html title');
  check(head.includes('<meta name="robots" content="noindex">'), 'app.html noindex');
  const marketId = await f.evaluate(() => window.fp039.markets()[0]?.marketId);
  check(/^[a-f0-9]{64}$/.test(marketId), 'MODEL market id for deep route');
  const wallet = '11111111111111111111111111111111'; // Public MODEL wallet from fp039-constants.ts.
  const deepPaths = [`/markets/${marketId}`, `/profile/${wallet}`, `/profiles/${wallet}`];
  for (const path of deepPaths) {
    const response = await fetch(origin + path);
    const body = await response.text();
    check(response.status === 200 && body === head && body.includes('<meta name="robots" content="noindex">'), `${path} serves noindex app.html`);
  }
  const top = await context.newPage();
  top.on('pageerror', e => errors.push(e.message));
  for (const path of ['/demo/app.html', '/markets', '/leaderboard', ...deepPaths]) {
    await top.goto(origin + path);
    await top.waitForURL(origin + '/demo/', {timeout: 10_000}).catch(() => {});
    check(new URL(top.url()).pathname === '/demo/', `${path} outside the iframe goes to /demo/`);
  }
} catch (e) {
  failures.push('exception: ' + e.message);
  console.log('FAIL ' + e.message);
}
check(errors.length === 0, 'no page errors' + (errors.length ? ': ' + errors.join(' | ') : ''));
check(foreign.length === 0, 'no requests outside the local server' + (foreign.length ? ': ' + foreign.join(' ') : ''));
check(missing.length === 0, 'no 4xx/5xx responses' + (missing.length ? ': ' + missing.join(' ') : ''));
await browser.close();
server.close();
console.log(failures.length ? `${failures.length} FAILED` : 'all passed');
process.exit(failures.length ? 1 : 0);
