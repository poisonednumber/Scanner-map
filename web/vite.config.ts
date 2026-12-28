import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vitest/config'

export default defineConfig(async ({ mode }) => ({
  plugins: [
    svelte(),
    // The simulated server lives outside src and is only ever loaded by the dev server.
    ...(mode === 'mock' ? [(await import('./mock/plugin')).mockServer()] : []),
  ],
  build: { target: 'es2022', emptyOutDir: true, assetsInlineLimit: 0, chunkSizeWarningLimit: 1100, modulePreload: { polyfill: false } },
  server: { port: 5199, proxy: mode === 'mock' ? undefined : { '/api': { target: 'http://localhost:3000', ws: true } } },
  test: { include: ['src/**/*.test.ts'] },
}))
