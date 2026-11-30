import {defineConfig} from '@playwright/test';
import {execFileSync} from 'node:child_process';

const nodePaths: Partial<Record<NodeJS.Platform, string>> = {
 darwin:'~/.local/share/flashpoint/toolchains/node-v24.21.0-npm-11.6.2/bin/node',
 linux:'/opt/flashpoint/node-24.21.0/bin/node',
};
const node = nodePaths[process.platform];
if (!node || execFileSync(node,['--version'],{encoding:'utf8',env:{LANG:'C',LC_ALL:'C'}}).trim() !== 'v24.21.0') {
 throw new Error('unsupported FP005 Node runtime');
}

export default defineConfig({
 testDir:'./e2e',workers:1,fullyParallel:false,retries:0,
 use:{browserName:'chromium',baseURL:'http://127.0.0.1:4199',trace:'retain-on-failure'},
 webServer:{
  command:`${node} ../../node_modules/vite/bin/vite.js --host 127.0.0.1 --port 4199 --strictPort`,
  url:'http://127.0.0.1:4199/',reuseExistingServer:false,
 },
 reporter:[['list']],
});
