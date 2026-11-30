// Production build of the FP-039 MODEL demo (scripted match, TEST USDC, no funds move).
// Build: npm --workspace apps/web exec -- vite build --config vite.demo.config.ts
// Serve: npm --workspace apps/web exec -- vite preview --config vite.demo.config.ts (FP_DEMO_PORT, default 4193)
// FP_DEMO_OUT overrides the output directory (default dist/fp039-demo, inside the ignored dist/).
import {resolve} from 'node:path';
import {defineConfig, type Plugin} from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

/** Hosts the MODEL entry accepts (`modelLocation` in e2e/fixtures/fp039-bridge.ts). Exact names or
 * `*.suffix`; the public demo is served from ffflash.trade and Vercel preview deployments. */
export const DEMO_ALLOWED_HOSTS = Object.freeze(['127.0.0.1', 'ffflash.trade', 'www.ffflash.trade', '*.vercel.app']);
for (const host of DEMO_ALLOWED_HOSTS) if (!/^(\*\.)?[a-z0-9-]+(\.[a-z0-9-]+)*$/.test(host)) throw Error('Invalid demo host ' + host);

export const DEMO_ENTRY = 'e2e/fixtures/fp039-match.html';
const port = Number(process.env.FP_DEMO_PORT ?? 4193);
if (!Number.isInteger(port) || port < 1024 || port > 65535 || port === 4173) throw Error('FP_DEMO_PORT must be a free port other than 4173');

/** The demo's app routes all load the one MODEL page (vercel.json does the same rewrite in production). */
const modelRoutes: Plugin = {name: 'fp039-model-routes', configurePreviewServer(server) {
  server.middlewares.use((request, _response, next) => {
    const [path, ...query] = (request.url ?? '/').split('?');
    if (request.headers.accept?.includes('text/html') && (path === '/' || path === '/markets' || /^\/markets\/[a-f0-9]{64}$/.test(path!) || path === '/leaderboard' || /^\/profiles?\/[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(path!)))
      request.url = '/' + DEMO_ENTRY + (query.length ? '?' + query.join('?') : '');
    next();
  });
}};

export default defineConfig({
  root: import.meta.dirname,
  define: {'process.env.NODE_ENV': JSON.stringify('production'), __FP039_DEMO_HOSTS__: JSON.stringify(DEMO_ALLOWED_HOSTS)},
  plugins: [react(), tailwindcss(), modelRoutes],
  build: {outDir: process.env.FP_DEMO_OUT ?? 'dist/fp039-demo', emptyOutDir: true, rollupOptions: {input: resolve(import.meta.dirname, DEMO_ENTRY)}},
  preview: {host: '127.0.0.1', port, strictPort: true},
});
