import { defineConfig } from 'vite';
import { fileURLToPath } from 'node:url';

const r = (p) => fileURLToPath(new URL(p, import.meta.url));

export default defineConfig({
  base: '/assets/arena/',
  publicDir: r('../assets/sprites'),
  server: {
    port: 5173,
    fs: { allow: [r('..')] },
  },
  build: {
    outDir: r('../public/assets/arena'),
    emptyOutDir: true,
    target: 'es2020',
    assetsInlineLimit: 0,
    rollupOptions: {
      input: r('src/main.js'),
      output: {
        entryFileNames: 'arena.js',
        chunkFileNames: 'chunks/[name].js',
        assetFileNames: '[name][extname]',
      },
    },
  },
});
