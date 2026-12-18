import { defineConfig } from 'vite';

const target = process.env.VITE_FACTORY_SERVER ?? 'http://127.0.0.1:4100';

export default defineConfig({
  resolve: {
    dedupe: ['three'],
  },
  server: {
    port: 5175,
    proxy: {
      '/factory': { target, changeOrigin: true },
      '/api': { target, changeOrigin: true, ws: true },
      '/ws': { target, changeOrigin: true, ws: true },
      '/health': { target, changeOrigin: true },
      '/studio': { target, changeOrigin: true },
      '/assets': { target, changeOrigin: true },
      '/presentation': { target, changeOrigin: true },
    },
  },
  build: {
    outDir: 'dist',
    assetsDir: 'factory-assets',
    emptyOutDir: true,
  },
});
