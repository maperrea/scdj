<script lang="ts">
  import type { PlaybackStatus, TrackFieldDto, TrackRow, TrackSortDto } from '@scdj/types';
  import CellEditor from './CellEditor.svelte';
  import ColorCell from './ColorCell.svelte';
  import ColumnPicker, { PICKER_WIDTH } from './ColumnPicker.svelte';
  import Icon from './Icon.svelte';
  import RatingCell from './RatingCell.svelte';
  import type { Snippet } from 'svelte';
  import VirtualList from './VirtualList.svelte';
  import { artwork, clock, day, localDay } from './format';
  import { rangeIds } from './selection';
  import { chipStyle, tags } from './tags.svelte';
  import {
    EDIT_CELLS,
    TITLE_SORTS,
    editValue,
    effectiveBpm,
    formatBpm,
    musicalName,
    nextSort,
    parseEdit,
    type ColumnDef,
    type ColumnId,
  } from './trackColumns';
  import { isNoopMove } from './trackOrder';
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
    downloads?: Record<number, DownloadState>;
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
    downloads = {},
    editing = $bindable(null),
    onplay,
    ondownload,
    onopen,
    onadd,
    onseen,
    onsort,
    onedit,
    footer,
  }: Props = $props();

  let selectedIndex = $derived(tracks.findIndex((t) => t?.id === selectedId));
  /** The feed lists when each track was posted. */
  let feed = $derived(!!onseen);
  /** The columns that show here whatever the user chose. */
  let forced = $derived<readonly ColumnId[]>(feed ? [...forcedColumns, 'posted'] : forcedColumns);
  let columns = $derived(trackTable.visible(forced));

  const GAP = 10;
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
      GAP * (columns.length + 2),
  );

  /** Plain click selects the row; Ctrl/Cmd toggles it; Shift extends from the anchor. */
  function select(track: TrackRow, e: MouseEvent) {
    const anchor = anchorId ?? selectedId;
    if (e.shiftKey && anchor !== null) {
      selectedIds = new Set(rangeIds(tracks, anchor, track.id));
      selectedId = track.id;
    } else if (e.ctrlKey || e.metaKey) {
      const next = new Set(selectedIds);
      if (next.delete(track.id)) {
        // Focus can't stay on a row that isn't selected.
        if (selectedId === track.id) selectedId = [...next].pop() ?? null;
      } else {
        next.add(track.id);
        selectedId = track.id;
      }
      selectedIds = next;
      anchorId = track.id;
    } else {
      selectedIds = new Set([track.id]);
      selectedId = track.id;
      anchorId = track.id;
    }
  }

  /** The tags shown in a row: the first two, then how many more. */
  const CHIPS_SHOWN = 2;
  /** The tag ids of a row that the store knows (others were deleted or merged away). */
  function knownTags(ids: string[]): string[] {
    return ids.filter((id) => tags.tagById(id));
  }
  function tagLabel(ids: string[]): string {
    return knownTags(ids)
      .map((id) => tags.tagById(id)!.name)
      .join(', ');
  }

  function percent(state: DownloadState): string {
    return state.total ? `${Math.floor((state.done / state.total) * 100)}%` : '…';
  }

  // ---- Sorting ----

  let sort = $derived(trackTable.sort);
  function ariaSort(...columns: (string | undefined)[]): 'ascending' | 'descending' | 'none' {
    if (!sort || !columns.includes(sort.column)) return 'none';
    return sort.descending ? 'descending' : 'ascending';
  }
  function clickSort(column: TrackSortDto['column']) {
    onsort?.(nextSort(sort, column));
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

  let picker = $state<{ x: number; y: number } | null>(null);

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
    indicatorX = (next ? rect.left : rect.right) - headerLeft - GAP / 2;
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

  // ---- Editing ----

  /** The cells Tab goes through: those of the shown columns, left to right. */
  let editCells = $derived(columns.flatMap((c) => EDIT_CELLS[c.id] ?? []));
  const isEditing = (track: TrackRow, cell: EditCell) => editing?.id === track.id && editing.cell === cell;

  /** The last play started by a double click that closed an editor (its dblclick may still reach the row). */
  let editorPlay: { id: TrackRow['id']; at: number } | null = null;

  function playFromEditor(track: TrackRow) {
    editorPlay = { id: track.id, at: performance.now() };
    onplay(track);
  }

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

<svelte:window onkeydowncapture={onWindowKeydown} />

<div class="table" role="grid" aria-rowcount={tracks.length}>
  <div class="inner" style:min-width="{minWidth}px">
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
          {:else if column.sort}
            {@const target = column.sort}
            <button class="sort" class:active={sort?.column === target} onclick={() => clickSort(target)}>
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

    <div class="body">
      <VirtualList
        bind:scrollbarWidth
        items={tracks}
        rowHeight={44}
        key={(t, index) => t?.id ?? `placeholder-${index}`}
        revealIndex={selectedIndex >= 0 ? selectedIndex : null}
        {resetKey}
        {onrange}
        {footer}
        footerHeight={64}
      >
        {#snippet row(item: TrackRow | null, index: number)}
          {#if item === null}
            <div class="row placeholder" role="row" aria-busy="true" style:grid-template-columns={template}>
              <span class="num"><span class="index">{index + 1}</span></span>
              <span class="art"></span>
              {#each columns as column (column.id)}
                {#if column.id === 'title'}
                  <span class="title"><span class="bar"></span><span class="bar short"></span></span>
                {:else}
                  <span></span>
                {/if}
              {/each}
            </div>
          {:else}
            {@const track = item}
            {@const playing = track.id === currentId}
            {@const download = downloads[track.id]}
            {@const unseen = track.feed !== null && !track.feed.seen}
            {@const known = knownTags(track.tagIds)}
            <div
              class="row"
              class:selected={track.id === selectedId || selectedIds.has(track.id)}
              class:focused={selectedIds.size > 1 && track.id === selectedId}
              class:playing
              class:dim={track.unavailable || track.playability === 'blocked' || track.playability === 'drm'}
              role="row"
              tabindex="-1"
              style:grid-template-columns={template}
              onclick={(e) => select(track, e)}
              ondblclick={() => {
                // Already played by the editor this double click closed.
                if (editorPlay?.id === track.id && performance.now() - editorPlay.at < 1000) return;
                onplay(track);
              }}
              onkeydown={() => {}}
            >
              <span class="num">
                {#if playing && status === 'playing'}
                  <span class="eq" aria-label="Playing"><i></i><i></i><i></i></span>
                {:else if playing && status === 'loading'}
                  <span class="spinner" aria-label="Loading"></span>
                {:else}
                  <span class="index">{index + 1}</span>
                  <button
                    class="play"
                    aria-label="Play"
                    onclick={(e) => {
                      e.stopPropagation();
                      onplay(track);
                    }}
                  >
                    <Icon name="play" size={14} />
                  </button>
                {/if}
              </span>
              <span class="art">
                {#if track.artworkUrl}
                  <!-- Hidden when it can't load (e.g. offline), instead of a broken-image icon; shown again when a reused row loads another image. -->
                  <img
                    src={artwork(track.artworkUrl)}
                    alt=""
                    loading="lazy"
                    draggable="false"
                    onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')}
                    onload={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = '')}
                  />
                {/if}
              </span>
              {#each columns as column (column.id)}
                {#if column.id === 'title'}
                  <span class="title">
                    {#if track.unavailable}
                      <span class="name">Unavailable track</span>
                      <span class="artist">Deleted or private on SoundCloud (id {track.id})</span>
                    {:else}
                      {#if isEditing(track, 'title')}
                        <CellEditor
                          value={editValue(track, 'title')}
                          label="Title"
                          maxlength={512}
                          oncommit={(text) => commitEdit(track, 'title', text)}
                          onclose={() => (editing = null)}
                          ondoubleclick={() => playFromEditor(track)}
                          onmove={(delta) => moveEdit(track, 'title', delta)}
                        />
                      {:else}
                        <!-- svelte-ignore a11y_no_static_element_interactions -->
                        <span
                          class="name"
                          class:unseen
                          title={track.titleOverridden
                            ? `SoundCloud: ${track.originalTitle ?? ''}`
                            : undefined}
                          onclick={(e) => cellClick(track, 'title', e)}
                          onkeydown={() => {}}
                        >
                          {#if unseen}<span class="new-dot" title="Not seen yet"></span>{/if}{track.title}
                        </span>
                      {/if}
                      {#if isEditing(track, 'artist')}
                        <CellEditor
                          value={editValue(track, 'artist')}
                          label="Artist"
                          maxlength={512}
                          oncommit={(text) => commitEdit(track, 'artist', text)}
                          onclose={() => (editing = null)}
                          ondoubleclick={() => playFromEditor(track)}
                          onmove={(delta) => moveEdit(track, 'artist', delta)}
                        />
                      {:else}
                        <!-- svelte-ignore a11y_no_static_element_interactions -->
                        <span
                          class="artist"
                          title={track.artistOverridden
                            ? `SoundCloud: ${track.originalArtist ?? ''}`
                            : undefined}
                          onclick={(e) => cellClick(track, 'artist', e)}
                          onkeydown={() => {}}
                          >{track.artist}{#if track.feed?.repostedBy}<span class="via"
                              >{` · reposted by ${track.feed.repostedBy}`}</span
                            >{/if}</span
                        >
                      {/if}
                    {/if}
                  </span>
                {:else if column.id === 'bpm'}
                  {#if isEditing(track, 'bpm')}
                    <CellEditor
                      value={editValue(track, 'bpm')}
                      label="BPM"
                      maxlength={8}
                      oncommit={(text) => commitEdit(track, 'bpm', text)}
                      onclose={() => (editing = null)}
                      ondoubleclick={() => playFromEditor(track)}
                      onmove={(delta) => moveEdit(track, 'bpm', delta)}
                    />
                  {:else}
                    {@const bpm = effectiveBpm(track)}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <span
                      class="cell right"
                      class:from-sc={track.bpm === null}
                      title={track.bpm === null && track.scBpm !== null ? 'From SoundCloud' : undefined}
                      onclick={(e) => cellClick(track, 'bpm', e)}
                      onkeydown={() => {}}>{bpm ? formatBpm(bpm) : ''}</span
                    >
                  {/if}
                {:else if column.id === 'key'}
                  {#if isEditing(track, 'key')}
                    <CellEditor
                      value={editValue(track, 'key')}
                      label="Key"
                      maxlength={16}
                      placeholder="8A or Am"
                      oncommit={(text) => commitEdit(track, 'key', text)}
                      onclose={() => (editing = null)}
                      ondoubleclick={() => playFromEditor(track)}
                      onmove={(delta) => moveEdit(track, 'key', delta)}
                    />
                  {:else}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <span
                      class="cell"
                      title={track.key ? `${track.key} · ${musicalName(track.key) ?? ''}` : undefined}
                      onclick={(e) => cellClick(track, 'key', e)}
                      onkeydown={() => {}}>{track.key ?? ''}</span
                    >
                  {/if}
                {:else if column.id === 'energy'}
                  {#if isEditing(track, 'energy')}
                    <CellEditor
                      value={editValue(track, 'energy')}
                      label="Energy"
                      maxlength={2}
                      placeholder="1-10"
                      oncommit={(text) => commitEdit(track, 'energy', text)}
                      onclose={() => (editing = null)}
                      ondoubleclick={() => playFromEditor(track)}
                      onmove={(delta) => moveEdit(track, 'energy', delta)}
                    />
                  {:else}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <span class="cell" onclick={(e) => cellClick(track, 'energy', e)} onkeydown={() => {}}
                      >{track.energy ?? ''}</span
                    >
                  {/if}
                {:else if column.id === 'rating'}
                  <span class="cell">
                    {#if !track.unavailable}
                      <RatingCell
                        value={track.rating}
                        onset={(rating) => onedit?.(track, { field: 'rating', value: rating })}
                      />
                    {/if}
                  </span>
                {:else if column.id === 'color'}
                  <span class="cell">
                    {#if !track.unavailable}
                      <ColorCell
                        value={track.color}
                        onset={(color) => onedit?.(track, { field: 'color', value: color })}
                      />
                    {/if}
                  </span>
                {:else if column.id === 'genre'}
                  <span class="cell dim">{track.genre ?? ''}</span>
                {:else if column.id === 'tags'}
                  <span class="tags" title={tagLabel(track.tagIds)}>
                    {#each known.slice(0, CHIPS_SHOWN) as id (id)}
                      {@const tag = tags.tagById(id)}
                      {#if tag}
                        <span class="chip" style={chipStyle(tag.color, tags.categoryOf(id)?.color)}
                          >{tag.name}</span
                        >
                      {/if}
                    {/each}
                    {#if known.length > CHIPS_SHOWN}
                      <span class="more">+{known.length - CHIPS_SHOWN}</span>
                    {/if}
                  </span>
                {:else if column.id === 'time'}
                  <span class="cell right dim time">{track.durationMs ? clock(track.durationMs) : ''}</span>
                {:else if column.id === 'plays'}
                  <span class="cell right dim">{track.playCount > 0 ? track.playCount : ''}</span>
                {:else if column.id === 'lastPlayed'}
                  <span class="cell dim date">{track.lastPlayedAt ? localDay(track.lastPlayedAt) : ''}</span>
                {:else if column.id === 'liked'}
                  <span class="cell dim date">{day(track.likedAt)}</span>
                {:else if column.id === 'comment'}
                  {#if isEditing(track, 'comment')}
                    <CellEditor
                      value={editValue(track, 'comment')}
                      label="Comment"
                      oncommit={(text) => commitEdit(track, 'comment', text)}
                      onclose={() => (editing = null)}
                      ondoubleclick={() => playFromEditor(track)}
                      onmove={(delta) => moveEdit(track, 'comment', delta)}
                    />
                  {:else}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <span
                      class="cell dim"
                      title={track.comment ?? undefined}
                      onclick={(e) => cellClick(track, 'comment', e)}
                      onkeydown={() => {}}>{track.comment ?? ''}</span
                    >
                  {/if}
                {:else if column.id === 'posted'}
                  <span class="cell dim date">{day(track.feed?.postedAt)}</span>
                {/if}
              {/each}
              <span class="actions">
                {#if track.playability === 'preview'}
                  <span class="badge warn" title="Only a 30-second preview is available">Preview</span>
                {:else if track.playability === 'blocked'}
                  <span class="badge" title="Not playable (e.g. not available in your country)">Blocked</span>
                {:else if track.playability === 'drm'}
                  <span
                    class="badge danger"
                    title="SoundCloud only offers this track DRM-protected, which ScDJ can't play">DRM</span
                  >
                {/if}
                {#if download}
                  <span class="badge accent" title="Downloading">{percent(download)}</span>
                {:else if track.downloadable && canDownload}
                  <button
                    class="icon"
                    title="Download the original file"
                    aria-label="Download"
                    onclick={(e) => {
                      e.stopPropagation();
                      ondownload?.(track);
                    }}
                  >
                    <Icon name="download" size={15} />
                  </button>
                {:else if track.purchaseUrl && onopen}
                  <button
                    class="icon"
                    title={track.purchaseTitle ?? 'Buy / download link'}
                    aria-label={track.purchaseTitle ?? 'Buy / download link'}
                    onclick={(e) => {
                      e.stopPropagation();
                      onopen?.(track.purchaseUrl!);
                    }}
                  >
                    <Icon name="external" size={15} />
                  </button>
                {/if}
                {#if onadd && !track.inLibrary && !track.unavailable}
                  <button
                    class="icon"
                    title="Add to the library"
                    aria-label="Add to the library"
                    onclick={(e) => {
                      e.stopPropagation();
                      onadd(track);
                    }}
                  >
                    <Icon name="plus" size={15} />
                  </button>
                {/if}
                {#if onseen && track.feed}
                  <button
                    class="icon seen-toggle"
                    class:faint={!unseen}
                    title={unseen ? 'Mark as seen' : 'Mark as new'}
                    aria-label={unseen ? 'Mark as seen' : 'Mark as new'}
                    onclick={(e) => {
                      e.stopPropagation();
                      onseen(track, unseen);
                    }}
                  >
                    <Icon name={unseen ? 'check' : 'dot'} size={15} />
                  </button>
                {/if}
              </span>
            </div>
          {/if}
        {/snippet}
      </VirtualList>
    </div>
  </div>
</div>

{#if picker}
  <ColumnPicker x={picker.x} y={picker.y} {forced} onclose={() => (picker = null)} />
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
  .header {
    position: relative;
  }
  .header,
  .row {
    display: grid;
    align-items: center;
    gap: 10px;
    padding: 0 16px;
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
  .cell {
    /* Empty cells stay clickable (to start editing). */
    min-height: 30px;
    line-height: 30px;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cell.right {
    text-align: right;
  }
  .cell.dim {
    color: var(--text-dim);
  }
  .cell.from-sc {
    color: var(--text-faint);
  }
  .header {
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
  .body {
    flex: 1;
    min-height: 0;
  }
  .row {
    height: 44px;
    border-radius: var(--radius);
    margin: 0 6px;
    padding: 0 10px;
    cursor: default;
    outline: none;
  }
  .row:hover {
    background: var(--bg-hover);
  }
  .row.selected {
    background: var(--bg-elev-2);
  }
  .row.focused {
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .row.playing .name {
    color: var(--accent);
  }
  .placeholder .bar {
    display: block;
    height: 9px;
    width: 55%;
    border-radius: 4px;
    background: var(--bg-elev-2);
  }
  .placeholder .bar.short {
    width: 30%;
    margin-top: 5px;
  }
  .row.dim {
    opacity: 0.5;
  }
  .num {
    color: var(--text-faint);
    text-align: center;
    font-variant-numeric: tabular-nums;
    display: flex;
    justify-content: center;
  }
  .row .play {
    display: none;
    background: none;
    border: none;
    color: var(--text);
    cursor: pointer;
    padding: 0;
  }
  .row:hover .index {
    display: none;
  }
  .row:hover .play {
    display: flex;
  }
  .art {
    width: 34px;
    height: 34px;
    border-radius: 4px;
    background: var(--bg-elev-2);
    overflow: hidden;
  }
  .art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .title {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 2px;
  }
  .name,
  .artist {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .artist {
    color: var(--text-dim);
  }
  .tags {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    overflow: hidden;
  }
  .chip {
    --chip: var(--text-faint);
    min-width: 0;
    max-width: 96px;
    padding: 1px 7px;
    border-radius: 9px;
    font-size: 11px;
    color: var(--text);
    background: color-mix(in srgb, var(--chip) 24%, transparent);
    border: 1px solid color-mix(in srgb, var(--chip) 55%, transparent);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .more {
    flex: none;
    font-size: 11px;
    color: var(--text-faint);
  }
  .via {
    color: var(--text-faint);
  }
  .name.unseen {
    font-weight: 600;
  }
  .new-dot {
    display: inline-block;
    width: 7px;
    height: 7px;
    margin: 0 7px 1px 0;
    border-radius: 50%;
    background: var(--accent);
  }
  .seen-toggle.faint {
    visibility: hidden;
  }
  .row:hover .seen-toggle.faint {
    visibility: visible;
  }
  .time,
  .date {
    font-variant-numeric: tabular-nums;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 6px;
  }
  .badge {
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    padding: 2px 6px;
    border-radius: 4px;
    background: var(--bg-elev-2);
    color: var(--text-dim);
  }
  .badge.warn {
    color: var(--warn);
    background: rgba(232, 177, 62, 0.12);
  }
  .badge.danger {
    color: var(--danger);
    background: rgba(255, 95, 95, 0.12);
  }
  .badge.accent {
    color: var(--accent);
    background: var(--accent-soft);
    font-variant-numeric: tabular-nums;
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
  .eq {
    display: inline-flex;
    gap: 2px;
    align-items: flex-end;
    height: 12px;
  }
  .eq i {
    width: 3px;
    background: var(--accent);
    animation: bounce 0.9s ease-in-out infinite;
  }
  .eq i:nth-child(2) {
    animation-delay: 0.2s;
  }
  .eq i:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes bounce {
    0%,
    100% {
      height: 3px;
    }
    50% {
      height: 12px;
    }
  }
  .spinner {
    width: 12px;
    height: 12px;
    border: 2px solid var(--accent-soft);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
