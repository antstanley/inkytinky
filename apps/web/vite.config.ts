import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite-plus';
import { playwright } from 'vite-plus/test/browser-playwright';

const DEV_BACKEND_ORIGIN = process.env['PORTAL_DEV_BACKEND'] ?? 'http://127.0.0.1:8787';

export default defineConfig({
  plugins: [
    sveltekit({
      adapter: adapter({
        pages: 'build',
        assets: 'build',
        fallback: 'index.html',
        precompress: false,
        strict: true,
      }),
      csp: {
        mode: 'hash',
        directives: {
          'script-src': ['self', 'wasm-unsafe-eval'],
        },
      },
    }),
  ],
  server: {
    proxy: {
      '/api': {
        target: DEV_BACKEND_ORIGIN,
        changeOrigin: false,
      },
      '/index': {
        target: DEV_BACKEND_ORIGIN,
        changeOrigin: false,
      },
      '/corpus': {
        target: DEV_BACKEND_ORIGIN,
        changeOrigin: false,
      },
    },
  },
  worker: {
    format: 'es',
  },
  optimizeDeps: {
    exclude: ['okf-search-wasm'],
  },
  fmt: {
    printWidth: 100,
    singleQuote: true,
    semi: true,
    ignorePatterns: ['.svelte-kit/**', 'build/**', 'src/lib/banner/banner-l2a-data.json'],
  },
  lint: {
    ignorePatterns: ['.svelte-kit/**', 'build/**', 'src/lib/banner/banner-l2a-data.json'],
    options: {
      typeAware: true,
      typeCheck: true,
    },
    rules: {
      'typescript/no-explicit-any': 'error',
    },
  },
  test: {
    projects: [
      {
        extends: true,
        test: {
          name: 'unit',
          environment: 'node',
          include: ['tests/unit/**/*.test.ts'],
        },
      },
      {
        extends: true,
        test: {
          name: 'browser',
          include: ['tests/browser/**/*.test.ts'],
          browser: {
            enabled: true,
            headless: true,
            provider: playwright(),
            instances: [{ browser: 'chromium' }],
          },
        },
      },
    ],
  },
});
