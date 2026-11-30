// Boot check of the FP-039 MODEL demo build (playwright.demo.config.ts); the replay layout checks are the
// W39 fp039-*.local.spec.ts files next to it.
import {expect, test, type Page} from '@playwright/test';

type Port = {seek: (minute: number, sub?: 'pre' | 'post') => Promise<void>; state: () => {minute: number}; markets: () => readonly {key: string; marketId: string}[]};
declare const window: Window & {fp039: Port};

function watch(page: Page, origin: string) {
  const errors: string[] = [], foreign: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('request', request => { const url = new URL(request.url()); if (url.origin !== origin && url.protocol !== 'data:') foreign.push(url.href); });
  return {errors, foreign};
}

test('demo build boots the MODEL match at the requested minute with only local requests', async ({page, baseURL}) => {
  const seen = watch(page, new URL(baseURL!).origin);
  await page.goto('/e2e/fixtures/fp039-match.html?t=30');
  await expect(page.getByText('Simulated wallet · no funds move').first()).toBeVisible();
  await expect(page.getByText(/England/i).first()).toBeVisible();
  await expect(page.getByText(/Argentina/i).first()).toBeVisible();
  expect(await page.evaluate(() => window.fp039.state().minute)).toBe(30);
  expect(new URL(page.url()).searchParams.has('t')).toBe(false);
  expect(await page.evaluate(() => window.fp039.markets().length)).toBeGreaterThan(3);
  await page.evaluate(() => window.fp039.seek(45, 'post'));
  expect(await page.evaluate(() => window.fp039.state().minute)).toBe(45);
  expect(seen.errors).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

test('app routes load the MODEL page', async ({page}) => {
  for (const path of ['/markets', '/leaderboard']) {
    await page.goto(path);
    await expect(page.getByText('Simulated wallet · no funds move').first()).toBeVisible();
  }
});

// Operator 2026-10-25: buying never pauses the replay, and the default replay is 2× slower (1 s per minute at 1×).
type PlayPort = Omit<Port, "state"> & {state: () => {minute: number; playing: boolean; speed: number}; journal: () => readonly {id: string}[];
  timeline: () => {entries: readonly {stop: number}[]; stops: readonly {minute: number}[]}};
test('Buy during Play freezes the price at the pressed minute while the replay keeps running', async ({page}) => {
  await page.goto('/e2e/fixtures/fp039-match.html?t=30');
  await expect(page.locator('[data-script-ready]')).toBeVisible();
  const w = () => page.evaluate(() => (window as unknown as {fp039: PlayPort}).fp039.state());
  expect((await w()).speed).toBe(1);
  await page.getByRole('textbox', {name: /Amount TEST USDC/}).fill('25');
  await page.getByRole('button', {name: 'Play replay'}).click();
  // During Play the CTA keeps its label but is aria-disabled for the few ms between a sub-minute tick and its fresh quote
  // (by design): a press there is held (pressedAt) and signs the fresh quote. So the test presses it like a user, whatever
  // its aria state, and never waits for an "enabled" window that a busy machine may not show (the old race). A press that
  // cannot be honoured within 500 ms must say so (no silent drop): then the test presses again.
  const buy = page.locator('.trade-buy-action');
  const dialog = page.getByRole('dialog');
  const missed = page.getByText('Price moved before your buy went through. Press Buy again.');
  await expect(buy).toHaveText(/^Buy /, {timeout: 10_000});
  for (let attempt = 1; ; attempt++) {
    // Natively disabled (no quote yet) receives no click at all; wait it out, then press in the same task as the check.
    await expect.poll(() => buy.evaluate(el => (el as HTMLButtonElement).disabled), {timeout: 10_000}).toBe(false);
    const pressed = await buy.evaluate(el => {const button = el as HTMLButtonElement; if (button.disabled) return false; button.click(); return true;});
    if (!pressed) continue;
    const outcome = await Promise.race([
      dialog.waitFor({timeout: 5_000}).then(() => 'dialog' as const),
      missed.waitFor({timeout: 5_000}).then(() => 'missed' as const),
    ]).catch(() => 'silent' as const);
    if (outcome === 'dialog') break;
    expect(outcome, 'a Buy press during Play is never dropped silently').toBe('missed');
    expect(attempt, 'Buy during Play reaches the wallet within 5 presses').toBeLessThan(5);
  }
  await expect(dialog).toContainText(/no funds move/i);
  const frozen = Number((await dialog.locator('dt:text("Price frozen at") + dd').textContent())!.replace(/[^0-9]/g, ''));
  await expect.poll(async () => (await w()).minute, {timeout: 10_000}).toBeGreaterThan(frozen);
  expect((await w()).playing).toBe(true);
  await dialog.getByRole('button', {name: 'Confirm simulation'}).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as {fp039: PlayPort}).fp039.journal().length)).toBe(1);
  const entryMinute = await page.evaluate(() => {const t = (window as unknown as {fp039: PlayPort}).fp039.timeline(); return t.stops[t.entries[0]!.stop]!.minute;});
  expect(entryMinute).toBe(frozen);
  expect((await w()).playing).toBe(true);
});

