<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { TrackFieldDto, TrackRow } from '@scdj/types';
  import CellEditor from './CellEditor.svelte';
  import ColorCell from './ColorCell.svelte';
  import RatingCell from './RatingCell.svelte';
  import { clock, day, localDay } from './format';
  import { chipStyle, tags } from './tags.svelte';
  import { chipSegments, tagGroups, tagLabel } from './trackCells';
  import { fitChips } from './fitChips';
  import { editValue, effectiveBpm, formatBpm, formatKey, keyTitle, type ColumnDef } from './trackColumns';
  import { keyDisplay } from './keyDisplay.svelte';
  import KeyPicker from './KeyPicker.svelte';
  import type { EditCell, EditTarget } from './types';

  interface Props {
    track: TrackRow;
    column: ColumnDef;
    /** Feed rows: not seen yet. */
    unseen: boolean;
    /** The track that is playing. */
    playing: boolean;
    /** The cell being edited, if it is one of this track's. */
    editing: EditTarget | null;
    oncellclick: (cell: EditCell, e: MouseEvent) => void;
    oncommit: (cell: EditCell, text: string) => void;
    onclose: () => void;
    /** A double click closed an editor: play the track. */
    onplayeditor: () => void;
    onmove: (cell: EditCell, delta: 1 | -1) => void;
    onedit?: (track: TrackRow, field: TrackFieldDto) => void;
  }

  let {
    track,
    column,
    unseen,
    playing,
    editing,
    oncellclick,
    oncommit,
    onclose,
    onplayeditor,
    onmove,
    onedit,
  }: Props = $props();

  /** The cells typed into in place (the key has a picker of its own). */
  const EDITORS: Record<
    Exclude<EditCell, 'key'>,
    { label: string; maxlength?: number; placeholder?: string }
  > = {
    title: { label: 'Title', maxlength: 512 },
    artist: { label: 'Artist', maxlength: 512 },
    bpm: { label: 'BPM', maxlength: 8 },
    energy: { label: 'Energy', maxlength: 2, placeholder: '1-10' },
    comment: { label: 'Comment' },
  };
  const isEditing = (cell: EditCell) => editing?.cell === cell;
  let groups = $derived(tagGroups(track.tagIds));
  let keyCell: HTMLElement | undefined = $state();
</script>

<!-- A cell that a click turns into a text field. -->
{#snippet editable(
  cell: Exclude<EditCell, 'key'>,
  cls: string,
  title: string | null | undefined,
  content: string | Snippet,
)}
  {#if isEditing(cell)}
    <CellEditor
      value={editValue(track, cell)}
      {...EDITORS[cell]}
      oncommit={(value) => oncommit(cell, value)}
      {onclose}
      ondoubleclick={onplayeditor}
      onmove={(delta) => onmove(cell, delta)}
    />
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <span class={cls} title={title ?? undefined} onclick={(e) => oncellclick(cell, e)} onkeydown={() => {}}
      >{#if typeof content === 'string'}{content}{:else}{@render content()}{/if}</span
    >
  {/if}
{/snippet}

{#snippet titleText()}{#if unseen}<span class="new-dot" title="Not seen yet"
    ></span>{/if}{track.title}{/snippet}

{#snippet artistText()}{track.artist}{#if track.feed?.repostedBy}<span class="via"
      >{` · reposted by ${track.feed.repostedBy}`}</span
    >{/if}{/snippet}

{#if column.id === 'title'}
  <span class="title">
    {#if track.unavailable}
      <span class="name" class:playing>Unavailable track</span>
      <span class="artist">Deleted or private on SoundCloud (id {track.id})</span>
    {:else}
      {@render editable(
        'title',
        `name${playing ? ' playing' : ''}${unseen ? ' unseen' : ''}`,
        track.titleOverridden ? `SoundCloud: ${track.originalTitle ?? ''}` : null,
        titleText,
      )}
      {@render editable(
        'artist',
        'artist',
        track.artistOverridden ? `SoundCloud: ${track.originalArtist ?? ''}` : null,
        artistText,
      )}
    {/if}
  </span>
{:else if column.id === 'bpm'}
  {@const bpm = effectiveBpm(track)}
  {@render editable(
    'bpm',
    `cell right${track.bpm === null ? ' from-sc' : ''}`,
    track.bpm === null && track.scBpm !== null ? 'From SoundCloud' : null,
    bpm ? formatBpm(bpm) : '',
  )}
{:else if column.id === 'key'}
  {#if isEditing('key')}
    <span class="cell" bind:this={keyCell}>{track.key ? formatKey(track.key, keyDisplay.notation) : ''}</span>
    {#if keyCell}
      <KeyPicker
        value={editValue(track, 'key')}
        anchor={keyCell}
        oncommit={(text) => oncommit('key', text)}
        {onclose}
        onmove={(delta) => onmove('key', delta)}
      />
    {/if}
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <span
      class="cell"
      title={track.key ? keyTitle(track.key) : undefined}
      onclick={(e) => oncellclick('key', e)}
      onkeydown={() => {}}>{track.key ? formatKey(track.key, keyDisplay.notation) : ''}</span
    >
  {/if}
{:else if column.id === 'energy'}
  {@render editable('energy', 'cell', null, String(track.energy ?? ''))}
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
      <ColorCell value={track.color} onset={(color) => onedit?.(track, { field: 'color', value: color })} />
    {/if}
  </span>
{:else if column.id === 'genre'}
  <span class="cell dim">{track.genre ?? ''}</span>
{:else if column.id === 'tags'}
  <span class="tags" title={tagLabel(track.tagIds)} use:fitChips={tagLabel(track.tagIds)}>
    {#each groups as root (root.id)}
      {@const rootTag = tags.tagById(root.id)}
      <span class="chip" style={chipStyle(tags.colorOf(root.children[0]?.id ?? root.id))}
        >{#if root.children.length}<span class="parent" class:tagged={root.tagged}>{rootTag?.name}</span><span
            class="sep">›</span
          ><span class="label"
            >{#each chipSegments(root.children) as seg, i (i)}<span class:dim={seg.dim}>{seg.text}</span
              >{/each}</span
          >{:else}<span class="label">{rootTag?.name}</span>{/if}</span
      >
    {/each}
    <span class="more" hidden></span>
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
  {@render editable('comment', 'cell dim', track.comment, track.comment ?? '')}
{:else if column.id === 'posted'}
  <span class="cell dim date">{day(track.feed?.postedAt)}</span>
{/if}

<style>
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
  .name.playing {
    color: var(--accent);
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
    display: inline-flex;
    flex: 0 0 auto;
    gap: 3px;
    min-width: 0;
    max-width: 260px;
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
  /* The parent name gives way first, so the tag's own name stays readable. */
  .chip .parent {
    flex: 0 100 auto;
    min-width: 1.6em;
    color: var(--text-faint);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip .parent.tagged {
    color: var(--text);
  }
  .chip .sep {
    flex: none;
    color: var(--text-faint);
  }
  .chip .label .dim {
    color: var(--text-faint);
  }
  .chip .label {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip:global(.squeezed) {
    flex-shrink: 1;
  }
  .chip:global([hidden]),
  .more[hidden] {
    display: none;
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
  .time,
  .date {
    font-variant-numeric: tabular-nums;
  }
</style>
