<script lang="ts">
  import type { TrackRow } from '@scdj/types';
  import type { AppState } from './app/appState.svelte';
  import { openTrackMenu } from './app/crateMenus';
  import Artwork from './Artwork.svelte';
  import Icon from './Icon.svelte';
  import TrackCell from './TrackCell.svelte';
  import { canGetOriginal, canSaveFile, purchaseLink, saveHint } from './downloadAll';
  import PlayabilityBadge from './PlayabilityBadge.svelte';
  import SourceBadge from './SourceBadge.svelte';
  import { localFileTitle, percent } from './trackCells';
  import type { ColumnDef } from './trackColumns';

  interface Props {
    app: AppState;
    track: TrackRow;
    /** Position in the list, shown as the row number. */
    index: number;
    columns: ColumnDef[];
    /** The `grid-template-columns` shared with the header. */
    template: string;
  }

  let { app, track, index, columns, template }: Props = $props();
  // svelte-ignore state_referenced_locally
  const { downloads, drag, edits, feed, player, rows, selection, ui, views } = app;

  let focus = $derived(track.id === selection.selectedId);
  let playing = $derived(track.id === player.playback.trackId);
  let status = $derived(player.playback.status);
  let download = $derived(downloads.stateOf(track.id));
  /** The feed and lists straight from SoundCloud have tracks that aren't in the library. */
  let addable = $derived(
    (views.view.kind === 'feed' || views.liveView) && !track.inLibrary && !track.unavailable,
  );
  let buyLink = $derived(purchaseLink(track, !!app.desktop));
  /** Deleted, private or refused by SoundCloud. */
  let unplayable = $derived(
    track.source === 'soundCloud' &&
      (track.unavailable || track.playability === 'blocked' || track.playability === 'drm'),
  );
  let unseen = $derived(track.feed !== null && !track.feed.seen);

  /** The last play started by a double click that closed an editor (its dblclick may still reach the row). */
  let editorPlay: { id: TrackRow['id']; at: number } | null = null;

  function playFromEditor() {
    editorPlay = { id: track.id, at: performance.now() };
    void player.play(track);
  }
</script>

<div
  class="row"
  class:selected={focus || selection.selectedIds.has(track.id)}
  class:focused={focus && selection.selectedIds.size > 1}
  class:playing
  class:dim={unplayable}
  role="row"
  tabindex="-1"
  data-track-id={track.id}
  style:grid-template-columns={template}
  onpointerdown={(e) => drag.pressRow(e, track)}
  oncontextmenu={(e) => openTrackMenu(app, track, e)}
  onclick={(e) => selection.click(track, e)}
  ondblclick={() => {
    // Already played by the editor this double click closed.
    if (editorPlay?.id === track.id && performance.now() - editorPlay.at < 1000) return;
    void player.play(track);
  }}
  onkeydown={() => {}}
>
  <!-- A double click on a button is not one on the row (which plays the track). -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <span class="num" ondblclick={(e) => (e.target as Element).closest('button') && e.stopPropagation()}>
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
          void player.play(track);
        }}
      >
        <Icon name="play" size={14} />
      </button>
    {/if}
  </span>
  <span class="art">
    {#if track.artworkUrl}
      <Artwork url={track.artworkUrl} lazy />
    {/if}
    {#if views.view.kind === 'search'}<SourceBadge source={track.source} />{/if}
  </span>
  {#each columns as column (column.id)}
    <TrackCell {track} {column} {unseen} {playing} {edits} onplayeditor={playFromEditor} />
  {/each}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <span class="actions" ondblclick={(e) => (e.target as Element).closest('button') && e.stopPropagation()}>
    <PlayabilityBadge playability={track.playability} />
    {#if track.localFile}
      <span class="badge" title={localFileTitle(track.localFile)}>Local</span>
    {/if}
    {#if !download && buyLink}
      <button
        class="icon-btn accent"
        title={track.purchaseTitle ?? 'Buy / download link'}
        aria-label={track.purchaseTitle ?? 'Buy / download link'}
        onclick={(e) => {
          e.stopPropagation();
          ui.openUrl(buyLink);
        }}
      >
        <Icon name="external" size={15} />
      </button>
    {/if}
    {#if addable}
      <button
        class="icon-btn accent"
        title="Add to the library"
        aria-label="Add to the library"
        onclick={(e) => {
          e.stopPropagation();
          void rows.addToLibrary(track);
        }}
      >
        <Icon name="plus" size={15} />
      </button>
    {/if}
    {#if views.view.kind === 'feed' && track.feed}
      <button
        class="icon-btn accent seen-toggle"
        class:faint={!unseen}
        title={unseen ? 'Mark as seen' : 'Mark as new'}
        aria-label={unseen ? 'Mark as seen' : 'Mark as new'}
        onclick={(e) => {
          e.stopPropagation();
          void feed.markSeen([track], unseen);
        }}
      >
        <Icon name={unseen ? 'check' : 'dot'} size={15} />
      </button>
    {/if}
    {#if download}
      <span class="badge accent" title={download.queued ? 'Waiting for its turn' : 'Downloading'}
        >{percent(download)}</span
      >
    {:else if app.desktop && canSaveFile(track)}
      <button
        class="icon-btn accent"
        title={saveHint(track)}
        aria-label={canGetOriginal(track) ? 'Get original' : 'Download'}
        onclick={(e) => {
          e.stopPropagation();
          void downloads.download(track);
        }}
      >
        <Icon name="download" size={15} />
      </button>
    {/if}
  </span>
</div>

<style>
  .row {
    display: grid;
    align-items: center;
    gap: 10px;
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
    position: relative;
    width: 34px;
    height: 34px;
    border-radius: 4px;
    background: var(--bg-elev-2);
    overflow: hidden;
  }
  .seen-toggle.faint {
    visibility: hidden;
  }
  .row:hover .seen-toggle.faint {
    visibility: visible;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 6px;
  }
  .badge.accent {
    color: var(--accent);
    background: var(--accent-soft);
    font-variant-numeric: tabular-nums;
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
</style>
