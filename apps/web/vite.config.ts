import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite-plus';
import { playwright } from 'vite-plus/test/browser-playwright';

const DEV_BACKEND_ORIGIN = process.env['PORTAL_DEV_BACKEND'] ?? 'http://127.0.0.1:8787';

export default defineConfig({
  plugins: [
    sveltekit({
      adapter: adapter({
        out: 'build',
        precompress: false,
      }),
      csp: {
        mode: 'hash',
        directives: {
          'default-src': ['self'],
          'script-src': ['self', 'wasm-unsafe-eval'],
          'worker-src': ['self'],
          'connect-src': ['self'],
          'img-src': ['self', 'data:'],
          'style-src': ['self', 'unsafe-inline'],
          'font-src': ['self'],
          'object-src': ['none'],
          'base-uri': ['self'],
          'frame-ancestors': ['none'],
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
  ssr: {
    // Bundle `sanitize-html` (and its ESM-only `htmlparser2` dep) into pure ESM server output
    // so AWS Lambda `nodejs24.x` (`--no-experimental-require-module`) never hits ERR_REQUIRE_ESM.
    noExternal: ['sanitize-html'],
  },
  fmt: {
    printWidth: 100,
    singleQuote: true,
    semi: true,
    ignorePatterns: [
      '.svelte-kit/**',
      'build/**',
      'dist-lambda/**',
      'src/lib/banner/*-l2a-data.json',
    ],
  },
  lint: {
    ignorePatterns: [
      '.svelte-kit/**',
      'build/**',
      'dist-lambda/**',
      'src/lib/banner/*-l2a-data.json',
    ],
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
