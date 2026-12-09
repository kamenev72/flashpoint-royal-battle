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

/** Play → the rules (four steps) → demo wallet popup (Next, Connect) → 1 ticket → Confirm → Start match replay, on Playwright's clock. */
async function enter(page: Page, onTour?: () => Promise<void>): Promise<void> {
  await page.getByRole('button', {name: /Play/}).click();
  const tour = page.getByRole('dialog', {name: 'How Royal Battle works'});
  await expect(tour).toBeVisible();
  await onTour?.();
  for (let i = 0; i < 3; i += 1) await tour.getByRole('button', {name: 'Next'}).click();
  await tour.getByRole('button', {name: 'Play', exact: true}).click();
  await expect(tour).toHaveCount(0);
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
  // Kickoff, nothing answered yet: positions only, on what was paid ($10 for the one ticket); no multiplier, no PnL.
  await expect(page.locator('.arena-you')).toContainText('$10.00');
  await expect(page.locator('.arena-you')).toContainText('your position · 1 ticket × $10');
  expect(await page.locator('.arena-core').textContent()).not.toContain('×');
  expect(new Set(await page.locator('.arena-lb-pnl').allTextContents())).toEqual(new Set(['—']));
  // Pick, then let the match run to full time.
  await question.getByRole('button').first().click();
  // Answered: the slot shows the call locked in, not the card again.
  await expect(page.locator('.arena-locked')).toContainText('Your calls are in');
  const done = page.getByRole('dialog', {name: /Full time|You survived/});
  // The 12' goal opens two questions. Before any is answered the card has the usual note; once one is answered the
  // other says it still needs an answer (a skipped one plays the majority).
  const pair = page.locator('.arena-q[data-state="round_open"]').filter({hasText: 'Question 1 of 2'});
  for (let i = 0; i < 40 && !(await pair.isVisible()); i += 1) await page.clock.runFor(500);
  await expect(pair).toBeVisible();
  await expect(page.locator('.arena-q-more')).toHaveCount(0);
  await pair.getByRole('button').first().click();
  await expect(page.locator('.arena-q-more')).toContainText('One more to answer');
  // Skipping it plays the majority's wrong No: out. The boost questions that follow keep the presenter's hint dot on
  // the scripted answer, and never the banner.
  let boostHint = false;
  for (let i = 0; i < 80 && !(await done.isVisible()); i += 1) {
    await page.clock.runFor(2_000);
    boostHint ||= (await page.locator('.arena-q[data-boost="yes"] button[data-hint="yes"]').count()) > 0;
    expect(await page.locator('.arena-q[data-boost="yes"] .arena-q-more').count()).toBe(0);
  }
  expect(boostHint).toBe(true);
  await expect(done).toBeVisible();
  // The crowd is a canvas with a backing store, and fewer players are alive than joined.
  expect(await page.locator('.arena-ring canvas').evaluate(c => (c as HTMLCanvasElement).width)).toBeGreaterThan(0);
  const [alive, joined] = (await page.locator('.arena-alive').textContent())!.match(/\d+/g)!.map(Number);
  expect(alive).toBeGreaterThan(0);
  expect(alive).toBeLessThan(joined!);
  await expect(done.getByRole('button', {name: /Play again/})).toBeVisible();
  // The payout screen keeps the simulation label in view.
  await expect(done.getByText('Simulation · test USDC')).toBeVisible();
  // The full-time window closes with Escape or ×; the slot keeps the result and its actions and shows the window again.
  await page.keyboard.press('Escape');
  await expect(done).toHaveCount(0);
  await expect(page.locator('.arena-final-panel')).toContainText('Full time');
  await page.getByRole('button', {name: 'Show result'}).click();
  await expect(done).toBeVisible();
  await done.getByRole('button', {name: 'Close'}).click();
  await expect(done).toHaveCount(0);
  // The Leaderboard page never shows the window.
  await page.locator('.arena-nav').getByRole('button', {name: 'Leaderboard'}).click();
  await expect(page.getByRole('button', {name: 'Show result'})).toHaveCount(0);
  await expect(done).toHaveCount(0);
  await page.locator('.arena-nav').getByRole('button', {name: 'Match'}).click();
  await page.getByRole('button', {name: 'Show result'}).click();
  await expect(done).toBeVisible();
  // Play again goes back to the ticket screen, the wallet still connected; nothing of the last match stays.
  await done.getByRole('button', {name: /Play again/}).click();
  await expect(page.getByRole('heading', {name: 'Your position'})).toBeVisible();
  await expect(page.locator('.arena-verdict')).toHaveCount(0);
  await expect(page.locator('.arena-final-panel')).toHaveCount(0);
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
  // The rules walkthrough fits the phone too.
  await enter(page, async () => expect(await noSideScroll(page)).toBe(true));
  await page.clock.runFor(8_000);
  expect(await noSideScroll(page)).toBe(true);
  // The top bar wraps instead of clipping: the wallet chip stays on screen.
  for (const width of [320, 768]) {
    await page.setViewportSize({width, height: 800});
    const box = await page.locator('.arena-wallet').boundingBox();
    expect(box && box.x + box.width <= width + 0.5).toBe(true);
  }
});
