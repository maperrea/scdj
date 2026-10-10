<script lang="ts" generics="T">
  // Renders only the visible rows of a long list (libraries can have 50k+ tracks).
  import type { Snippet } from 'svelte';

  interface Props {
    items: T[];
    rowHeight: number;
    key: (item: T) => string | number;
    row: Snippet<[T, number]>;
    /** Scrolls this row into view whenever it changes. */
    revealIndex?: number | null;
  }

  let { items, rowHeight, key, row, revealIndex = null }: Props = $props();

  const overscan = 10;
  let viewport: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let height = $state(0);

  let start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - overscan));
  let end = $derived(Math.min(items.length, Math.ceil((scrollTop + height) / rowHeight) + overscan));
  let visible = $derived(items.slice(start, end));

  $effect(() => {
    if (revealIndex == null || !viewport) return;
    const top = revealIndex * rowHeight;
    if (top < viewport.scrollTop) viewport.scrollTop = top;
    else if (top + rowHeight > viewport.scrollTop + viewport.clientHeight)
      viewport.scrollTop = top + rowHeight - viewport.clientHeight;
  });

  // Back to the top when a different list is shown.
  $effect(() => {
    void items;
    if (viewport) viewport.scrollTop = 0;
  });
</script>

<div
  class="viewport"
  bind:this={viewport}
  bind:clientHeight={height}
  onscroll={() => (scrollTop = viewport?.scrollTop ?? 0)}
>
  <div class="spacer" style:height="{items.length * rowHeight}px">
    {#each visible as item, i (key(item))}
      <div class="slot" style:top="{(start + i) * rowHeight}px" style:height="{rowHeight}px">
        {@render row(item, start + i)}
      </div>
    {/each}
  </div>
</div>

<style>
  .viewport {
    height: 100%;
    overflow-y: auto;
    overflow-x: hidden;
  }
  .spacer {
    position: relative;
  }
  .slot {
    position: absolute;
    left: 0;
    right: 0;
  }
</style>
