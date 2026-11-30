import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
export default defineConfig({plugins: [react()], resolve: {alias: {'/memes/comeback.svg?raw': new URL('./public/memes/comeback.svg', import.meta.url).pathname+'?raw'}}, test: {environment: 'jsdom', include: ['tests/**/*.test.{ts,tsx}'], passWithNoTests: false}});
