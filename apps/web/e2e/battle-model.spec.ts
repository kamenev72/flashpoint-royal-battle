// FP-066 step 3: the Battle screen on the MODEL source, end to end against the production build
// (playwright.battle.config.ts, vite preview on 127.0.0.1). The page clock is installed and paused,
// and time moves only through page.clock.runFor, so the scripted match (FP039 journal), the
// simulated crowd (fixed seed) and the fake signer replay the same way on every run. The MODEL
// speed factor makes one chain second a quarter of a wall second.
//
// Screenshots (lobby, open round, final screen at 320 / 390 / 1440, text at 200 % and reduced motion) go to FP_BATTLE_SCREENS_DIR
// when it is set, otherwise into the test output folder.
//
// Not covered here: stale, unavailable, join_closed and final_watch. The MODEL source has no
// network, so it is never stale or unavailable, and it starts at the join deadline, so join_closed
// lasts 0 s; final_watch is the spectator run on to full time, which only repeats the final_out
// card without its knock-out line. Those states are unit-tested (tests/battle-screen*.test.ts*)
// and get browser coverage with the chain source and its stub RPC (plan step 4).
import {mkdirSync} from 'node:fs';
import {join} from 'node:path';
import {expect, test, type Locator, type Page, type TestInfo} from '@playwright/test';

const SPEED = 4;
const SEED = 39;
const WIDTHS = [320, 390, 1440] as const;
const MODEL_LABEL = 'MODEL · not on chain · scripted match · simulated players';

function guard(page: Page): string[] {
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

/** Wall ms for `seconds` of MODEL chain time. */
const wall = (seconds: number) => Math.round((seconds * 1000) / SPEED);

/** Let React render what the timers scheduled: one macrotask after its MessageChannel tick. */
async function settle(page: Page): Promise<void> {
  await page.evaluate(() => new Promise<void>(resolve => {
    const channel = new MessageChannel();
    channel.port1.onmessage = () => resolve();
    channel.port2.postMessage(0);
  }));
}

async function run(page: Page, seconds: number): Promise<void> {
  await page.clock.runFor(wall(seconds));
  await settle(page);
}

/** Advance chain time one second at a time until `target` is visible. */
async function until(page: Page, target: Locator, maxSeconds = 400): Promise<void> {
  for (let s = 0; s <= maxSeconds; s += 1) {
    if (await target.first().isVisible()) return;
    await run(page, 1);
  }
  await expect(target.first()).toBeVisible({timeout: 1});
}

async function open(page: Page, query: string): Promise<void> {
  await page.clock.install();
  await page.goto(`/battle.html?model&table&seed=${SEED}&speed=${SPEED}${query}`);
  await expect(page.getByText(MODEL_LABEL)).toBeVisible();
  await expect(page.getByRole('heading', {level: 2})).toBeVisible();
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 50));
  await settle(page);
}

/** Elements that reach past the viewport's right edge (empty when nothing scrolls sideways). */
async function overflowing(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const limit = document.documentElement.clientWidth + 0.5;
    if (document.documentElement.scrollWidth <= document.documentElement.clientWidth) return [];
    return [...document.querySelectorAll<HTMLElement>('body *')]
      .filter(el => el.getBoundingClientRect().right > limit && ![...el.children].some(c => c.getBoundingClientRect().right > limit))
      .slice(0, 5)
      .map(el => `${el.tagName.toLowerCase()}.${[...el.classList].join('.')} "${(el.textContent ?? '').slice(0, 40)}"`);
  });
}

/** Names of the CSS animations running on the page now. */
async function runningAnimations(page: Page): Promise<string[]> {
  return page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running').map(a => ('animationName' in a ? String(a.animationName) : a.constructor.name)));
}