// Operator 2026-10-25: «значения обновляются с шагом в 1 минуту матча, оно сильно по топорному выглядит … в ускоренной версии
// точно всё должно быть куда более плавным». Prices, pool and chart move several times within one match minute while the
// frame time stays smooth (measured, attached; React commits only on ticks, never per frame).
type TickPort = Omit<Port, 'state'> & {state: () => {minute: number; tick?: number; playing: boolean}};
for (const speed of [1, 4] as const) test(`Play at ${speed}× moves prices within a minute and keeps frames smooth`, async ({page}, info) => {
  await page.goto('/e2e/fixtures/fp039-match.html?t=30');
  await expect(page.locator('[data-script-ready]')).toBeVisible();
  if (speed === 4) await page.getByRole('button', {name: '4× speed', exact: true}).click();
  const price = page.locator('.ticket-outcomes .ticket-outcome-price').first();
  await page.evaluate(() => {
    const w = window as unknown as {fp039Frames: number[]}; w.fp039Frames = [];
    let last = performance.now(); const loop = (now: number) => {w.fp039Frames.push(now - last); last = now; requestAnimationFrame(loop);}; requestAnimationFrame(loop);
  });
  await page.getByRole('button', {name: 'Play replay'}).click();
  const samples: {minute: number; tick: number; price: string}[] = [];
  const end = Date.now() + (speed === 1 ? 2500 : 1500);
  while (Date.now() < end) {
    const s = await page.evaluate(() => (window as unknown as {fp039: TickPort}).fp039.state());
    samples.push({minute: s.minute, tick: s.tick ?? 0, price: (await price.textContent()) ?? ''});
    await page.waitForTimeout(40);
  }
  const frames = await page.evaluate(() => (window as unknown as {fp039Frames: number[]}).fp039Frames.slice(5));
  const sorted = [...frames].sort((a, b) => a - b), p95 = sorted[Math.floor(sorted.length * 0.95)] ?? 0, max = sorted.at(-1) ?? 0;
  await info.attach(`play-${speed}x-ticks-and-frames`, {body: JSON.stringify({samples, frames: {count: frames.length, p50: sorted[Math.floor(sorted.length / 2)], p95, max}}, null, 2), contentType: 'application/json'});
  const byMinute = new Map<number, Set<number>>();
  for (const s of samples) byMinute.set(s.minute, (byMinute.get(s.minute) ?? new Set()).add(s.tick));
  // Several sub-minute positions inside one minute (8 ticks at 1×, 2 at 4×), and the ticket price moves more than once a minute.
  expect(Math.max(...[...byMinute.values()].map(set => set.size))).toBeGreaterThanOrEqual(speed === 1 ? 5 : 2);
  const minutes = new Set(samples.map(s => s.minute)).size, prices = new Set(samples.map(s => s.price)).size;
  expect(prices).toBeGreaterThan(minutes);
  expect(p95).toBeLessThan(100);
});

