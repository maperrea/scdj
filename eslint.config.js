// A small rule set: bugs the type checker (svelte-check) doesn't catch, not style.
// Formatting is prettier's job.
import svelte from 'eslint-plugin-svelte';
import svelteParser from 'svelte-eslint-parser';
import ts from 'typescript-eslint';

const parserOptions = {
  projectService: true,
  tsconfigRootDir: import.meta.dirname,
  extraFileExtensions: ['.svelte'],
};

const rules = {
  // A backend call whose error isn't handled fails silently: no toast, nothing.
  '@typescript-eslint/no-floating-promises': 'error',
  '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_', varsIgnorePattern: '^_' }],
  eqeqeq: ['error', 'smart'],
  'no-console': 'error',
};

export default [
  {
    ignores: ['**/node_modules/', '**/.svelte-kit/', '**/build/', 'target/', 'packages/types/src/generated/'],
  },
  {
    files: ['**/*.ts'],
    languageOptions: { parser: ts.parser, parserOptions },
    plugins: { '@typescript-eslint': ts.plugin },
    rules: { ...rules, 'prefer-const': 'error' },
  },
  ...svelte.configs.base,
  {
    files: ['**/*.svelte', '**/*.svelte.ts'],
    languageOptions: { parser: svelteParser, parserOptions: { ...parserOptions, parser: ts.parser } },
    plugins: { '@typescript-eslint': ts.plugin },
    rules: {
      ...rules,
      'prefer-const': 'off',
      // Understands runes (`let { … } = $props()`).
      'svelte/prefer-const': 'error',
      // Without keys, rows can get mixed up when a list changes.
      'svelte/require-each-key': 'error',
      'svelte/no-at-html-tags': 'error',
    },
  },
];
