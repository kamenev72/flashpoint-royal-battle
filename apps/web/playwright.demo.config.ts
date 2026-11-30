// FP-039 MODEL demo e2e against the production demo build (vite.demo.config.ts), served by
// `vite preview` on FP_DEMO_PORT (default 4193), never on the app suite's 4173.
import {defineConfig} from '@playwright/test';

const port = Number(process.env.FP_DEMO_PORT ?? 4193);
export default defineConfig({
  testDir: './e2e', testMatch: /fp039-.*\.spec\.ts$/, workers: 1, fullyParallel: false, retries: 0,
  use: {browserName: 'chromium', baseURL: `http://127.0.0.1:${port}`, viewport: {width: 1440, height: 900}, trace: 'retain-on-failure'},
  webServer: {command: 'vite build --config vite.demo.config.ts && vite preview --config vite.demo.config.ts', env: {FP_DEMO_PORT: String(port)},
    url: `http://127.0.0.1:${port}/e2e/fixtures/fp039-match.html`, reuseExistingServer: false, timeout: 120_000},
  reporter: [['list']],
});
