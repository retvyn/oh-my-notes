import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import path from 'node:path';

export default defineConfig({
  plugins: [react()],
  base: './',
  build: {
    target: 'chrome90',
    outDir: path.resolve(__dirname, '../android/app/src/main/assets/web'),
    emptyOutDir: true,
    sourcemap: false,
    assetsInlineLimit: 4096,
    cssTarget: 'chrome90',
    rollupOptions: {
      output: {
        manualChunks: undefined
      }
    }
  }
});
