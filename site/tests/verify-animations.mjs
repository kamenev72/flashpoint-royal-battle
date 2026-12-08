// Cold-load check for the ffflash.trade landing animations (FP-062, hero rebuilt in FP-084).
//
// Every run uses a fresh browser context (empty cache): the arena hero must play (a question opens,
// seats drop out, the multiplier changes) within 12 s, the page must not scroll sideways, and on a
// wide screen the demo section must mount the live arena frame (SIMULATION label) when scrolled to.
//
// Run from the worktree root:
//   source scripts/env.sh
//   node site/tests/verify-animations.mjs                      # serves site/, 10 runs x 1440 and 390
//   node site/tests/verify-animations.mjs --runs 3 --throttle  # + 1.6 Mbit/s, 150 ms RTT (Chromium)
//   node site/tests/verify-animations.mjs --url https://ffflash.trade/ --runs 3
//   node site/tests/verify-animations.mjs --shots .local/tmp/landing/after
// Options: --root DIR (default site/), --widths 1440,390, --browser chromium|firefox.
// In local mode every request outside 127.0.0.1 is aborted.
import http from 'node:http';
import {readFile, mkdir} from 'node:fs/promises';
import {extname, join, normalize, resolve, dirname} from 'node:path';
import {fileURLToPath} from 'node:url';
import pw from 'playwright';

const argv = process.argv.slice(2);
const opt = (name, fallback) => { const i = argv.indexOf('--' + name); return i < 0 ? fallback : argv[i + 1]; };
const flag = name => argv.includes('--' + name);
const runs = Number(opt('runs', '10'));
const widths = opt('widths', '1440,390').split(',').map(Number);
const browserName = opt('browser', 'chromium');
const shots = opt('shots', '');
const root = resolve(opt('root', join(dirname(fileURLToPath(import.meta.url)), '..')));
let url = opt('url', '');

const TYPES = {'.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.webp': 'image/webp', '.woff2': 'font/woff2', '.json': 'application/json', '.txt': 'text/plain'};
let server;
if (!url) {
  server = http.createServer(async (req, res) => {
    let path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    if (path.endsWith('/')) path += 'index.html';
    const file = normalize(join(root, path));
    if (!file.startsWith(root)) { res.writeHead(403).end(); return; }
    try { const body = await readFile(file); res.writeHead(200, {'content-type': TYPES[extname(file)] ?? 'application/octet-stream', 'cache-control': 'no-store'}).end(body); }
    catch { res.writeHead(404).end(); }
  });
  await new Promise(r => server.listen(0, '127.0.0.1', r));
  url = `http://127.0.0.1:${server.address().port}/`;
}

// FP-084: the hero is the arena illustration (an SVG ring of 24 seats, a multiplier, a question card,
// flashes) driven by the page script; the demo section mounts the live arena (/battle/?model&autoplay)
// in a frame on wide screens when it scrolls into view.
const browser = await pw[browserName].launch();
const failures = [];
let checked = 0;

for (const width of widths) for (let run = 0; run < runs; run++) {
  const phone = width <= 700;
  const context = await browser.newContext({viewport: {width, height: phone ? 844 : 900}, deviceScaleFactor: phone ? 3 : 1, hasTouch: phone});
  const page = await context.newPage();
  if (server) await page.route(u => !u.host.startsWith('127.0.0.1'), r => r.abort());
  if (flag('throttle') && browserName === 'chromium') {
    const cdp = await context.newCDPSession(page);
    await cdp.send('Network.enable');
    await cdp.send('Network.emulateNetworkConditions', {offline: false, latency: 150, downloadThroughput: 200000, uploadThroughput: 94000});
  }
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.goto(url, {waitUntil: 'domcontentloaded'});
  const fail = msg => failures.push(`${browserName} ${width}px run ${run}: ${msg}`);
  // Hero: 24 seats; within 12 s a question opens, seats drop out and the multiplier changes.
  const first = await page.evaluate(() => ({seats: document.querySelectorAll('#seats .seat').length, x: document.getElementById('x').textContent}));
  checked++;
  if (first.seats !== 24) fail(`hero has ${first.seats} seats, not 24`);
  let hero, asked = false;
  const deadline = Date.now() + 12000;
  do {
    await page.waitForTimeout(400);
    hero = await page.evaluate(() => ({q: document.getElementById('q').classList.contains('on'), out: document.querySelectorAll('#seats .seat.out').length, x: document.getElementById('x').textContent}));
    asked = asked || hero.q;
  } while (!(asked && hero.out > 0 && hero.x !== first.x) && Date.now() < deadline);
  checked++;
  if (!(asked && hero.out > 0 && hero.x !== first.x)) fail(`hero did not play: ${JSON.stringify({first, hero, asked})}`);
  if (await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)) fail('horizontal scroll');
  if (shots && run === 0) {
    await mkdir(shots, {recursive: true});
    await page.screenshot({path: join(shots, `${width}-hero.png`)});
  }
  // Demo: on a wide screen the live arena frame mounts once the section is in view.
  await page.evaluate(() => document.getElementById('demo').scrollIntoView({behavior: 'instant'}));
  checked++;
  if (!phone) {
    try {
      const frame = page.frameLocator('#screen iframe');
      await frame.getByText('SIMULATION', {exact: true}).waitFor({timeout: 15000});
    } catch (e) { fail(`demo frame did not show the arena: ${String(e).split('\n')[0]}`); }
  } else {
    await page.waitForTimeout(1000);
    if (await page.locator('#screen iframe').count() !== 0) fail('demo frame mounted on a phone');
  }
  if (shots && run === 0) await page.locator('#demo').screenshot({path: join(shots, `${width}-demo.png`)});
  if (errors.length) fail(`page errors ${errors.join('; ')}`);
  await context.close();
}
// Reduced motion: the hero shows the loop's last frame at once (you alone) and nothing moves.
{
  const context = await browser.newContext({viewport: {width: 1440, height: 900}, reducedMotion: 'reduce'});
  const page = await context.newPage();
  if (server) await page.route(u => !u.host.startsWith('127.0.0.1'), r => r.abort());
  await page.goto(url, {waitUntil: 'domcontentloaded'});
  await page.waitForTimeout(500);
  const still = await page.evaluate(() => ({out: document.querySelectorAll('#seats .seat.out').length, q: document.getElementById('q').classList.contains('on')}));
  checked++;
  if (still.out !== 23 || still.q) failures.push(`${browserName} reduced motion: hero is not the final still frame ${JSON.stringify(still)}`);
  await context.close();
}
await browser.close();
server?.close();


console.log(`${url} ${browserName}${flag('throttle') ? ' throttled' : ''}: ${widths.join(',')}px x ${runs} cold loads, ${checked} animation checks, ${failures.length} failed`);
for (const f of failures) console.log('FAIL ' + f);
process.exit(failures.length ? 1 : 0);
