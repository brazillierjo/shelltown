// ESLint for the web interface: JavaScript's recommended rules and typescript-eslint's type-checked ones.
import js from '@eslint/js';
import { defineConfig } from 'eslint/config';
import tseslint from 'typescript-eslint';

export default defineConfig(
  { ignores: ['dist/'] },
  {
    files: ['src/**/*.ts', 'vite.config.ts'],
    extends: [js.configs.recommended, tseslint.configs.recommendedTypeChecked],
    languageOptions: {
      parserOptions: {
        // vite.config.ts is outside tsconfig.json: it gets the settings of tsconfig.node.json, which covers it.
        projectService: { allowDefaultProject: ['vite.config.ts'], defaultProject: 'tsconfig.node.json' },
        tsconfigRootDir: import.meta.dirname,
      },
    },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
  },
  {
    // nyc.ts, the pixel engine imported untyped from the design mockup, and the code and white-box test that drive it handle `any`:
    // the plan, the world and its painters (the scene, the characters, the cat, the plates and labels, the bay window).
    files: ['src/pixel/{nyc,world,plan,scene,paint-agents,paint-cat,tags,bay-window}.ts', 'src/pixel/city/paint.ts', 'src/pixel/world.test.ts'],
    rules: {
      '@typescript-eslint/no-explicit-any': 'off',
      '@typescript-eslint/no-unsafe-argument': 'off',
      '@typescript-eslint/no-unsafe-assignment': 'off',
      '@typescript-eslint/no-unsafe-call': 'off',
      '@typescript-eslint/no-unsafe-member-access': 'off',
      '@typescript-eslint/no-unsafe-return': 'off',
    },
  },
  {
    // Test fakes implement async interfaces with async functions that have nothing to await.
    files: ['src/**/*.test.ts'],
    rules: { '@typescript-eslint/require-await': 'off' },
  },
);
