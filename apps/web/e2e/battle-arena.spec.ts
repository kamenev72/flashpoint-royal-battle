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

async function noSideScroll(page: Page): Promise<boolean> {
  return page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth);
}

test('Play starts the scripted match; questions open, players drop out and full time shows the split', async ({page}) => {
  const errors = collectErrors(page);
  await page.clock.install();
  await page.goto('/battle.html?model');
  await expect(page.getByText('SIMULATION', {exact: true})).toBeVisible();
  await page.getByRole('button', {name: /Play/}).click();
  await expect(page.getByText('Kickoff in')).toBeVisible();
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
  await expect(page.locator('.arena-seat[data-alive="no"]').first()).toBeAttached();
  await expect(done.getByRole('button', {name: /Play again/})).toBeVisible();
  // The payout screen keeps the simulation label in view.
  await expect(done.getByText('Simulation · test USDC')).toBeVisible();
  // Play again starts a clean run: the lobby, no flash or result card from the last match.
  await done.getByRole('button', {name: /Play again/}).click();
  await expect(page.getByText('Kickoff in')).toBeVisible();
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
  await page.getByRole('button', {name: /Play/}).click();
  await page.clock.runFor(8_000);
  expect(await noSideScroll(page)).toBe(true);
});