// Operator 2026-10-25: «Вот эти кнопки моргают очень часто при каждом обновлении цифр в реплее, поправь». During Play only the
// numbers inside the outcome buttons change: the buttons are never remounted, never toggle disabled/state attributes or
// classes, keep the selected outcome and never dim (opacity) or shift between sub-minute ticks.
test('Play updates only the numbers inside the outcome buttons (no per-tick flips, remounts or dimming)', async ({page}, info) => {
  await page.goto('/e2e/fixtures/fp039-match.html?t=30');
  await expect(page.locator('[data-script-ready]')).toBeVisible();
  await page.getByRole('textbox', {name: /Amount TEST USDC/}).fill('25');
  const buy = page.locator('.trade-buy-action');
  await expect(buy).toHaveText(/^Buy /, {timeout: 10_000});
  await page.locator('.ticket-outcomes [data-outcome-role]').nth(1).click();
  await expect(page.locator('.ticket-outcomes [data-outcome-role]').nth(1)).toHaveAttribute('data-state', 'checked');
  await page.evaluate(() => {
    const group = document.querySelector('.ticket-outcomes')!;
    const w = window as unknown as {fp039Flips: string[]; fp039Removed: number; fp039Opacity: number[]; fp039Boxes: string[]; fp039Buttons: Element[]};
    w.fp039Flips = []; w.fp039Removed = 0; w.fp039Opacity = []; w.fp039Boxes = [];
    w.fp039Buttons = [...group.querySelectorAll('[data-outcome-role]')];
    new MutationObserver(records => {
      for (const r of records) {
        // `title` carries the price text, the number that is meant to change; React re-applies an absent `name` on every
        // controlled-input commit (no visible attribute), so neither is a flip.
        if (r.type === 'attributes' && r.attributeName !== 'title' && r.attributeName !== 'name' && (r.target as Element).matches('[data-outcome-role], .ticket-outcomes, .ticket-amount input, .trade-amount-chips button, .ticket-slippage, .ticket-settings-trigger'))
          w.fp039Flips.push(`${(r.target as Element).getAttribute("data-outcome-role") ?? (r.target as Element).className.split(" ").at(-1)}:${r.attributeName}`);
        if (r.type === 'childList' && [...r.removedNodes].some(n => n instanceof Element && (n.matches('[data-outcome-role]') || n.querySelector('[data-outcome-role]')))) w.fp039Removed++;
      }
    }).observe(document.querySelector(".trade-panel")!, {subtree: true, childList: true, attributes: true});
    const sample = () => {
      for (const b of w.fp039Buttons) { w.fp039Opacity.push(Number(getComputedStyle(b).opacity)); const r = b.getBoundingClientRect(); w.fp039Boxes.push(`${Math.round(r.x)},${Math.round(r.y)},${Math.round(r.width)},${Math.round(r.height)}`); }
      requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  });
  const price = page.locator('.ticket-outcomes .ticket-outcome-price').first();
  const before = await price.textContent();
  const tick0 = await page.evaluate(() => (window as unknown as {fp039: {state: () => {minute: number; tick?: number}}}).fp039.state());
  await page.getByRole('button', {name: 'Play replay'}).click();
  await page.waitForTimeout(2500);
  const tick1 = await page.evaluate(() => (window as unknown as {fp039: {state: () => {minute: number; tick?: number}}}).fp039.state());
  const after = await price.textContent();
  const r = await page.evaluate(() => {
    const w = window as unknown as {fp039Flips: string[]; fp039Removed: number; fp039Opacity: number[]; fp039Boxes: string[]; fp039Buttons: Element[]};
    const flips = new Map<string, number>(); for (const f of w.fp039Flips) flips.set(f, (flips.get(f) ?? 0) + 1);
    return {flips: Object.fromEntries(flips), removed: w.fp039Removed, connected: w.fp039Buttons.every(b => b.isConnected),
      minOpacity: Math.min(...w.fp039Opacity), boxes: new Set(w.fp039Boxes).size, buttons: w.fp039Buttons.length,
      selected: w.fp039Buttons.map(b => b.getAttribute("data-state"))};
  });
  await info.attach('play-outcome-button-flips', {body: JSON.stringify({tick0, tick1, before, after, ...r}, null, 2), contentType: 'application/json'});
  expect(after, 'the prices moved during Play').not.toBe(before);
  expect(r.flips, 'no attribute or class flips on the outcome buttons per tick').toEqual({});
  expect(r.removed, 'outcome buttons are never remounted').toBe(0);
  expect(r.connected).toBe(true);
  expect(r.minOpacity, 'outcome buttons never dim during Play').toBe(1);
  expect(r.boxes, 'no layout shift of the outcome buttons').toBe(r.buttons);
  expect(r.selected).toEqual(['unchecked', 'checked']);
});
