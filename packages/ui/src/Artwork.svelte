<script lang="ts">
  // A SoundCloud image that fills its box.
  import { artwork } from './format';

  /** `size`: SoundCloud's name of the size; `lazy`: loads when it scrolls into view. */
  let { url, size, lazy = false }: { url: string; size?: string; lazy?: boolean } = $props();

  const show = (visible: boolean) => (e: Event) => {
    (e.currentTarget as HTMLElement).style.visibility = visible ? '' : 'hidden';
  };
</script>

<!-- Hidden when it can't load (e.g. offline), instead of a broken-image icon; shown again when a reused element loads another image. -->
<img
  src={artwork(url, size)}
  alt=""
  loading={lazy ? 'lazy' : undefined}
  draggable="false"
  onerror={show(false)}
  onload={show(true)}
/>

<style>
  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
</style>
