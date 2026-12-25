import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

// The Lanista server serves the embedded UI at /ui/ (crates/lanista-api/src/webui.rs).
// For `npm run dev`, /api and /guacamole are proxied to LANISTA_URL
// (default https://127.0.0.1:8080, self-signed certificates accepted).
const target = process.env.LANISTA_URL ?? 'https://127.0.0.1:8080';

export default defineConfig({
  base: '/ui/',
  plugins: [react()],
  server: {
    proxy: {
      '/api': { target, changeOrigin: true, secure: false, ws: true },
      '/guacamole': { target, changeOrigin: true, secure: false, ws: true },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
});
