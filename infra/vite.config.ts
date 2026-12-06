import { defineConfig } from 'vite-plus';

export default defineConfig({
  fmt: {
    printWidth: 100,
    singleQuote: true,
    semi: true,
    ignorePatterns: ['cdk.out/**', 'lib/spa-rewrite.js'],
  },
  lint: {
    ignorePatterns: ['cdk.out/**', 'lib/spa-rewrite.js'],
    options: {
      typeAware: true,
      typeCheck: true,
    },
    rules: {
      'typescript/no-explicit-any': 'error',
    },
  },
  test: {
    environment: 'node',
    include: ['tests/**/*.test.ts'],
  },
});
