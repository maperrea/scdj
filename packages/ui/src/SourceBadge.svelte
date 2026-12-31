<script lang="ts">
  // Says on the artwork of a search result where it comes from.
  import type { Source } from '@scdj/types';

  let { source }: { source: Source } = $props();
</script>

<span class="source" title={source === 'youTube' ? 'YouTube' : 'SoundCloud'}
  >{source === 'youTube' ? 'YT' : 'SC'}</span
>

<style>
  .source {
    position: absolute;
    right: 0;
    bottom: 0;
    padding: 0 3px;
    border-radius: 4px 0 0 0;
    background: var(--bg-elev);
    color: var(--text-dim);
    font-size: 9px;
    font-weight: 600;
    line-height: 12px;
  }
</style>
