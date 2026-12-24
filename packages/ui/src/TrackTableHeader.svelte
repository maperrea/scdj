<script lang="ts">
  import Icon from './Icon.svelte';
  import { below, type PopoverPoint } from './popover';
  import { tags } from './tags.svelte';
  import { COLUMN_GAP, TITLE_SORTS, nextSort, type ColumnDef, type ColumnId } from './trackColumns';
  import { pressDrag } from './pointerDrag';
  import { isNoopMove } from './trackOrder';
  import { trackTable } from './trackTable.svelte';
  import { valueFilter } from './valueFilter.svelte';
  import type { ValueField } from './valueFilter';
  import type { TrackSortDto } from '@scdj/types';

  interface Props {
    /** The columns shown, in order. */
    columns: ColumnDef[];
    /** The `grid-template-columns` shared with the rows. */
    template: string;
    /** The list's scrollbar width, so the header lines up with the rows. */
    scrollbarWidth: number;
    /** Where the column picker is open (`null`: closed); the table renders it. */
    picker: PopoverPoint | null;
  }

  let { columns, template, scrollbarWidth, picker = $bindable() }: Props = $props();

  // ---- Sorting ----

  let sort = $derived(trackTable.sort);
  function ariaSort(...columns: (string | undefined)[]): 'ascending' | 'descending' | 'none' {
    if (!sort || !columns.includes(sort.column)) return 'none';
    return sort.descending ? 'descending' : 'ascending';
  }
  function clickSort(column: TrackSortDto['column']) {
    trackTable.setSort(nextSort(sort, column));
  }

  // ---- The tag filter ----

  let filterCount = $derived(tags.filter.tagIds.length);

  // ---- Resizing and the column picker ----

  let drag: { column: ColumnDef; startX: number; startWidth: number } | null = null;
  function gripDown(e: PointerEvent, column: ColumnDef) {
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    drag = { column, startX: e.clientX, startWidth: trackTable.width(column) };
  }
  function gripMove(e: PointerEvent) {
    if (drag) trackTable.setWidth(drag.column, drag.startWidth + e.clientX - drag.startX);
  }
  function gripUp() {
    if (!drag) return;
    drag = null;
    trackTable.commit();
  }

  // ---- Reordering ----

  let header: HTMLDivElement | undefined = $state();
  /** Dragged column and the drop indicator's x in the header. */
  let dragging = $state<ColumnId | null>(null);
  let indicatorX = $state(0);

  function headDown(press: PointerEvent, column: ColumnDef) {
    /** The column it would go before (`null`: the end). */
    let before: ColumnId | null = null;
    pressDrag(
      press,
      {
        onstart: () => (dragging = column.id),
        onmove: (e) => (before = aim(e.clientX)),
        ondrop: () => {
          const shown = columns.map((c) => c.id);
          if (!isNoopMove(shown, column.id, before)) trackTable.move(column.id, before, shown);
        },
        onend: () => (dragging = null),
      },
      'x',
    );
  }

  /** The column a drop at `x` goes before; puts the indicator there. */
  function aim(x: number): ColumnId | null {
    const cells = [...(header?.querySelectorAll<HTMLElement>('[data-col]') ?? [])];
    const next = cells.find((c) => {
      const r = c.getBoundingClientRect();
      return x < r.left + r.width / 2;
    });
    const edge = (next ?? cells[cells.length - 1])?.getBoundingClientRect();
    if (header && edge) {
      const left = header.getBoundingClientRect().left;
      indicatorX = (next ? edge.left : edge.right) - left - COLUMN_GAP / 2;
    }
    return (next?.dataset.col as ColumnId | undefined) ?? null;
  }
</script>

<div
  class="header"
  role="row"
  tabindex="-1"
  bind:this={header}
  style:--scrollbar="{scrollbarWidth}px"
  style:grid-template-columns={template}
  oncontextmenu={(e) => {
    e.preventDefault();
    picker = { x: e.clientX, y: e.clientY };
  }}
