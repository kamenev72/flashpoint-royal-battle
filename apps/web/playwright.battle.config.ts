// FP-066 Battle page e2e against its production build (vite.battle.config.ts), served by
// `vite preview` on FP_BATTLE_PORT (default 4195), never on the 4173 of web-e2e or the demo's 4193.
// testMatch reads the file name only: this plan's worktree folder (fp-066-battle-screen) contains
// `battle-`, so an unanchored /battle-.*\.spec\.ts$/ matched every spec path of the app there.
import {defineConfig} from '@playwright/test';

const port = Number(process.env.FP_BATTLE_PORT ?? 4195);
export default defineConfig({
  testDir: './e2e', testMatch: /(^|\/)battle-[^/]*\.spec\.ts$/, workers: 1, fullyParallel: false, retries: 0,
  use: {browserName: 'chromium', baseURL: `http://127.0.0.1:${port}`, viewport: {width: 1440, height: 900}, trace: 'retain-on-failure'},
  webServer: {command: 'vite build --config vite.battle.config.ts && vite preview --config vite.battle.config.ts', env: {FP_BATTLE_PORT: String(port)},
    url: `http://127.0.0.1:${port}/battle.html`, reuseExistingServer: false, timeout: 120_000},
  reporter: [['list']],
});
