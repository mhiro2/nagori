import { svelte } from '@sveltejs/vite-plugin-svelte';
import { svelteTesting } from '@testing-library/svelte/vite';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [svelte(), svelteTesting()],
  test: {
    environment: 'jsdom',
    // Starting a process and loading jsdom for every file cost more than the tests
    // themselves. This reuses both; each file still gets its own DOM and globals,
    // but process state such as `process.env` is shared, so tests must restore it.
    // `vmThreads` is no substitute: a worker thread cannot switch `TZ`, which the
    // date-preset tests do.
    pool: 'vmForks',
    globals: false,
    setupFiles: ['src/test-setup.ts'],
    include: ['src/**/*.test.ts'],
    coverage: {
      provider: 'v8',
      reporter: ['text', 'lcov'],
      reportsDirectory: 'coverage',
      include: ['src/**/*.{ts,svelte}'],
      exclude: [
        'src/**/*.test.ts',
        'src/main.ts',
        'src/svelte.d.ts',
        'src/test-setup.ts',
        'src/app/test-helpers/**',
        'src/app/lib/i18n/locales/**',
      ],
      thresholds: {
        statements: 80,
        branches: 70,
        functions: 80,
        lines: 80,
      },
    },
  },
});
