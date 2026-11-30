import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
export default defineConfig(({command})=>({define: {'process.env.NODE_ENV': JSON.stringify(command==='build'?'production':'development')}, plugins: [react(), tailwindcss()], server: {host: '127.0.0.1', port: 4173, strictPort: true}, preview: {host: '127.0.0.1', port: 4173, strictPort: true}}));
