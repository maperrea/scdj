<script lang="ts">
  // The column picker: a checkbox per column, move buttons for the selected one, and "Reset columns". Opens at a point
  // (the columns button, or where the header was right-clicked).
  import type { PopoverPoint } from './popover';
  import Popover from './Popover.svelte';
  import { COLUMN_BY_ID, type ColumnId } from './trackColumns';
  import { trackTable } from './trackTable.svelte';

  interface Props {
    anchor: PopoverPoint;
    /** Columns that show in this view whatever is chosen. */
    forced?: readonly ColumnId[];
    onclose: () => void;
  }

  let { anchor, forced = [], onclose }: Props = $props();

  /** The columns listed, in the table's order (the posted date only where the view shows it). */
  let listed = $derived(trackTable.orderedIds.filter((id) => id !== 'posted' || forced.includes(id)));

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

  function onWindowKeydown(e: KeyboardEvent) {
    // Alt+Up / Alt+Down move the selected row; the app's shortcuts don't get them.
    if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      e.stopPropagation();
      moveSelected(e.key === 'ArrowUp' ? -1 : 1);
    }
  }
</script>

<svelte:window onkeydowncapture={onWindowKeydown} />

<Popover label="Columns" {anchor} width={220} toggle="columns" style="padding: 6px" {onclose}>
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
    <button class="btn soft" disabled={!canLeft} onclick={() => moveSelected(-1)}>Move left</button>
    <button class="btn soft" disabled={!canRight} onclick={() => moveSelected(1)}>Move right</button>
  </div>
  <button class="btn soft reset" onclick={() => trackTable.resetColumns()}>Reset columns</button>
</Popover>

<style>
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
  }
  .reset {
    margin-top: 6px;
  }
</style>
