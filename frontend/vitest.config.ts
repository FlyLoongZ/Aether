import { defineConfig } from 'vitest/config'
import vue from '@vitejs/plugin-vue'
import { sharedResolve } from './vite.shared.ts'

export default defineConfig({
  plugins: [vue()],
  define: {
    // Production bundles replace this with the real build-time value. Tests mock
    // the demo-mode module; keep a compile-time default for anything that does not.
    __AETHER_DEMO__: 'false',
  },
  test: {
    globals: true,
    environment: 'jsdom',
    setupFiles: ['./src/tests/vitest.setup.ts'],
    coverage: {
      provider: 'v8',
      reporter: ['text', 'json', 'html'],
      exclude: [
        'node_modules/',
        'dist/',
        '**/*.spec.ts',
        '**/*.d.ts',
        '**/vite.config.ts'
      ]
    }
  },
  resolve: sharedResolve,
})
