<script lang="ts">
  import type { TrackRow } from '@scdj/types';
  import type { Snippet } from 'svelte';
  import type { AppState } from './app/appState.svelte';
  import ColumnPicker from './ColumnPicker.svelte';
  import TrackPlaceholderRow from './TrackPlaceholderRow.svelte';
  import TrackRowItem from './TrackRow.svelte';
  import TrackTableHeader from './TrackTableHeader.svelte';
  import VirtualList from './VirtualList.svelte';
  import type { PopoverPoint } from './popover';
  import { COLUMN_GAP } from './trackColumns';
  import { trackTable } from './trackTable.svelte';

  interface Props {
    app: AppState;
    /** Shown after the last row, e.g. a "Show more" button. */
    footer?: Snippet;
  }

  let { app, footer }: Props = $props();
  // svelte-ignore state_referenced_locally
  const { edits, library, selection, views } = app;

  let scrollbarWidth = $state(0);
  let tracks = $derived(views.filtered);
  let selectedIndex = $derived(tracks.findIndex((t) => t?.id === selection.selectedId));
  let columns = $derived(trackTable.visible(views.forcedColumns));
  /** Another list, or another order of it: back to the top. */
  let resetKey = $derived(`${views.viewKey}|${views.search}|${trackTable.sortId}|${views.filterKey}`);
  let picker = $state<PopoverPoint | null>(null);

  let actionsWidth = $derived(views.view.kind === 'feed' ? 152 : 104);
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

  // Another list (or order) shown: nothing is being edited.
  $effect(() => {
    void resetKey;
    edits.editing = null;
  });
</script>

<div class="table" role="grid" aria-rowcount={tracks.length}>
  <div class="inner" style:min-width="{minWidth}px">
    <TrackTableHeader {columns} {template} {scrollbarWidth} bind:picker />

    <div class="body" data-reorder-list>
      <VirtualList
        bind:scrollbarWidth
        items={tracks}
        rowHeight={44}
        key={(t, index) => t?.id ?? `placeholder-${index}`}
        revealIndex={selectedIndex >= 0 ? selectedIndex : null}
        revealId={selection.selectedId}
        {resetKey}
        onrange={(start, end) => {
          if (views.isPaged) void library.paged.ensure(start, end);
        }}
        {footer}
        footerHeight={64}
      >
        {#snippet row(item: TrackRow | null, index: number)}
          {#if item === null}
            <TrackPlaceholderRow {index} {columns} {template} />
          {:else}
            <TrackRowItem {app} track={item} {index} {columns} {template} />
          {/if}
        {/snippet}
      </VirtualList>
    </div>
  </div>
</div>

{#if picker}
  <ColumnPicker anchor={picker} forced={views.forcedColumns} onclose={() => (picker = null)} />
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
