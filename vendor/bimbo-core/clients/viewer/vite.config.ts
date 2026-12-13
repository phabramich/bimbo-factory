import { defineConfig } from 'vite';

const target = process.env.VITE_BIMBO_SERVER ?? 'http://127.0.0.1:3000';

export default defineConfig({
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target,
        changeOrigin: true,
        ws: true,
      },
      '/ws': {
        target,
        changeOrigin: true,
        ws: true,
      },
      '/health': {
        target,
        changeOrigin: true,
      },
    },
  },
  worker: { format: 'es' },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
});
