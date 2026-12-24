<script lang="ts">
  import type { PlaybackStatus, TrackFieldDto, TrackRow } from '@scdj/types';
  import Icon from './Icon.svelte';
  import TrackCell from './TrackCell.svelte';
  import { artwork } from './format';
  import { canGetOriginal, canSaveFile, localFileTitle, percent } from './trackCells';
  import type { ColumnDef } from './trackColumns';
  import type { DownloadState, EditCell, EditTarget } from './types';

  interface Props {
    track: TrackRow;
    /** Position in the list, shown as the row number. */
    index: number;
    columns: ColumnDef[];
    /** The `grid-template-columns` shared with the header. */
    template: string;
    /** In the selection (focused or not). */
    selected: boolean;
    /** Focused among several selected rows. */
    focused: boolean;
    playing: boolean;
    status: PlaybackStatus;
    download?: DownloadState;
    canDownload: boolean;
    /** The cell being edited, if it is one of this track's. */
    editing: EditTarget | null;
    onselect: (track: TrackRow, e: MouseEvent) => void;
    onplay: (track: TrackRow) => void;
    ondownload?: (track: TrackRow) => void;
    onopen?: (url: string) => void;
    onadd?: (track: TrackRow) => void;
    onseen?: (track: TrackRow, seen: boolean) => void;
    onedit?: (track: TrackRow, field: TrackFieldDto) => void;
    oncellclick: (track: TrackRow, cell: EditCell, e: MouseEvent) => void;
    oncommit: (track: TrackRow, cell: EditCell, text: string) => void;
    onclose: () => void;
    onmove: (track: TrackRow, cell: EditCell, delta: 1 | -1) => void;
    /** A press on the row (the start of a possible drag). */
    onpress?: (track: TrackRow, e: PointerEvent) => void;
    oncontextmenu?: (track: TrackRow, e: MouseEvent) => void;
  }

  let {
    track,
    index,
    columns,
    template,
    selected,
    focused,
    playing,
    status,
    download,
    canDownload,
    editing,
    onselect,
    onplay,
    ondownload,
    onopen,
    onadd,
    onseen,
    onedit,
    oncellclick,
    oncommit,
    onclose,
    onmove,
    onpress,
    oncontextmenu,
  }: Props = $props();

  let unseen = $derived(track.feed !== null && !track.feed.seen);

  /** The last play started by a double click that closed an editor (its dblclick may still reach the row). */
  let editorPlay: { id: TrackRow['id']; at: number } | null = null;

  function playFromEditor() {
    editorPlay = { id: track.id, at: performance.now() };
    onplay(track);
  }
</script>

<div
  class="row"
  class:selected
  class:focused
  class:playing
  class:dim={track.unavailable || track.playability === 'blocked' || track.playability === 'drm'}
  role="row"
  tabindex="-1"
  data-track-id={track.id}
  style:grid-template-columns={template}
  onpointerdown={(e) => onpress?.(track, e)}
  oncontextmenu={(e) => oncontextmenu?.(track, e)}
  onclick={(e) => onselect(track, e)}
  ondblclick={() => {
    // Already played by the editor this double click closed.
    if (editorPlay?.id === track.id && performance.now() - editorPlay.at < 1000) return;
    onplay(track);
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
    <TrackCell
      {track}
      {column}
      {unseen}
      {playing}
      {editing}
      oncellclick={(cell, e) => oncellclick(track, cell, e)}
      oncommit={(cell, text) => oncommit(track, cell, text)}
      {onclose}
      onplayeditor={playFromEditor}
      onmove={(cell, delta) => onmove(track, cell, delta)}
      {onedit}
    />
  {/each}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <span
    class="actions"
    ondblclick={(e) => (e.target as Element).closest('button') && e.stopPropagation()}
  >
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
    {#if track.localFile}
      <span class="badge" title={localFileTitle(track.localFile)}>Local</span>
    {/if}
    {#if !download && track.purchaseUrl && onopen && !(track.downloadable && canDownload && canSaveFile(track))}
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
    {#if download}
      <span class="badge accent" title={download.queued ? 'Waiting for its turn' : 'Downloading'}
        >{percent(download)}</span
      >
    {:else if canDownload && canSaveFile(track)}
      <button
        class="icon"
        title={canGetOriginal(track)
          ? 'Get the original file (replaces the stream copy; the old file stays on disk)'
          : track.downloadable
            ? 'Download the original file'
            : 'Save the stream as a file (lossy, as SoundCloud plays it)'}
        aria-label={canGetOriginal(track) ? 'Get original' : 'Download'}
        onclick={(e) => {
          e.stopPropagation();
          ondownload?.(track);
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
