<script lang="ts">
  // The column picker: a checkbox per optional column and "Reset columns". Opens at a point
  // (the columns button, or where the header was right-clicked).
  import { COLUMNS, type ColumnId } from './trackColumns';
  import { trackTable } from './trackTable.svelte';

  interface Props {
    /** Where it opens (window coordinates). */
    x: number;
    y: number;
    /** Columns that show in this view whatever is chosen. */
    forced?: readonly ColumnId[];
    onclose: () => void;
  }

  let { x, y, forced = [], onclose }: Props = $props();
  let popover: HTMLDivElement | undefined = $state();

  const WIDTH = 190;
  const HEIGHT = 12 * 28 + 70;
  let left = $derived(Math.max(4, Math.min(x, window.innerWidth - WIDTH - 4)));
  let top = $derived(Math.max(4, Math.min(y, window.innerHeight - HEIGHT - 4)));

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
  class="picker"
  role="menu"
  aria-label="Columns"
  bind:this={popover}
  style:left="{left}px"
  style:top="{top}px"
>
  {#each COLUMNS as column (column.id)}
    {@const locked = forced.includes(column.id)}
    <label class="item" class:locked title={locked ? 'Always shown in this view' : undefined}>
      <input
        type="checkbox"
        checked={locked || trackTable.isVisible(column.id)}
        disabled={locked}
        onchange={(e) => trackTable.setVisible(column.id, e.currentTarget.checked)}
      />
      {column.label}
    </label>
  {/each}
  <button class="reset" onclick={() => trackTable.resetColumns()}>Reset columns</button>
</div>

<style>
  .picker {
    position: fixed;
    z-index: 50;
    width: 190px;
    padding: 6px;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 6px;
    border-radius: 4px;
    cursor: pointer;
    text-transform: none;
    letter-spacing: normal;
    font-size: 13px;
    color: var(--text);
  }
  .item:hover {
    background: var(--bg-hover);
  }
  .item.locked {
    color: var(--text-dim);
    cursor: default;
  }
  .reset {
    width: 100%;
    margin-top: 6px;
    padding: 5px 0;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    cursor: pointer;
  }
  .reset:hover {
    background: var(--bg-hover);
  }
</style>
