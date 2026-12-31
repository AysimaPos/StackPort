import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import reactHooks from 'eslint-plugin-react-hooks';
import reactRefresh from 'eslint-plugin-react-refresh';

export default tseslint.config(
  { ignores: ['dist', 'src-tauri', 'node_modules'] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ['**/*.{ts,tsx}'],
    plugins: { 'react-hooks': reactHooks, 'react-refresh': reactRefresh },
    rules: {
      ...reactHooks.configs.recommended.rules,
      'react-refresh/only-export-components': ['warn', { allowConstantExport: true }],
      '@typescript-eslint/consistent-type-imports': 'error',
      // tauri-plugin-dialog replaces these with async functions in the real window: a promise is
      // always truthy, so a `confirm` guard lets everything through.
      'no-restricted-properties': [
        'error',
        ...['confirm', 'alert', 'prompt'].map((property) => ({
          object: 'window',
          property,
          message: 'Use askUser from src/stores/confirm.ts',
        })),
      ],
      'no-restricted-globals': ['error', 'confirm', 'alert', 'prompt'],
      // What the user reads comes from src/i18n, in both languages.
      'no-restricted-syntax': [
        'error',
        ...['Literal[value=/[çğıöşüÇĞİÖŞÜ]/]', 'TemplateElement[value.raw=/[çğıöşüÇĞİÖŞÜ]/]', 'JSXText[value=/[çğıöşüÇĞİÖŞÜ]/]'].map(
          (selector) => ({ selector, message: 'Use t() and add the sentence to src/i18n/tr.ts and en.ts' }),
        ),
      ],
      'no-restricted-imports': [
        'error',
        {
          paths: [
            { name: '@tauri-apps/api/core', message: 'Use src/lib/ipc.ts' },
            { name: '@tauri-apps/api/event', message: 'Use src/lib/events.ts' },
          ],
        },
      ],
    },
  },
  {
    files: ['src/lib/ipc.ts', 'src/lib/events.ts', 'src/**/*.test.ts', 'src/**/*.test.tsx'],
    rules: { 'no-restricted-imports': 'off' },
  },
  {
    files: ['src/i18n/**', 'src/test/**', 'src/**/*.test.{ts,tsx}', 'src/**/*.fixtures.{ts,tsx}'],
    rules: { 'no-restricted-syntax': 'off' },
  },
  // `*.fixtures.*` are the test-support modules two or more sibling test files share. They
  // never reach the browser bundle, so Fast Refresh's one-component-per-file rule does not
  // apply to them (CLAUDE.md §4.1 splits long test files; the shared fixtures go here).
  {
    files: ['src/**/*.fixtures.ts', 'src/**/*.fixtures.tsx'],
    rules: { 'no-restricted-imports': 'off', 'react-refresh/only-export-components': 'off' },
  },
);
