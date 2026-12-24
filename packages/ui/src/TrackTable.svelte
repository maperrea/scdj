<script lang="ts">
  import type { PlaybackStatus, TrackFieldDto, TrackRow, TrackSortDto } from '@scdj/types';
  import type { Snippet } from 'svelte';
  import ColumnPicker from './ColumnPicker.svelte';
  import TrackPlaceholderRow from './TrackPlaceholderRow.svelte';
  import TrackRowItem from './TrackRow.svelte';
  import TrackTableHeader from './TrackTableHeader.svelte';
  import VirtualList from './VirtualList.svelte';
  import type { PopoverPoint } from './popover';
  import { selectRow } from './selection';
  import { COLUMN_GAP, EDIT_CELLS, parseEdit, type ColumnId } from './trackColumns';
  import { trackTable } from './trackTable.svelte';
  import { notify } from './toasts.svelte';
  import type { DownloadState, EditCell, EditTarget } from './types';

  interface Props {
    /** `null` entries are rows that haven't loaded yet (paged lists); shown as placeholders. */
    tracks: (TrackRow | null)[];
    /** Scrolls back to the top whenever this changes. */
    resetKey?: unknown;
    /** Called with the rows currently rendered, so paged lists can load them. */
    onrange?: (start: number, end: number) => void;
    /** Columns that show in this view whatever the user chose (e.g. the Likes view's date). */
    forcedColumns?: readonly ColumnId[];
    /** The focused row (detail panel, Enter, arrow keys). */
    selectedId?: number | null;
    /** All selected rows, the focused one included. */
    selectedIds?: ReadonlySet<number>;
    /** Where a Shift-click range starts. */
    anchorId?: number | null;
    currentId?: number | null;
    status?: PlaybackStatus;
    canDownload?: boolean;
    downloadFor?: (trackId: number) => DownloadState | undefined;
    /** The cell being edited, if any (the app starts it with a key too). */
    editing?: EditTarget | null;
    onplay: (track: TrackRow) => void;
    ondownload?: (track: TrackRow) => void;
    onopen?: (url: string) => void;
    /** Feed rows: puts a track that's only in the feed into the library. */
    onadd?: (track: TrackRow) => void;
    /** Feed rows: marks a track seen, or new again. */
    onseen?: (track: TrackRow, seen: boolean) => void;
    /** A header was clicked: the new sort order (`null`: the view's own order). */
    onsort?: (sort: TrackSortDto | null) => void;
    /** A cell was edited: the track and its new value (`null` clears it). */
    onedit?: (track: TrackRow, field: TrackFieldDto) => void;
    /** A press on a row (the start of a possible drag). */
    onrowpress?: (track: TrackRow, e: PointerEvent) => void;
    /** A right click (or the menu key) on a row. */
    onrowmenu?: (track: TrackRow, e: MouseEvent) => void;
    /** Shown after the last row, e.g. a "Show more" button. */
    footer?: Snippet;
  }

  let scrollbarWidth = $state(0);

  let {
    tracks,
    resetKey,
    onrange,
    forcedColumns = [],
    selectedId = $bindable(null),
    selectedIds = $bindable(new Set<number>()),
    anchorId = $bindable(null),
    currentId = null,
    status = 'idle',
    canDownload = false,
    downloadFor,
    editing = $bindable(null),
    onplay,
    ondownload,
    onopen,
    onadd,
    onseen,
    onsort,
    onedit,
    onrowpress,
    onrowmenu,
    footer,
  }: Props = $props();

  let selectedIndex = $derived(tracks.findIndex((t) => t?.id === selectedId));
  /** The feed lists when each track was posted. */
  let feed = $derived(!!onseen);
  /** The columns that show here whatever the user chose. */
  let forced = $derived<readonly ColumnId[]>(feed ? [...forcedColumns, 'posted'] : forcedColumns);
  let columns = $derived(trackTable.visible(forced));
  let picker = $state<PopoverPoint | null>(null);

  let actionsWidth = $derived(feed ? 152 : 104);
  let template = $derived(
    [
      '44px',
      '44px',
      ...columns.map((c) => (c.id === 'title' ? 'minmax(200px, 1fr)' : `${trackTable.width(c)}px`)),
      `${actionsWidth}px`,
    ].join(' '),
  );
  /** Narrower than this and the table scrolls sideways instead of squeezing the columns. */
  let minWidth = $derived(
    32 +
      scrollbarWidth +
      44 +
      44 +
      columns.reduce((sum, c) => sum + trackTable.width(c), 0) +
      actionsWidth +
      COLUMN_GAP * (columns.length + 2),
  );

  /** Plain click selects the row; Ctrl/Cmd toggles it; Shift extends from the anchor. */
  function select(track: TrackRow, e: MouseEvent) {
    const next = selectRow(tracks, { selectedId, selectedIds, anchorId }, track.id, e);
    selectedIds = next.selectedIds;
    selectedId = next.selectedId;
    anchorId = next.anchorId;
  }

  // ---- Editing ----

  /** The cells Tab goes through: those of the shown columns, left to right. */
  let editCells = $derived(columns.flatMap((c) => EDIT_CELLS[c.id] ?? []));
  /**
   * Clicking a cell of the row that is the only one selected starts editing it right away.
   * If the click turns into a double click, the editor closes and the track plays (`CellEditor`).
   */
  function cellClick(track: TrackRow, cell: EditCell, e: MouseEvent) {
    if (e.ctrlKey || e.metaKey || e.shiftKey || e.detail > 1 || !onedit) return;
    if (track.unavailable || track.id !== selectedId || selectedIds.size !== 1) return;
    editing = { id: track.id, cell };
  }

  function commitEdit(track: TrackRow, cell: EditCell, text: string) {
    const change = parseEdit(track, cell, text);
    if (!change) return;
    if ('error' in change) notify('error', change.error, [], 'edit');
    else onedit?.(track, change.field);
  }

  function moveEdit(track: TrackRow, cell: EditCell, delta: 1 | -1) {
    const next = editCells[editCells.indexOf(cell) + delta];
    if (next) editing = { id: track.id, cell: next };
  }

  // Another list (or order) shown: nothing is being edited.
  $effect(() => {
    void resetKey;
    editing = null;
  });
