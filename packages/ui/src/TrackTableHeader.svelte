<script lang="ts">
  import { PICKER_WIDTH } from './ColumnPicker.svelte';
  import Icon from './Icon.svelte';
  import { TAG_FILTER_WIDTH } from './TagFilterPopover.svelte';
  import { tags } from './tags.svelte';
  import { COLUMN_GAP, TITLE_SORTS, nextSort, type ColumnDef, type ColumnId } from './trackColumns';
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
    picker: { x: number; y: number } | null;
    /** A header was clicked: the new sort order (`null`: the view's own order). */
    onsort?: (sort: TrackSortDto | null) => void;
  }

  let { columns, template, scrollbarWidth, picker = $bindable(), onsort }: Props = $props();

  // ---- Sorting ----

  let sort = $derived(trackTable.sort);
  function ariaSort(...columns: (string | undefined)[]): 'ascending' | 'descending' | 'none' {
    if (!sort || !columns.includes(sort.column)) return 'none';
    return sort.descending ? 'descending' : 'ascending';
  }
  function clickSort(column: TrackSortDto['column']) {
    onsort?.(nextSort(sort, column));
  }

  // ---- The tag filter ----

  let filterCount = $derived(tags.filter.tagIds.length);
  /** The popover closes on a press outside it, before the click that would toggle it. */
  let filterWasOpen = false;
  function clickTags(e: MouseEvent & { currentTarget: HTMLElement }) {
    // A keyboard click has no press before it: toggle by the popover's state.
    const wasOpen = e.detail === 0 ? tags.filterPopover !== null : filterWasOpen;
    filterWasOpen = false;
    if (wasOpen) {
      tags.filterPopover = null;
      return;
    }
    const rect = e.currentTarget.getBoundingClientRect();
    tags.filterPopover = {
      x: Math.min(rect.left, window.innerWidth - TAG_FILTER_WIDTH - 4),
      y: rect.bottom + 4,
    };
  }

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

  /** Pointer travel (px) before a press on a header turns into a column drag. */
  const DRAG_THRESHOLD = 5;
  let header: HTMLDivElement | undefined = $state();
  let reorder: {
    column: ColumnDef;
    startX: number;
    el: HTMLElement;
    pointerId: number;
    /** Started moving: from here the press no longer sorts. */
    active: boolean;
    cancelled: boolean;
    /** The column it would go before (`null`: the end). */
    before: ColumnId | null;
  } | null = null;
  /** Dragged column and the drop indicator's x in the header (state, for the display). */
  let dragging = $state<ColumnId | null>(null);
  let indicatorX = $state(0);
  /** The click that ends a drag must not sort. */
  let suppressClick = false;

  function headDown(e: PointerEvent, column: ColumnDef) {
    if (e.button !== 0) return;
    endReorder();
    reorder = {
      column,
      startX: e.clientX,
      el: e.currentTarget as HTMLElement,
      pointerId: e.pointerId,
      active: false,
      cancelled: false,
      before: null,
    };
    // However the press ends (even outside the header), the state is cleared.
    window.addEventListener('pointerup', finishReorder, true);
    window.addEventListener('pointercancel', finishReorder, true);
  }
  function endReorder() {
    window.removeEventListener('pointerup', finishReorder, true);
    window.removeEventListener('pointercancel', finishReorder, true);
    reorder = null;
    dragging = null;
  }
  function headMove(e: PointerEvent) {
    if (!reorder || !header) return;
    // The button was released somewhere we didn't hear about: no drag.
    if (!(e.buttons & 1)) {
      endReorder();
      return;
    }
    if (!reorder.active) {
      if (Math.abs(e.clientX - reorder.startX) < DRAG_THRESHOLD) return;
      reorder.active = true;
      reorder.el.setPointerCapture(e.pointerId);
      dragging = reorder.column.id;
    }
    if (reorder.cancelled) return;
    const cells = [...header.querySelectorAll<HTMLElement>('[data-col]')];
    const headerLeft = header.getBoundingClientRect().left;
    const next = cells.find((c) => {
      const r = c.getBoundingClientRect();
      return e.clientX < r.left + r.width / 2;
    });
    reorder.before = (next?.dataset.col as ColumnId | undefined) ?? null;
    const edge = next ?? cells[cells.length - 1];
    if (!edge) return;
    const rect = edge.getBoundingClientRect();
    indicatorX = (next ? rect.left : rect.right) - headerLeft - COLUMN_GAP / 2;
  }
  /** The press ended: drops the column on a primary-button release, anything else cancels. */
  function finishReorder(e: PointerEvent) {
    const state = reorder;
    endReorder();
    if (!state?.active) return;
    // The click that follows this press must not sort.
    suppressClick = true;
    setTimeout(() => (suppressClick = false), 0);
    state.el.releasePointerCapture?.(state.pointerId);
    if (e.type !== 'pointerup' || e.button !== 0 || state.cancelled) return;
    const shown = columns.map((c) => c.id);
    if (!isNoopMove(shown, state.column.id, state.before))
      trackTable.move(state.column.id, state.before, shown);
  }
  function headLostCapture() {
    if (reorder?.active) {
      reorder.cancelled = true;
      dragging = null;
    }
  }
  function headClick(e: MouseEvent) {
    if (!suppressClick) return;
    e.stopPropagation();
    e.preventDefault();
  }
  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !reorder?.active || reorder.cancelled) return;
    e.stopPropagation();
    reorder.cancelled = true;
    dragging = null;
  }
</script>

<svelte:window onkeydowncapture={onWindowKeydown} />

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
      onpointermove={headMove}
      onlostpointercapture={headLostCapture}
      onclickcapture={headClick}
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
          onpointerdown={() => (filterWasOpen = tags.filterPopover !== null)}
          onclick={clickTags}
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
      class="icon"
      class:on={picker !== null}
      title="Choose columns"
      aria-label="Choose columns"
      aria-haspopup="true"
      aria-expanded={picker !== null}
      onpointerdown={(e) => e.stopPropagation()}
      onclick={(e) => {
        if (picker) picker = null;
        else {
          const rect = e.currentTarget.getBoundingClientRect();
          picker = { x: rect.right - PICKER_WIDTH, y: rect.bottom + 4 };
        }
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
  .actions-head .icon.on {
    color: var(--accent);
  }
  .icon {
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    display: flex;
    padding: 4px;
    border-radius: 4px;
  }
  .icon:hover {
    color: var(--accent);
    background: var(--accent-soft);
  }
</style>
