// FP-066 step 1: the standalone Battle page builds, mounts and labels its mode. Runs against the
// production build in vite preview (playwright.battle.config.ts), no network beyond 127.0.0.1.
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

test('MODEL mode is labelled as not on chain and runs the scripted match lobby', async ({page}) => {
  const errors = collectErrors(page);
  await page.goto('/battle.html?model&table');
  await expect(page.getByRole('heading', {level: 1, name: 'Flashpoint Battle'})).toBeVisible();
  await expect(page.getByText('MODEL · not on chain · scripted match · simulated players')).toBeVisible();
  await expect(page.getByRole('heading', {level: 2, name: 'Join the battle'})).toBeVisible();
  await expect(page.getByText('Joining closes in')).toBeVisible();
  expect(errors).toEqual([]);
});

test('the page fits a 320 px phone without horizontal scroll', async ({page}) => {
  await page.setViewportSize({width: 320, height: 640});
  await page.goto('/battle.html?model&table');
  await expect(page.getByRole('heading', {level: 2})).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
});