</script>

<div class="table" role="grid" aria-rowcount={tracks.length}>
  <div class="inner" style:min-width="{minWidth}px">
    <TrackTableHeader {columns} {template} {scrollbarWidth} bind:picker {onsort} />

    <div class="body" data-reorder-list>
      <VirtualList
        bind:scrollbarWidth
        items={tracks}
        rowHeight={44}
        key={(t, index) => t?.id ?? `placeholder-${index}`}
        revealIndex={selectedIndex >= 0 ? selectedIndex : null}
        revealId={selectedId}
        {resetKey}
        {onrange}
        {footer}
        footerHeight={64}
      >
        {#snippet row(item: TrackRow | null, index: number)}
          {#if item === null}
            <TrackPlaceholderRow {index} {columns} {template} />
          {:else}
            <TrackRowItem
              track={item}
              {index}
              {columns}
              {template}
              selected={item.id === selectedId || selectedIds.has(item.id)}
              focused={selectedIds.size > 1 && item.id === selectedId}
              playing={item.id === currentId}
              {status}
              download={downloadFor?.(item.id)}
              {canDownload}
              editing={editing?.id === item.id ? editing : null}
              onselect={select}
              {onplay}
              {ondownload}
              {onopen}
              {onadd}
              {onseen}
              {onedit}
              oncellclick={cellClick}
              oncommit={commitEdit}
              onclose={() => (editing = null)}
              onmove={moveEdit}
              onpress={onrowpress}
              oncontextmenu={onrowmenu}
            />
          {/if}
        {/snippet}
      </VirtualList>
    </div>
  </div>
</div>

{#if picker}
  <ColumnPicker anchor={picker} {forced} onclose={() => (picker = null)} />
{/if}

<style>
  .table {
    height: 100%;
    min-height: 0;
    /* Narrow windows scroll sideways (the header and rows together). */
    overflow-x: auto;
    overflow-y: hidden;
  }
  .inner {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  .body {
    flex: 1;
    min-height: 0;
  }
</style>
