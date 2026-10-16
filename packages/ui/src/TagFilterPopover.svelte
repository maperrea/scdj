<script lang="ts" module>
  /** Its width in px. */
  export const TAG_FILTER_WIDTH = 260;
</script>

<script lang="ts">
  // The tag filter: Any/All, a "Clear" button, and a checkable row per tag, grouped by category. Opens under the
  // Tags column header. The filter itself lives in the tag store; it stays open while tags are toggled.
  import { chipStyle, tags } from './tags.svelte';

  interface Props {
    /** Where it opens (window coordinates). */
    x: number;
    y: number;
    onclose: () => void;
  }

  let { x, y, onclose }: Props = $props();
  let popover: HTMLDivElement | undefined = $state();

  const WIDTH = TAG_FILTER_WIDTH;
  let left = $derived(Math.max(4, Math.min(x, window.innerWidth - WIDTH - 4)));
  let top = $derived(Math.max(4, Math.min(y, window.innerHeight - 120)));
  /** Scrolls instead of running off the window. */
  let maxHeight = $derived(window.innerHeight - top - 8);
  let selected = $derived(new Set(tags.filter.tagIds));

  function onWindowPointerDown(e: PointerEvent) {
    if (!popover?.contains(e.target as Node)) onclose();
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydowncapture={onWindowKeydown} />

<div
  class="popover"
  role="dialog"
  aria-label="Filter by tags"
  bind:this={popover}
  style:left="{left}px"
  style:top="{top}px"
  style:max-height="{maxHeight}px"
>
  <div class="bar">
    <div class="mode" role="group" aria-label="Match">
      <button class:on={!tags.filter.matchAll} onclick={() => tags.setFilterMatchAll(false)}>Any</button>
      <button class:on={tags.filter.matchAll} onclick={() => tags.setFilterMatchAll(true)}>All</button>
    </div>
    <button class="clear" disabled={tags.filter.tagIds.length === 0} onclick={() => tags.clearFilter()}>
      Clear
    </button>
  </div>
  <div class="list">
    {#each tags.categories as category (category.id)}
      {#if category.tags.length > 0}
        <div class="category" style={chipStyle(category.color)}>
          <span class="dot"></span>{category.name}
        </div>
        {#each category.tags as tag (tag.id)}
          <label class="item" style={chipStyle(tag.color, category.color)}>
            <input
              type="checkbox"
              checked={selected.has(tag.id)}
              onchange={() => tags.toggleFilterTag(tag.id)}
            />
            <span class="dot"></span>
            <span class="name">{tag.name}</span>
          </label>
        {/each}
      {/if}
    {:else}
      <p class="empty">No tags yet</p>
    {/each}
  </div>
</div>

<style>
  .popover {
    position: fixed;
    z-index: 50;
    display: flex;
    flex-direction: column;
    width: 260px;
    padding: 6px;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    /* The header's uppercase style must not reach in. */
    text-transform: none;
    letter-spacing: normal;
    font-size: 13px;
    color: var(--text);
  }
  .bar {
    display: flex;
    gap: 6px;
    flex: none;
    margin-bottom: 6px;
  }
  .mode {
    display: flex;
    flex: 1;
  }
  .mode button,
  .clear {
    padding: 5px 0;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    cursor: pointer;
  }
  .mode button {
    flex: 1;
  }
  .mode button:first-child {
    border-radius: var(--radius) 0 0 var(--radius);
  }
  .mode button:last-child {
    border-radius: 0 var(--radius) var(--radius) 0;
    border-left: none;
  }
  .mode button.on {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .mode button:hover:not(.on),
  .clear:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .clear {
    padding: 5px 12px;
    border-radius: var(--radius);
  }
  .clear:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .category {
    --chip: var(--text-faint);
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 6px 2px;
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-dim);
  }
  .item {
    --chip: var(--text-faint);
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 6px;
    border-radius: 4px;
    cursor: pointer;
  }
  .item:hover {
    background: var(--bg-hover);
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--chip);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty {
    margin: 0;
    padding: 8px 6px;
    color: var(--text-dim);
  }
</style>