async function shoot(page: Page, info: TestInfo, name: string): Promise<void> {
  const dir = process.env.FP_BATTLE_SCREENS_DIR || info.outputPath('screens');
  mkdirSync(dir, {recursive: true});
  const size = page.viewportSize() ?? {width: 1440, height: 900};
  for (const width of WIDTHS) {
    await page.setViewportSize({width, height: 900});
    await settle(page);
    expect(await overflowing(page), `${name} at ${width} px scrolls sideways`).toEqual([]);
    await page.screenshot({path: join(dir, `battle-${name}-${width}.png`), fullPage: true});
  }
  // Text at 200% (DS3 §8) on the narrowest phone: still no sideways scroll.
  await page.setViewportSize({width: 320, height: 900});
  await page.evaluate(() => (document.documentElement.style.fontSize = '200%'));
  await settle(page);
  expect(await overflowing(page), `${name} at 320 px with 200% text scrolls sideways`).toEqual([]);
  await page.screenshot({path: join(dir, `battle-${name}-320-text200.png`), fullPage: true});
  await page.evaluate(() => (document.documentElement.style.fontSize = ''));
  await page.setViewportSize(size);
  // Reduced motion (DS3 §8): with prefers-reduced-motion nothing on the screen animates (app.css turns
  // every animation and transition off). CSS animations run on the document timeline, not on the
  // paused page clock, so getAnimations() sees them.
  await page.emulateMedia({reducedMotion: 'reduce'});
  await settle(page);
  expect(await runningAnimations(page), `${name} animates under prefers-reduced-motion`).toEqual([]);
  await page.screenshot({path: join(dir, `battle-${name}-1440-reduced-motion.png`), fullPage: true});
  await page.emulateMedia({reducedMotion: 'no-preference'});
  await settle(page);
}

const round = (page: Page, n: number) => page.getByRole('article').filter({has: page.getByText(`Round ${n}`, {exact: true})});
const settled = (page: Page, n: number) => page.locator('.battle-history-row').filter({has: page.getByText(`Round ${n}`, {exact: true})});
const lives = (page: Page) => page.getByRole('img', {name: /(life|lives) left/});

async function pick(page: Page, n: number, outcome: string): Promise<void> {
  const card = round(page, n);
  await card.getByRole('radio', {name: outcome}).click();
  await card.getByRole('button', {name: `Lock in ${outcome}`}).click();
  await run(page, 1);
  await expect(card.getByText(`Your pick: ${outcome} · locked`)).toBeVisible();
}

