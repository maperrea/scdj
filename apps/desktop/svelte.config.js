import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';

/** @type {import('@sveltejs/kit').Config} */
const config = {
  preprocess: vitePreprocess(),
  kit: {
    // Static single-page app, as Tauri recommends: no SSR, one fallback page.
    adapter: adapter({ fallback: 'index.html' }),
  },
};

export default config;
