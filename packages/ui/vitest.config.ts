import { compileModule } from 'svelte/compiler';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  // The stores need Svelte's browser runtime: its server build ignores `$effect`.
  resolve: { conditions: ['browser'] },
  test: { server: { deps: { inline: ['svelte'] } } },
  plugins: [
    {
      name: 'svelte-modules',
      enforce: 'post',
      transform: (code, id) =>
        /\.svelte\.(test\.)?ts$/.test(id)
          ? compileModule(code, { filename: id, generate: 'client' }).js
          : undefined,
    },
  ],
});
