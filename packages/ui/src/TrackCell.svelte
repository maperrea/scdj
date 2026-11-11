<script lang="ts">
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

  const isEditing = (cell: EditCell) => editing?.cell === cell;
  let groups = $derived(tagGroups(track.tagIds));
  let keyCell: HTMLElement | undefined = $state();
</script>

{#if column.id === 'title'}
  <span class="title">
    {#if track.unavailable}
      <span class="name" class:playing>Unavailable track</span>
      <span class="artist">Deleted or private on SoundCloud (id {track.id})</span>
    {:else}
      {#if isEditing('title')}
        <CellEditor
          value={editValue(track, 'title')}
          label="Title"
          maxlength={512}
          oncommit={(text) => oncommit('title', text)}
          {onclose}
          ondoubleclick={onplayeditor}
          onmove={(delta) => onmove('title', delta)}
        />
      {:else}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <span
          class="name"
          class:playing
          class:unseen
          title={track.titleOverridden ? `SoundCloud: ${track.originalTitle ?? ''}` : undefined}
          onclick={(e) => oncellclick('title', e)}
          onkeydown={() => {}}
        >
          {#if unseen}<span class="new-dot" title="Not seen yet"></span>{/if}{track.title}
        </span>
      {/if}
      {#if isEditing('artist')}
        <CellEditor
          value={editValue(track, 'artist')}
          label="Artist"
          maxlength={512}
          oncommit={(text) => oncommit('artist', text)}
          {onclose}
          ondoubleclick={onplayeditor}
          onmove={(delta) => onmove('artist', delta)}
        />
      {:else}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <span
          class="artist"
          title={track.artistOverridden ? `SoundCloud: ${track.originalArtist ?? ''}` : undefined}
          onclick={(e) => oncellclick('artist', e)}
          onkeydown={() => {}}
          >{track.artist}{#if track.feed?.repostedBy}<span class="via"
              >{` · reposted by ${track.feed.repostedBy}`}</span
            >{/if}</span
        >
      {/if}
    {/if}
  </span>
{:else if column.id === 'bpm'}
  {#if isEditing('bpm')}
    <CellEditor
      value={editValue(track, 'bpm')}
      label="BPM"
      maxlength={8}
      oncommit={(text) => oncommit('bpm', text)}
      {onclose}
      ondoubleclick={onplayeditor}
      onmove={(delta) => onmove('bpm', delta)}
    />
  {:else}
    {@const bpm = effectiveBpm(track)}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <span
      class="cell right"
      class:from-sc={track.bpm === null}
      title={track.bpm === null && track.scBpm !== null ? 'From SoundCloud' : undefined}
      onclick={(e) => oncellclick('bpm', e)}
      onkeydown={() => {}}>{bpm ? formatBpm(bpm) : ''}</span
    >
  {/if}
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
  {#if isEditing('energy')}
    <CellEditor
      value={editValue(track, 'energy')}
      label="Energy"
      maxlength={2}
      placeholder="1-10"
      oncommit={(text) => oncommit('energy', text)}
      {onclose}
      ondoubleclick={onplayeditor}
      onmove={(delta) => onmove('energy', delta)}
    />
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <span class="cell" onclick={(e) => oncellclick('energy', e)} onkeydown={() => {}}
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
  {#if isEditing('comment')}
    <CellEditor
      value={editValue(track, 'comment')}
      label="Comment"
      oncommit={(text) => oncommit('comment', text)}
      {onclose}
      ondoubleclick={onplayeditor}
      onmove={(delta) => onmove('comment', delta)}
    />
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <span
      class="cell dim"
      title={track.comment ?? undefined}
      onclick={(e) => oncellclick('comment', e)}
      onkeydown={() => {}}>{track.comment ?? ''}</span
    >
  {/if}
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