test('MODEL battle: join with one life, picks on chain time, halftime keeps lives, eliminations, the pick cutoff, full time and claim', async ({page}, info) => {
  test.setTimeout(180_000);
  const errors = guard(page);
  await open(page, '');

  // Lobby: entry, countdown on chain time, Join.
  await expect(page.getByRole('heading', {level: 2, name: 'Join the battle'})).toBeVisible();
  await expect(page.getByRole('timer', {name: /Joining closes in/})).toHaveText(/^00:4\d$/);
  await shoot(page, info, 'lobby');
  await page.getByRole('button', {name: 'Join the battle'}).click();
  // While the join is sending, the busy button animates (ds-loading); under prefers-reduced-motion
  // nothing does. The page clock is paused, so the sending state holds until run().
  await settle(page);
  expect(await runningAnimations(page)).toContain('ds-loading');
  await page.emulateMedia({reducedMotion: 'reduce'});
  await settle(page);
  expect(await runningAnimations(page), 'sending join animates under prefers-reduced-motion').toEqual([]);
  await page.emulateMedia({reducedMotion: 'no-preference'});
  await run(page, 1);
  // Rule s1_h2: one ticket, one life.
  await expect(page.getByText('You are in with 1 ticket and 1 life.')).toBeVisible();
  await expect(lives(page).first()).toHaveAccessibleName('1 of 1 life left');
  await expect(page.getByRole('heading', {level: 2, name: 'You are in: kickoff soon'})).toBeVisible();

  // Round 1 opens at kickoff: the countdown runs to the pick cutoff, 3 s before the window ends.
  await until(page, page.getByRole('heading', {level: 2, name: 'Flash round open: pick now'}), 60);
  const first = round(page, 1);
  await expect(first.getByRole('timer', {name: /Pick closes in/})).toHaveText(/^00:1[0-2]$/);
  await expect(first.getByRole('radio')).toHaveCount(3);
  await expect(page.getByRole('heading', {name: 'Next goal'})).toBeFocused();
  await shoot(page, info, 'round');
  await pick(page, 1, 'England');
  await until(page, first.getByText(/^Picks England \d+ · Argentina \d+ · Nobody \d+$/), 20);

  // Round 1 settles (the 12' goal): the score is revealed only now; the right pick keeps the one life.
  await until(page, settled(page, 1), 120);
  await expect(page.getByRole('region', {name: 'Match'})).toContainText('1–0');
  await expect(settled(page, 1).getByText('England · kept')).toBeVisible();
  await expect(lives(page).first()).toHaveAccessibleName('1 of 1 life left');

  // Rounds 2 and 3 open together at 12'.
  await until(page, round(page, 3), 10);
  await pick(page, 2, 'Argentina');
  await pick(page, 3, 'Yes');
  await until(page, settled(page, 2), 200);
  await expect(lives(page).first()).toHaveAccessibleName('1 of 1 life left');

  // Round 4 by keyboard: focus moved to the new round; arrows choose, the lock sends.
  await until(page, round(page, 4), 10);
  await expect(round(page, 4).getByRole('heading', {name: 'Next goal'})).toBeFocused();
  await page.keyboard.press('Tab');
  for (const _ of [1, 2]) {
    // Radix roving focus moves (and the radio checks) in a 0 ms timeout while the key is down:
    // hold the key while the paused clock fires it, as a real key press lasts longer than 0 ms.
    await page.keyboard.down('ArrowRight');
    await page.clock.runFor(1);
    await settle(page);
    await page.keyboard.up('ArrowRight');
  }
  await expect(round(page, 4).getByRole('radio', {name: 'Nobody'})).toBeChecked();
  await page.keyboard.press('Tab');
  await expect(round(page, 4).getByRole('button', {name: 'Lock in Nobody'})).toBeFocused();
  await page.keyboard.press('Enter');
  // The lock goes away once the pick is in: focus rests on the round's status line, not the body.
  await expect(round(page, 4).locator('.battle-round-status')).toBeFocused();
  await run(page, 1);
  await expect(round(page, 4).getByText('Your pick: Nobody · locked')).toBeVisible();
  await expect(round(page, 4).locator('.battle-round-status')).toBeFocused();
  await expect(page.getByRole('heading', {level: 2, name: 'Pick locked: waiting for the window to close'})).toBeVisible();

  // Halftime changes no lives (rule s1_h2): still one pip.
  await until(page, page.getByText('Halftime: lives carry over').first(), 200);
  await expect(lives(page).first()).toHaveAccessibleName('1 of 1 life left');

  // Second half: pick the answers and survive.
  await until(page, round(page, 5), 200);
  await pick(page, 5, 'Argentina');
  await until(page, round(page, 7), 200);
  await pick(page, 6, 'England');
  await pick(page, 7, 'Yes');

  // Eliminations from the alive-wallets difference of consecutive snapshots.
  await expect(page.getByText(/^Knocked out so far: [1-9]\d*$/)).toBeVisible();
  const knocked = page.locator('.battle-history-facts div', {has: page.getByText('Knocked out', {exact: true})}).locator('dd');
  await expect(knocked.filter({hasText: /^[1-9]\d*$/}).first()).toBeVisible();

  // Round 8 (after the VAR check at 89'): after the cutoff a pick cannot be sent, the outcomes and
  // the lock are disabled with the reason, and the window closes on the round majority. Full time
  // answers it inside the first window, so it is void and the skip costs nothing.
  await until(page, round(page, 8), 250);
  const last = round(page, 8);
  await last.getByRole('radio', {name: 'Argentina'}).click();
  await until(page, last.getByText('Too late to land a pick: picks close 3 seconds before the window ends.'), 20);
  await expect(page.getByRole('heading', {level: 2, name: 'Too late to land a pick'})).toBeVisible();
  for (const radio of await last.getByRole('radio').all()) await expect(radio).toBeDisabled();
  await expect(last.getByRole('button', {name: /Lock in/})).toHaveCount(0);
  await expect(last.getByRole('radio', {checked: true})).toHaveCount(0);
  await until(page, last.getByText('Window closed: you take the round majority.'), 10);

  // Full time, then the permissionless finalize, then the claim.
  await until(page, page.getByRole('heading', {level: 2, name: 'Full time: fixing the prize'}), 120);
  await expect(settled(page, 8).getByText('Void')).toBeVisible();
  await expect(lives(page).first()).toHaveAccessibleName('1 of 1 life left');
  await until(page, page.getByRole('button', {name: 'Fix the prize'}), 40);
  await page.getByRole('button', {name: 'Fix the prize'}).click();
  await run(page, 1);
  await expect(page.getByRole('heading', {level: 2, name: 'You survived: claim your prize'})).toBeVisible();
  await expect(page.getByRole('button', {name: 'Claim prize'})).toBeFocused();
  // Let the "Prize fixed" toast time out (5 s wall) so it does not cover the claim in the shots.
  await page.clock.runFor(6000);
  await settle(page);
  await expect(page.locator('.battle-toast')).toHaveCount(0);
  await shoot(page, info, 'final');
  await page.getByRole('button', {name: 'Claim prize'}).click();
  await run(page, 1);
  await expect(page.getByRole('heading', {level: 2, name: 'Prize claimed'})).toBeVisible();
  await expect(page.getByText('Paid to your simulated wallet.')).toBeVisible();
  await expect(page.getByRole('region', {name: 'Prize', exact: true})).toContainText('MODEL · TEST USDC · NOT REAL MONEY');
  await expect(page.getByText(/^\d{1,3}(,\d{3})*\.\d{6} USDC$/).first()).toBeVisible();
  await expect(page.getByText(MODEL_LABEL)).toBeVisible();
  // The verify panel recomputes the money and the rules from the MODEL account: nothing fails.
  await expect(page.locator('.battle-verify [data-check=payout]')).toHaveAttribute('data-status', 'pass');
  await expect(page.locator('.battle-verify [data-status=fail]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('MODEL cancel scenario: too few players cancels at kickoff and the entry is refunded', async ({page}) => {
  const errors = guard(page);
  await open(page, '&scenario=cancel');
  await page.getByRole('button', {name: 'Join the battle'}).click();
  await run(page, 1);
  await until(page, page.getByRole('heading', {level: 2, name: 'You are in: waiting for kickoff'}).or(page.getByRole('heading', {level: 2, name: 'Battle cancelled: entries are refunded'})), 60);
  await until(page, page.getByRole('heading', {level: 2, name: 'Battle cancelled: entries are refunded'}), 10);
  await expect(page.getByText('Too few players joined before kickoff.')).toBeVisible();
  await expect(page.getByRole('button', {name: 'Refund entry'})).toBeFocused();
  await page.getByRole('button', {name: 'Refund entry'}).click();
  await run(page, 1);
  await expect(page.getByText('Entry refunded.')).toBeVisible();
  await expect(page.locator('.battle-toast').filter({hasText: 'Entry refunded'})).toBeVisible();
  await expect(page.locator('.battle-verify [data-check=refunds]')).toHaveAttribute('data-status', 'pass');
  await expect(page.locator('.battle-verify [data-status=fail]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('MODEL spectator: no wallet, picks disabled with the reason', async ({page}) => {
  const errors = guard(page);
  await open(page, '&scenario=watch');
  await expect(page.getByText('Watching · no wallet')).toBeVisible();
  await expect(page.getByText('Watching without a wallet: a wallet is needed to join.')).toBeVisible();
  await expect(page.getByRole('button', {name: 'Join the battle'})).toHaveCount(0);
  // The headline speaks for the spectator: watching, never "pick now".
  await until(page, page.getByRole('heading', {level: 2, name: 'Flash round open: watching'}), 60);
  await expect(page.getByRole('heading', {level: 2, name: 'Flash round open: pick now'})).toHaveCount(0);
  const first = round(page, 1);
  await expect(first.getByText('Watching: only players who joined can pick.')).toBeVisible();
  for (const radio of await first.getByRole('radio').all()) await expect(radio).toBeDisabled();
  expect(errors).toEqual([]);
});

test('MODEL slow signer with the piggy bank: the majority knocks the one-life player out, who keeps answering for points and gets a boost for the next match', async ({page}, info) => {
  test.setTimeout(180_000);
  const errors = guard(page);
  // The fake signer takes 6 chain seconds: a pick sent just before the cutoff lands after window_end.
  await open(page, '&latency=6');
  await page.getByRole('button', {name: 'Join the battle'}).click();
  await run(page, 7);
  await expect(page.getByText('You are in with 1 ticket and 1 life.')).toBeVisible();

  await until(page, page.getByRole('heading', {level: 2, name: 'Flash round open: pick now'}), 60);
  const first = round(page, 1);
  await until(page, first.getByRole('timer', {name: /Pick closes in/}).filter({hasText: /^00:01$/}), 20);
  await first.getByRole('radio', {name: 'England'}).click();
  await first.getByRole('button', {name: 'Lock in England'}).click();
  await expect(page.getByRole('heading', {level: 2, name: 'Sending your pick'})).toBeVisible();
  await run(page, 7);
  const refusal = page.locator('.battle-toast[data-status=failed]');
  await expect(refusal).toContainText('Pick refused');
  await expect(refusal).toContainText('Round 1: England · The pick window closed before it landed.');
  await expect(first.getByText('Window closed: you take the round majority.')).toBeVisible();
  await expect(page.getByRole('heading', {level: 2, name: 'Awaiting the answer'})).toBeVisible();

  // Rounds 2 and 3 open 72 chain seconds (18 wall seconds) later: the refusal is still there.
  await until(page, round(page, 3), 100);
  await expect(refusal).toContainText('The pick window closed before it landed.');
  await refusal.getByRole('button', {name: 'Dismiss'}).click();
  await expect(refusal).toHaveCount(0);

  // Round 1 counted on the majority the player was left with (Argentina; the answer was England):
  // with one life (rule s1_h2) the player is out of the battle, but the piggy bank goes on.
  await expect(settled(page, 1).getByText('Argentina (majority) · life lost')).toBeVisible();
  await expect(page.getByRole('heading', {level: 2, name: 'Out of the battle: answer for the piggy bank'})).toBeVisible();
  await expect(page.getByRole('note')).toHaveText('Out in round 1: the piggy bank goes on');
  await expect(lives(page).first()).toHaveAccessibleName('Out: no lives left');
  const piggy = page.getByRole('region', {name: 'Piggy bank', exact: true});
  await expect(piggy).toContainText('Your boost if the match ended now');
  // Round 2: the out player answers for points (no battle pick, no majority).
  const second = round(page, 2);
  await expect(second.getByText('Answer for points: a right answer grows your boost. No answer, no points.')).toBeVisible();
  await second.getByRole('radio', {name: 'England'}).click();
  await second.getByRole('button', {name: 'Lock in England for points'}).click();
  await expect(second.getByText('Your answer: England · for the piggy bank')).toBeVisible();
  for (const radio of await second.getByRole('radio').all()) await expect(radio).toBeDisabled();
  await until(page, settled(page, 2), 200);
  await expect(settled(page, 2).getByText('Out before this round')).toBeVisible();
  await expect(piggy.getByText(/^Round \d+: (\+\d+\.\d points( · rare answer)?|no points)$/)).toBeVisible();
  await shoot(page, info, 'kop-out');

  // Full time: the out player sees the fixed prize per ticket, with the test-money note.
  await until(page, page.getByRole('heading', {level: 2, name: 'Full time: you were knocked out'}), 700);
  await expect(page.getByText('You were knocked out in round 1.')).toBeVisible();
  await expect(page.getByText('Prize per ticket')).toBeVisible();
  await expect(page.getByRole('region', {name: 'Prize', exact: true})).toContainText('MODEL · TEST USDC · NOT REAL MONEY');
  await expect(page.getByText(MODEL_LABEL)).toBeVisible();
  await expect(piggy).toContainText('Your boost for the next match');
  await expect(piggy).toContainText('MODEL · TEST USDC · NOT REAL MONEY');
  await shoot(page, info, 'kop-final');
  expect(errors).toEqual([]);
});

test('MODEL without the piggy bank (?kop=0): a pick landing after the window is refused; the majority knocks the one-life player out, who watches to full time', async ({page}) => {
  test.setTimeout(180_000);
  const errors = guard(page);
  // The fake signer takes 6 chain seconds: a pick sent just before the cutoff lands after window_end.
  await open(page, '&latency=6&kop=0');
  await page.getByRole('button', {name: 'Join the battle'}).click();
  await run(page, 7);
  await expect(page.getByText('You are in with 1 ticket and 1 life.')).toBeVisible();

  await until(page, page.getByRole('heading', {level: 2, name: 'Flash round open: pick now'}), 60);
  const first = round(page, 1);
  await until(page, first.getByRole('timer', {name: /Pick closes in/}).filter({hasText: /^00:01$/}), 20);
  await first.getByRole('radio', {name: 'England'}).click();
  await first.getByRole('button', {name: 'Lock in England'}).click();
  await expect(page.getByRole('heading', {level: 2, name: 'Sending your pick'})).toBeVisible();
  await run(page, 7);
  const refusal = page.locator('.battle-toast[data-status=failed]');
  await expect(refusal).toContainText('Pick refused');
  await expect(refusal).toContainText('Round 1: England · The pick window closed before it landed.');
  await expect(first.getByText('Window closed: you take the round majority.')).toBeVisible();
  await expect(page.getByRole('heading', {level: 2, name: 'Awaiting the answer'})).toBeVisible();

  // Rounds 2 and 3 open 72 chain seconds (18 wall seconds) later: the refusal is still there.
  await until(page, round(page, 3), 100);
  await expect(refusal).toContainText('The pick window closed before it landed.');
  await refusal.getByRole('button', {name: 'Dismiss'}).click();
  await expect(refusal).toHaveCount(0);

  // Round 1 counted on the majority the player was left with (Argentina; the answer was England):
  // with one life (rule s1_h2) the player is out, and the headline, the overlay and the cards say so.
  await expect(settled(page, 1).getByText('Argentina (majority) · life lost')).toBeVisible();
  await expect(page.getByRole('heading', {level: 2, name: 'You are out: watching'})).toBeVisible();
  await expect(page.getByRole('note')).toHaveText('Out in round 1: watching');
  await expect(round(page, 2).getByText('You are out: watching this round.')).toBeVisible();
  for (const radio of await round(page, 2).getByRole('radio').all()) await expect(radio).toBeDisabled();
  await expect(lives(page).first()).toHaveAccessibleName('Out: no lives left');
  await until(page, settled(page, 2), 200);
  await expect(settled(page, 2).getByText('Out before this round')).toBeVisible();
  await expect(settled(page, 2).getByText(/kept/)).toHaveCount(0);

  // Full time: the out player sees the fixed prize per ticket, with the test-money note.
  await until(page, page.getByRole('heading', {level: 2, name: 'Full time: you were knocked out'}), 700);
  await expect(page.getByText('You were knocked out in round 1.')).toBeVisible();
  await expect(page.getByText('Prize per ticket')).toBeVisible();
  await expect(page.getByRole('region', {name: 'Prize', exact: true})).toContainText('MODEL · TEST USDC · NOT REAL MONEY');
  await expect(page.getByText(MODEL_LABEL)).toBeVisible();
  expect(errors).toEqual([]);
});

test('rules dialog opens from the header, closes with Escape and returns focus', async ({page}) => {
  const errors = guard(page);
  await page.goto('/battle.html?model&table');
  const trigger = page.getByRole('button', {name: 'Rules'});
  await trigger.click();
  const dialog = page.getByRole('dialog', {name: 'How Battle works'});
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('No pick counts as the round majority: the outcome with the most tickets.');
  await expect(dialog).toContainText('You start with one life.');
  await expect(dialog).toContainText('Bonus life: in a counted round opened in the second half');
  await expect(dialog).toContainText('MODEL: a tie is broken by a seeded random draw instead of the round hash.');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();
  expect(errors).toEqual([]);
});
