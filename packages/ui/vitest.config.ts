import { compileModule } from 'svelte/compiler';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  // The stores need Svelte's browser runtime: in its server build `$effect`, `untrack` and `flushSync` do nothing.
  ssr: { resolve: { conditions: ['browser'] } },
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
