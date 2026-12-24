import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [svelte()],
  // The stores run on Svelte's browser runtime (its server build ignores `$effect`).
  resolve: { conditions: ['browser'] },
});
