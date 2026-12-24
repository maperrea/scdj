<script lang="ts">
  // Says when a track can't be played in full.
  import type { Playability } from '@scdj/types';

  let { playability }: { playability: Playability } = $props();
</script>

{#if playability === 'preview'}
  <span class="badge warn" title="Only a 30-second preview is available">Preview</span>
{:else if playability === 'blocked'}
  <span class="badge" title="Not playable (e.g. not available in your country)">Blocked</span>
{:else if playability === 'drm'}
  <span class="badge danger" title="SoundCloud only offers this track DRM-protected, which ScDJ can't play"
    >DRM</span
  >
{/if}
