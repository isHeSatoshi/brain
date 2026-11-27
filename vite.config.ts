import { defineConfig } from 'vite';

export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**', '**/sidecar/**'] },
  },
  build: {
    target: 'es2022',
    minify: 'esbuild',
    cssMinify: true,
  },
});
