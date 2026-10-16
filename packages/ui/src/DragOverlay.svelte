<script lang="ts">
  // What a drag shows: a label next to the pointer and the drop line of a reorder.
  import type { Drag } from './app/drag.svelte';

  let { drag }: { drag: Drag } = $props();
</script>

{#if drag.payload}
  {#if drag.line}
    <div
      class="line"
      style:left="{drag.line.left}px"
      style:top="{drag.line.top}px"
      style:width="{drag.line.width}px"
    ></div>
  {/if}
  <div class="ghost" class:ok={!!drag.target} style:left="{drag.x + 14}px" style:top="{drag.y + 14}px">
    {drag.label}
  </div>
{/if}

<style>
  .ghost {
    position: fixed;
    z-index: 1100;
    max-width: 260px;
    padding: 3px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elev-2);
    color: var(--text-dim);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none;
    opacity: 0.95;
  }
  .ghost.ok {
    border-color: var(--accent);
    color: var(--text);
  }
  .line {
    position: fixed;
    z-index: 1090;
    height: 2px;
    margin-top: -1px;
    border-radius: 1px;
    background: var(--accent);
    pointer-events: none;
  }
</style>