>
  <span class="num">#</span>
  <span></span>
  {#each columns as column (column.id)}
    <span
      class="hcell"
      class:right={column.right}
      class:dragging={dragging === column.id}
      role="columnheader"
      tabindex="-1"
      data-col={column.id}
      aria-sort={column.id === 'title' ? ariaSort('title', 'artist') : ariaSort(column.sort)}
      onpointerdown={(e) => headDown(e, column)}
    >
      {#if column.id === 'title'}
        {#each TITLE_SORTS as target, i (target.sort)}
          {#if i > 0}<span class="slash">/</span>{/if}
          <button
            class="sort"
            class:active={sort?.column === target.sort}
            onclick={() => clickSort(target.sort)}
          >
            {target.label}{#if sort?.column === target.sort}<span class="arrow" aria-hidden="true"
                >{sort.descending ? '▼' : '▲'}</span
              >{/if}
          </button>
        {/each}
      {:else if column.id === 'tags'}
        <button
          class="sort"
          class:filtered={filterCount > 0}
          title="Filter by tags"
          aria-haspopup="true"
          aria-expanded={tags.filterPopover !== null}
          data-toggles="tag-filter"
          onclick={(e) => (tags.filterPopover = tags.filterPopover ? null : below(e.currentTarget))}
        >
          {column.label}{#if filterCount > 0}<span class="count"> · {filterCount}</span>{/if}
        </button>
      {:else if column.sort}
        {@const target = column.sort}
        <button
          class="sort"
          class:active={sort?.column === target}
          class:filtered={valueFilter.fields.includes(column.id as ValueField)}
          onclick={() => clickSort(target)}
        >
          {column.label}{#if sort?.column === target}<span class="arrow" aria-hidden="true"
              >{sort.descending ? '▼' : '▲'}</span
            >{/if}
        </button>
      {:else}
        <span class="label">{column.label}</span>
      {/if}
      {#if !column.fixed}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <span
          class="grip"
          title="Drag to resize; double-click to reset"
          onpointerdown={(e) => gripDown(e, column)}
          onpointermove={gripMove}
          onpointerup={gripUp}
          onpointercancel={gripUp}
          ondblclick={() => trackTable.resetWidth(column.id)}
        ></span>
      {/if}
    </span>
  {/each}
  {#if dragging}<span class="drop" style:left="{indicatorX}px" aria-hidden="true"></span>{/if}
  <span class="actions-head">
    <button
      class="icon-btn accent"
      class:on={picker !== null}
      title="Choose columns"
      aria-label="Choose columns"
      aria-haspopup="true"
      aria-expanded={picker !== null}
      data-toggles="columns"
      onclick={(e) => {
        const { right, bottom } = e.currentTarget.getBoundingClientRect();
        picker = picker ? null : { right, y: bottom + 4 };
      }}
    >
      <Icon name="columns" size={15} />
    </button>
  </span>
</div>

<style>
  .header {
    position: relative;
    display: grid;
    align-items: center;
    gap: 10px;
    padding: 0 16px;
    height: 32px;
    flex: none;
    color: var(--text-faint);
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    border-bottom: 1px solid var(--border);
    /* The list's scrollbar narrows the rows; pad the header by the same width so columns line up. */
    padding-right: calc(16px + var(--scrollbar, 0px));
  }
  .num {
    color: var(--text-faint);
    text-align: center;
    font-variant-numeric: tabular-nums;
    display: flex;
    justify-content: center;
  }
  .hcell {
    position: relative;
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    white-space: nowrap;
  }
  .hcell.dragging {
    opacity: 0.45;
  }
  .drop {
    position: absolute;
    top: 4px;
    bottom: 4px;
    width: 2px;
    margin-left: -1px;
    border-radius: 1px;
    background: var(--accent);
    pointer-events: none;
  }
  .hcell.right {
    justify-content: flex-end;
  }
  .sort {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 0;
    background: none;
    border: none;
    cursor: pointer;
    color: inherit;
    font: inherit;
    text-transform: inherit;
    letter-spacing: inherit;
    white-space: nowrap;
  }
  .sort:hover,
  .sort.active {
    color: var(--text);
  }
  .sort.filtered {
    color: var(--accent);
  }
  .arrow {
    font-size: 8px;
    color: var(--accent);
  }
  .slash {
    color: var(--text-faint);
  }
  .grip {
    position: absolute;
    top: -8px;
    bottom: -8px;
    right: -7px;
    width: 10px;
    cursor: col-resize;
    touch-action: none;
  }
  .grip::after {
    content: '';
    position: absolute;
    top: 8px;
    bottom: 8px;
    left: 4px;
    width: 1px;
    background: var(--border);
  }
  .grip:hover::after {
    background: var(--accent);
    width: 2px;
  }
  .actions-head {
    display: flex;
    justify-content: flex-end;
    /* The columns button stays in view when the table scrolls sideways. */
    position: sticky;
    right: 0;
    background: var(--bg);
  }
  .icon-btn.on {
    color: var(--accent);
  }
</style>
