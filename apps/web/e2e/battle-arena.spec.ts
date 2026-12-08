// FP-066 step 8: the MODEL arena at /battle.html?model plays the scripted match from Play to full time
// on its own, against the production build (playwright.battle.config.ts). Playwright's clock drives
// requestAnimationFrame and performance.now, so the minute and a half of play runs in seconds.
import {expect, test, type Page} from '@playwright/test';

function collectErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on('console', message => {
    if (message.type() === 'error') errors.push(message.text());
  });
  page.on('pageerror', error => errors.push(error.message));
  page.on('request', request => {
    const url = new URL(request.url());
    if (url.hostname !== '127.0.0.1') errors.push(`non-local request ${url.href}`);
  });
  return errors;
}

/** Play → demo wallet popup (Next, Connect) → 1 ticket → Confirm → Start match replay, on Playwright's clock. */
async function enter(page: Page): Promise<void> {
  await page.getByRole('button', {name: /Play/}).click();
  await expect(page.getByRole('dialog', {name: 'Connect a wallet'})).toBeVisible();
  await page.getByRole('button', {name: 'Next'}).click();
  await page.getByRole('button', {name: 'Connect'}).click();
  await page.clock.runFor(1200);
  await page.getByRole('button', {name: /Join the battle/}).click();
  await expect(page.getByRole('dialog', {name: 'Approve transaction'})).toBeVisible();
  await page.getByRole('button', {name: 'Confirm'}).click();
  await page.clock.runFor(1200);
  await expect(page.getByText('Kickoff in')).toBeVisible();
  const start = page.getByRole('button', {name: /Start match replay/});
  for (let i = 0; i < 40 && !(await start.isVisible()); i += 1) await page.clock.runFor(500);
  await expect(start).toBeVisible();
  await expect(page.getByText('Launch the match')).toBeVisible();
  await start.click();
}

async function noSideScroll(page: Page): Promise<boolean> {
  return page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth);
}

test('Play, wallet, tickets, approve and Start match replay run the scripted match to the split', async ({page}) => {
  // A thousand players and two minutes of match on Playwright's clock: several thousand animation frames.
  test.setTimeout(180_000);
  const errors = collectErrors(page);
  await page.clock.install();
  await page.goto('/battle.html?model');
  await expect(page.getByText('SIMULATION', {exact: true})).toBeVisible();
  await enter(page);
  await expect(page.getByText(/Demo wallet · \$24,990\.00/)).toBeVisible();
  const question = page.locator('.arena-q[data-state="round_open"]').first();
  for (let i = 0; i < 40 && !(await question.isVisible()); i += 1) await page.clock.runFor(500);
  await expect(question).toBeVisible();
  await expect(question.getByRole('button')).toHaveCount(3);
  // Pick, then let the match run: the player is knocked out at some point (seed 39) and the ring
  // shows fewer than all players alive.
  await question.getByRole('button').first().click();
  await expect(question.getByText('Locked')).toBeVisible();
  const done = page.getByRole('dialog', {name: /Full time|You survived/});
  for (let i = 0; i < 80 && !(await done.isVisible()); i += 1) await page.clock.runFor(2_000);
  await expect(done).toBeVisible();
  await expect(page.locator('.arena-dot[data-alive="no"]').first()).toBeAttached();
  await expect(done.getByRole('button', {name: /Play again/})).toBeVisible();
  // The payout screen keeps the simulation label in view.
  await expect(done.getByText('Simulation · test USDC')).toBeVisible();
  // Play again goes back to the ticket screen, the wallet still connected; nothing of the last match stays.
  await done.getByRole('button', {name: /Play again/}).click();
  await expect(page.getByRole('heading', {name: 'Your position'})).toBeVisible();
  await expect(page.locator('.arena-r')).toHaveCount(0);
  await expect(page.locator('.arena-flash')).toHaveCount(0);
  await expect(page.locator('.arena-final')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('the arena fits a 320 px phone without horizontal scroll', async ({page}) => {
  await page.setViewportSize({width: 320, height: 640});
  await page.clock.install();
  await page.goto('/battle.html?model');
  await expect(page.getByRole('button', {name: /Play/})).toBeVisible();
  expect(await noSideScroll(page)).toBe(true);
  await enter(page);
  await page.clock.runFor(8_000);
  expect(await noSideScroll(page)).toBe(true);
  // The top bar wraps instead of clipping: the wallet chip stays on screen.
  for (const width of [320, 768]) {
    await page.setViewportSize({width, height: 800});
    const box = await page.locator('.arena-wallet').boundingBox();
    expect(box && box.x + box.width <= width + 0.5).toBe(true);
  }
});
