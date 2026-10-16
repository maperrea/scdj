<script lang="ts" module>
  /** Its width in px (the columns button opens it right-aligned). */
  export const PICKER_WIDTH = 220;
</script>

<script lang="ts">
  // The column picker: a checkbox per column, move buttons for the selected one, and "Reset columns". Opens at a point
  // (the columns button, or where the header was right-clicked).
  import { COLUMN_BY_ID, type ColumnId } from './trackColumns';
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

  const WIDTH = PICKER_WIDTH;
  const HEIGHT = 14 * 28 + 110;
  /** The columns listed, in the table's order (the posted date only where the view shows it). */
  let listed = $derived(trackTable.orderedIds.filter((id) => id !== 'posted' || forced.includes(id)));
  let left = $derived(Math.max(4, Math.min(x, window.innerWidth - WIDTH - 4)));
  let top = $derived(Math.max(4, Math.min(y, window.innerHeight - HEIGHT - 4)));

  /** The row the move buttons act on. */
  let selected = $state<ColumnId | null>(null);
  let index = $derived(selected === null ? -1 : listed.indexOf(selected));
  let canLeft = $derived(index > 0);
  let canRight = $derived(index >= 0 && index < listed.length - 1);

  function moveSelected(delta: -1 | 1) {
    if (selected === null || index < 0) return;
    if (delta < 0 && canLeft) trackTable.move(selected, listed[index - 1] ?? null, listed);
    if (delta > 0 && canRight) trackTable.move(selected, listed[index + 2] ?? null, listed);
  }

  function onWindowPointerDown(e: PointerEvent) {
    if (!popover?.contains(e.target as Node)) onclose();
  }

  function onWindowKeydown(e: KeyboardEvent) {
    // Alt+Up / Alt+Down move the selected row; the app's shortcuts don't get them.
    if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      e.stopPropagation();
      moveSelected(e.key === 'ArrowUp' ? -1 : 1);
      return;
    }
    if (e.key === 'Escape') {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydowncapture={onWindowKeydown} />

<div
  class="picker"
  role="dialog"
  aria-label="Columns"
  bind:this={popover}
  style:left="{left}px"
  style:top="{top}px"
>
  <div class="list" role="listbox" aria-label="Column order">
    {#each listed as id (id)}
      {@const column = COLUMN_BY_ID.get(id)!}
      {@const locked = id === 'title' || forced.includes(id)}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div
        class="item"
        class:locked
        class:selected={selected === id}
        role="option"
        tabindex="-1"
        aria-selected={selected === id}
        onclick={() => (selected = id)}
      >
        <input
          type="checkbox"
          aria-label="Show {column.label}"
          title={locked ? 'Always shown in this view' : undefined}
          checked={locked || trackTable.isVisible(id)}
          disabled={locked}
          onchange={(e) => trackTable.setVisible(id, e.currentTarget.checked)}
        />
        <span class="name">{column.label}</span>
      </div>
    {/each}
  </div>
  <div class="moves">
    <button disabled={!canLeft} onclick={() => moveSelected(-1)}>Move left</button>
    <button disabled={!canRight} onclick={() => moveSelected(1)}>Move right</button>
  </div>
  <button class="reset" onclick={() => trackTable.resetColumns()}>Reset columns</button>
</div>

<style>
  .picker {
    position: fixed;
    z-index: 50;
    width: 220px;
    padding: 6px;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 2px 6px;
    border-radius: 4px;
    text-transform: none;
    letter-spacing: normal;
    font-size: 13px;
    color: var(--text);
  }
  .name {
    flex: 1;
    padding: 2px 0;
    cursor: pointer;
  }
  .item:hover {
    background: var(--bg-hover);
  }
  .item.locked {
    color: var(--text-dim);
  }
  .item.selected,
  .item.selected:hover {
    background: var(--accent-soft);
  }
  .moves {
    display: flex;
    gap: 6px;
    margin-top: 6px;
  }
  .moves button {
    flex: 1;
    padding: 5px 0;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    cursor: pointer;
  }
  .moves button:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .moves button:disabled {
    opacity: 0.4;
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
