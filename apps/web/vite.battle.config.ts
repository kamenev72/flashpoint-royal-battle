// Production build of the standalone Battle page (FP-066): battle.html -> src/battle/main.tsx.
// Build: npm --workspace apps/web exec -- vite build --config vite.battle.config.ts
// Serve: npm --workspace apps/web exec -- vite preview --config vite.battle.config.ts (FP_BATTLE_PORT, default 4195)
// FP_BATTLE_BASE sets the URL the bundle is served under (default /; site/build-battle.sh uses
// /battle/, so the assets load from /battle/assets/). Public files (/fonts, /brand) keep their site-root
// URLs whatever the base: the site serves them once, at its root.
// FP_BATTLE_OUT overrides the output directory (default dist/battle, inside the ignored dist/). It is
// never dist itself: emptying it would delete dist/index.html, which tests/design-tokens.test.ts and
// e2e/ds3-catalog.spec.ts read.
// public/ is not copied (build.copyPublicDir false, so the effect of publicDir: false without its
// "/fonts/... didn't resolve" warnings: tokens.css URLs still resolve against public/ at build time).
// The page loads only /fonts and /brand, which the site already serves at its root, so the build
// holds just battle.html and assets/battle-*; preview serves those two folders from public/ the same
// way. The match journal is imported raw into the bundle (src/battle/journals.ts), so no journal file
// is copied.
import {createReadStream, existsSync} from 'node:fs';
import {resolve, sep} from 'node:path';
import {defineConfig, type Plugin} from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

export const BATTLE_ENTRY = 'battle.html';
/** Ports of other suites: app dev server and web-e2e 4173, MODEL demo 4193, FP005 4199, NORMAL Main 8090. */
export const BATTLE_RESERVED_PORTS: readonly number[] = Object.freeze([4173, 4193, 4199, 8090]);
const port = Number(process.env.FP_BATTLE_PORT ?? 4195);
if (!Number.isInteger(port) || port < 1024 || port > 65535 || BATTLE_RESERVED_PORTS.includes(port)) throw Error('FP_BATTLE_PORT must be a free port other than 4173, 4193, 4199 and 8090');
const outDir = process.env.FP_BATTLE_OUT ?? 'dist/battle';
/** The build empties outDir, so it must sit strictly inside dist/ (never dist itself: the app build owns dist/index.html) or inside $TMPDIR. */
const within = (dir: string | undefined) => dir !== undefined && dir !== '' && resolve(import.meta.dirname, outDir).startsWith(resolve(dir) + sep);
if (!within(resolve(import.meta.dirname, 'dist')) && !within(process.env.TMPDIR)) throw Error('FP_BATTLE_OUT must be inside apps/web/dist/ (not dist itself) or inside $TMPDIR: the build empties it');

const base = process.env.FP_BATTLE_BASE ?? '/';
if (!/^\/(?:[a-z0-9-]+\/)*$/.test(base)) throw Error('FP_BATTLE_BASE must be an absolute path that ends in /, such as /battle/');

const STATIC = /^\/(fonts|brand)\/[A-Za-z0-9._-]+\.(woff2|png)$/;
const TYPES: Readonly<Record<string, string>> = {woff2: 'font/woff2', png: 'image/png'};

/** Preview: `/`, `/battle` and `/battle/` load the page (query kept); /fonts and /brand come from public/ as on the site. */
const battlePreview: Plugin = {name: 'fp066-battle-preview', configurePreviewServer(server) {
  server.middlewares.use((request, response, next) => {
    const [path = '/', ...query] = (request.url ?? '/').split('?');
    if (path === '/' || path === '/battle' || path === '/battle/') request.url = '/' + BATTLE_ENTRY + (query.length ? '?' + query.join('?') : '');
    const file = STATIC.test(path) ? resolve(import.meta.dirname, 'public', path.slice(1)) : null;
    if (file && existsSync(file)) {
      response.setHeader('Content-Type', TYPES[path.split('.').pop()!]!);
      createReadStream(file).pipe(response);
      return;
    }
    next();
  });
}};

export default defineConfig({
  root: import.meta.dirname,
  base,
  // Public files (fonts in tokens.css and the preload links) stay at the site root under any base.
  experimental: {renderBuiltUrl: (filename: string, {type}: {type: 'public' | 'asset'}) => (type === 'public' ? '/' + filename : undefined)},
  define: {'process.env.NODE_ENV': JSON.stringify('production')},
  plugins: [react(), tailwindcss(), battlePreview],
  build: {outDir, emptyOutDir: true, copyPublicDir: false, rollupOptions: {input: resolve(import.meta.dirname, BATTLE_ENTRY)}},
  preview: {host: '127.0.0.1', port, strictPort: true},
});
