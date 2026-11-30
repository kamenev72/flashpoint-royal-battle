// Cold-load check for the ffflash.trade landing animations (FP-062).
//
// Every run uses a fresh browser context (empty cache), scrolls the page with the mouse
// wheel like a reader, stops at each animated section and requires every animation frame
// that is visible there to reach its final state: the iframe script received "play"
// (`started`) and its timeline ended (`on` back to 0). On phones the CSS timeline (.mtl)
// must have finished too. A frame whose requestAnimationFrame stalls stays `on` and fails.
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

// Sections in page order; '' is the hero (desktop canvas, or the CSS timeline on phones).
const SECTIONS = ['hero', 'house', 'early', 'payouts', 'creators', 'social'];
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
  await page.mouse.move(width / 2, 300);
  for (const id of SECTIONS) {
    const host = id === 'hero' ? (phone ? '.mtl' : '.hero-viz .viz') : `#${id} .vfull`;
    // Wheel down until the section's visual sits in the middle third of the viewport.
    for (let i = 0; i < 80; i++) {
      const top = await page.evaluate(sel => document.querySelector(sel).getBoundingClientRect().top, host);
      if (top < innerHeightOf(phone) * 0.45) break;
      await page.mouse.wheel(0, 250);
      await page.waitForTimeout(120);
    }
    const deadline = Date.now() + 15000;
    let state;
    do {
      await page.waitForTimeout(400);
      state = await page.evaluate(sel => {
        const box = document.querySelector(sel), out = [];
        if (box.classList.contains('mtl')) {
          const anims = box.getAnimations({subtree: true});
          out.push({name: 'mtl', done: anims.length > 0 && anims.every(a => a.playState === 'finished')});
          return out;
        }
        for (const frame of box.querySelectorAll('iframe.xe')) {
          const viz = frame.closest('.viz').getBoundingClientRect(), r = frame.getBoundingClientRect();
          const w = Math.min(viz.right, r.right) - Math.max(viz.left, r.left), h = Math.min(viz.bottom, r.bottom) - Math.max(viz.top, r.top);
          if (viz.width === 0 || w < 24 || h < 24) continue; // hidden copy or a sliver outside its crop
          const win = frame.contentWindow, name = frame.getAttribute('src').replace(/^anim\/|\.html$/g, '') + (frame.closest('.mcrops') ? '(m)' : '');
          let s;
          try { s = {started: win.started, on: win.on}; } catch { s = {}; }
          out.push({name, done: s.started === 1 && s.on === 0, s});
        }
        return out;
      }, host);
    } while (state.some(s => !s.done) && Date.now() < deadline);
    for (const s of state) {
      checked++;
      if (!s.done) failures.push(`${browserName} ${width}px run ${run} ${id}: ${s.name} ${JSON.stringify(s.s ?? {})}`);
    }
    if (shots && run === 0) {
      await mkdir(shots, {recursive: true});
      await page.addStyleTag({content: 'header.top{position:static}'}); // keep the sticky bar out of section shots
      const target = id === 'hero' ? '.hero' : `#${id}`;
      await page.locator(target).screenshot({path: join(shots, `${width}-${id}.png`)});
    }
  }
  if (shots && run === 0) {
    await page.evaluate(() => document.getElementById('progress').scrollIntoView({behavior: 'instant'}));
    await page.locator('#progress').screenshot({path: join(shots, `${width}-progress.png`)});
    for (const id of ['who', 'demo']) await page.locator('#' + id).screenshot({path: join(shots, `${width}-${id}.png`)});
  }
  if (errors.length) failures.push(`${width}px run ${run}: page errors ${errors.join('; ')}`);
  await context.close();
}
await browser.close();
server?.close();

function innerHeightOf(phone) { return phone ? 844 : 900; }

console.log(`${url} ${browserName}${flag('throttle') ? ' throttled' : ''}: ${widths.join(',')}px x ${runs} cold loads, ${checked} animation checks, ${failures.length} failed`);
for (const f of failures) console.log('FAIL ' + f);
process.exit(failures.length ? 1 : 0);
