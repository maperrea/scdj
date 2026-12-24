<script lang="ts" generics="T">
  // Renders only the visible rows of a long list (libraries can have 50k+ tracks).
  import type { Snippet } from 'svelte';

  interface Props {
    items: T[];
    rowHeight: number;
    key: (item: T, index: number) => string | number;
    row: Snippet<[T, number]>;
    /** Scrolls this row into view whenever it changes. */
    revealIndex?: number | null;
    /** Which row `revealIndex` stands for: a row that only just loaded doesn't pull a scrolled list to it. */
    revealId?: string | number | null;
    /** Scrolls back to the top whenever this changes (e.g. another list is shown). */
    resetKey?: unknown;
    /** Called with the rows currently rendered (`start` inclusive, `end` exclusive). */
    onrange?: (start: number, end: number) => void;
    /** Shown after the last row (e.g. a "Show more" button); `footerHeight` tall. */
    footer?: Snippet;
    footerHeight?: number;
    /** Width of the vertical scrollbar in px (0 when none is shown), for aligning a header. */
    scrollbarWidth?: number;
  }

  let {
    items,
    rowHeight,
    key,
    row,
    revealIndex = null,
    revealId = null,
    resetKey,
    onrange,
    footer,
    footerHeight = 0,
    scrollbarWidth = $bindable(0),
  }: Props = $props();

  const overscan = 10;
  let viewport: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let height = $state(0);

  let start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - overscan));
  let end = $derived(Math.min(items.length, Math.ceil((scrollTop + height) / rowHeight) + overscan));
  /** The rows rendered, with their keys: an item listed twice needs two different ones. */
  let visible = $derived.by(() => {
    const seen = new Set<string | number>();
    return items.slice(start, end).map((item, i) => {
      const own = key(item, start + i);
      const unique = seen.has(own) ? `${own}@${start + i}` : own;
      seen.add(own);
      return { item, key: unique };
    });
  });

  let revealed: { id: unknown; index: number | null } = { id: undefined, index: null };
  $effect(() => {
    const justLoaded = revealed.id === revealId && revealed.index === null;
    revealed = { id: revealId, index: revealIndex };
    if (revealIndex == null || !viewport) return;
    if (justLoaded && viewport.scrollTop > 0) return;
    const top = revealIndex * rowHeight;
    if (top < viewport.scrollTop) viewport.scrollTop = top;
    else if (top + rowHeight > viewport.scrollTop + viewport.clientHeight)
      viewport.scrollTop = top + rowHeight - viewport.clientHeight;
  });

  // Back to the top when a different list is shown.
  $effect(() => {
    void resetKey;
    if (viewport) viewport.scrollTop = 0;
  });

  function measureScrollbar() {
    if (viewport) scrollbarWidth = viewport.offsetWidth - viewport.clientWidth;
  }

  // The scrollbar appears or disappears with the item count and with resizes.
  $effect(() => {
    if (!viewport) return;
    void items.length;
    void footerHeight;
    measureScrollbar();
    const observer = new ResizeObserver(measureScrollbar);
    observer.observe(viewport);
    return () => observer.disconnect();
  });

  $effect(() => {
    onrange?.(start, end);
  });
</script>

<div
  class="viewport"
  data-virtual-viewport
  bind:this={viewport}
  bind:clientHeight={height}
  onscroll={() => (scrollTop = viewport?.scrollTop ?? 0)}
>
  <div class="spacer" style:height="{items.length * rowHeight + (footer ? footerHeight : 0)}px">
    {#each visible as { item, key }, i (key)}
      <div class="slot" style:top="{(start + i) * rowHeight}px" style:height="{rowHeight}px">
        {@render row(item, start + i)}
      </div>
    {/each}
    {#if footer}
      <div class="slot" style:top="{items.length * rowHeight}px" style:height="{footerHeight}px">
        {@render footer()}
      </div>
    {/if}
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
