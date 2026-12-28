import svelte from 'eslint-plugin-svelte'
import ts from 'typescript-eslint'
export default ts.config(
  ...ts.configs.recommended,
  ...svelte.configs.recommended,
  { files: ['**/*.svelte', '**/*.svelte.ts'], languageOptions: { parserOptions: { parser: ts.parser } } },
  {
    rules: {
      'svelte/no-at-html-tags': 'error',
      'no-eval': 'error',
      'no-console': 'error',
      // Links go through our own router, not SvelteKit's.
      'svelte/no-navigation-without-resolve': 'off',
      // Maps and Sets here are replaced, never mutated in place.
      'svelte/prefer-svelte-reactivity': 'off',
    },
  },
)
