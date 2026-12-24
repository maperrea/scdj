<script lang="ts">
  // The tag filter: Any/All, a "Clear" button, and an indented, checkable row per tag (a parent includes the tags below it). Opens under the
  // Tags column header. The filter itself lives in the tag store; it stays open while tags are toggled.
  import { plural } from './format';
  import type { PopoverPoint } from './popover';
  import Popover from './Popover.svelte';
  import { chipStyle, tags } from './tags.svelte';

  interface Props {
    anchor: PopoverPoint;
    onclose: () => void;
  }

  let { anchor, onclose }: Props = $props();

  let selected = $derived(new Set(tags.filter.tagIds));
</script>

<Popover label="Filter by tags" {anchor} width={260} toggle="tag-filter" style="padding: 6px" {onclose}>
  <div class="bar">
    <div class="mode" role="group" aria-label="Match">
      <button class:on={!tags.filter.matchAll} onclick={() => tags.setFilterMatchAll(false)}>Any</button>
      <button class:on={tags.filter.matchAll} onclick={() => tags.setFilterMatchAll(true)}>All</button>
    </div>
    <button
      class="btn soft clear"
      disabled={tags.filter.tagIds.length === 0}
      onclick={() => tags.clearFilter()}
    >
      Clear
    </button>
  </div>
  <div class="list">
    {#each tags.preorder as tag (tag.id)}
      {@const depth = tags.ancestry(tag.id).length - 1}
      {@const below = tags.subtree(tag.id).size - 1}
      <label class="item" style="{chipStyle(tags.colorOf(tag.id))}; padding-left: {6 + depth * 14}px">
        <input type="checkbox" checked={selected.has(tag.id)} onchange={() => tags.toggleFilterTag(tag.id)} />
        <span class="dot"></span>
        <span class="name">{tag.name}</span>
        {#if below > 0}
          <span class="sub" title="Includes the tracks of the tags below it"
            >incl. {plural(below, 'sub-tag')}</span
          >
        {/if}
      </label>
    {:else}
      <p class="empty">No tags yet</p>
    {/each}
  </div>
</Popover>

<style>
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
  .mode button {
    flex: 1;
    padding: 5px 0;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    cursor: pointer;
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
  .mode button:hover:not(.on) {
    background: var(--bg-hover);
  }
  .clear {
    padding: 5px 12px;
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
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
  .sub {
    flex: none;
    font-size: 11px;
    color: var(--text-faint);
  }
  .empty {
    margin: 0;
    padding: 8px 6px;
    color: var(--text-dim);
  }
</style>
