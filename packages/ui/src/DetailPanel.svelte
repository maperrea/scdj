<script lang="ts">
  import type { TrackRow } from '@scdj/types';
  import type { AppState } from './app/appState.svelte';
  import Artwork from './Artwork.svelte';
  import Icon from './Icon.svelte';
  import TagPanel from './TagPanel.svelte';
  import { clock, day, localDay, plural } from './format';
  import KeyPicker from './KeyPicker.svelte';
  import { keyDisplay } from './keyDisplay.svelte';
  import { bindingFor, formatBinding, hotkeyTitle } from './keybindings.svelte';
  import { canGetOriginal, canSaveFile, purchaseLink, saveHint } from './downloadAll';
  import PlayabilityBadge from './PlayabilityBadge.svelte';
  import { localFileTitle } from './trackCells';
  import { effectiveBpm, formatBpm, formatKey, keyTitle } from './trackColumns';

  let { app, track }: { app: AppState; track: TrackRow } = $props();
  // svelte-ignore state_referenced_locally
  const { crating, downloads, edits, player, tapping, ui, views } = app;

  /** `null` while loading. */
  let details = $derived(app.details.details);
  let download = $derived(downloads.stateOf(track.id));
  /** This track is the one playing or paused, so tapping along makes sense. */
  let loaded = $derived(player.active && player.playback.trackId === track.id);
  let playing = $derived(loaded && player.playback.status === 'playing');
  let buyLink = $derived(purchaseLink(track, !!app.desktop));
  let site = $derived(track.source === 'youTube' ? 'YouTube' : 'SoundCloud');

  /** How often (and when last) it was played here; nothing for tracks outside the library. */
  let listened = $derived(
    track.playCount > 0 && track.lastPlayedAt != null
      ? `Played ${plural(track.playCount, 'time')} · last ${localDay(track.lastPlayedAt)}`
      : track.inLibrary
        ? 'Not played yet'
        : null,
  );
  let facts = $derived(
    [
      ['Duration', track.durationMs ? clock(track.durationMs) : null],
      ['Genre', track.genre],
      ['Label', details?.label],
      ['Released', details?.released ? day(details.released) : null],
      ['Uploaded', details?.uploadedAt ? day(details.uploadedAt) : null],
      ['Liked', day(details?.likedAt ?? track.likedAt) || null],
      ['Plays', details?.plays != null ? details.plays.toLocaleString() : null],
      ['Likes', details?.likes != null ? details.likes.toLocaleString() : null],
      ['Listened', listened],
    ].filter((fact): fact is [string, string] => !!fact[1]),
  );
  let bpm = $derived(effectiveBpm(track));
  let showFullDescription = $state(false);
  let pickingKey = $state(false);
  let keyButton: HTMLButtonElement | undefined = $state();
  // Only another track resets these (a patched row is a new object with the same id).
  let trackId = $derived(track.id);
  $effect(() => {
    void trackId;
    showFullDescription = false;
    pickingKey = false;
  });

  let uploaderDiffers = $derived(!!details?.uploader && details.uploader !== track.artist);
  /** SoundCloud descriptions can contain HTML entities (`&nbsp;`, `&amp;`, …); shown as text. */
  let description = $derived(details?.description ? decodeEntities(details.description) : null);
  let longDescription = $derived((description?.length ?? 0) > 280);

  const NAMED: Record<string, string> = { nbsp: '\u00a0', amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };
  function decodeEntities(text: string): string {
    return text.replace(/&(#x[0-9a-f]+|#[0-9]+|[a-z]+);/gi, (entity, name: string) => {
      if (name[0] === '#') {
        const code =
          name[1].toLowerCase() === 'x' ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
        return Number.isFinite(code) && code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : entity;
      }
      return NAMED[name.toLowerCase()] ?? entity;
    });
  }
</script>

<aside class="panel" aria-label="Track details">
  <header>
    <span class="section-title">Details</span>
    <button
      class="icon-btn"
      title={hotkeyTitle('Hide details', 'toggleDetails')}
      aria-label="Hide details"
      onclick={() => (app.details.detailsOpen = false)}
    >
      <Icon name="x" size={14} />
    </button>
  </header>

  <div class="scroll">
    <div class="art">
      {#if track.artworkUrl}
        <Artwork url={track.artworkUrl} size="t500x500" />
      {/if}
    </div>

    {#if track.unavailable && track.source === 'soundCloud'}
      <h2>Unavailable track</h2>
      <p class="dim">Deleted or private on SoundCloud (id {track.id}).</p>
    {:else}
      <h2>{track.title}</h2>
      <p class="artist">{track.artist}</p>
      {#if uploaderDiffers}
        <p class="dim">
          Uploaded by
          {#if details?.uploaderUrl && app.desktop}
            <button class="link-btn" onclick={() => ui.openUrl(details!.uploaderUrl!)}
              >{details!.uploader}</button
            >
          {:else}
            {details!.uploader}
          {/if}
        </p>
      {/if}

      <div class="badges">
        <PlayabilityBadge playability={track.playability} />
        {#if track.downloadable}<span class="badge" title="The uploader allows downloading the original"
            >Download</span
          >{/if}
        {#if track.localFile}<span class="badge" title={localFileTitle(track.localFile)}>Local</span>{/if}
        {#if track.inLibrary}<span class="badge">In library</span>{/if}
      </div>

      <div class="actions">
        {#if !track.unavailable}
          <button class="btn primary" onclick={() => (loaded ? player.toggle() : player.play(track))}>
            <Icon name={playing ? 'pause' : 'play'} size={14} />
            {playing ? 'Playing' : 'Play'}
          </button>
        {/if}
        {#if track.permalinkUrl && app.desktop}
          <button class="btn" title={`Open on ${site}`} onclick={() => ui.openUrl(track.permalinkUrl!)}>
            <Icon name="external" size={14} />
            {site}
          </button>
        {/if}
        {#if app.desktop && (canSaveFile(track) || download)}
          <button
            class="btn"
            title={saveHint(track)}
            disabled={!!download}
            onclick={() => downloads.download(track)}
          >
            <Icon name="download" size={14} />
            {download
              ? download.queued
                ? 'Queued…'
                : 'Downloading…'
              : canGetOriginal(track)
                ? 'Get original'
                : track.downloadable
                  ? 'Download'
                  : 'Save stream'}
          </button>
        {/if}
        {#if buyLink}
          <button class="btn" title={buyLink} onclick={() => ui.openUrl(buyLink)}>
            <Icon name="link" size={14} />
            {track.purchaseTitle || 'Buy / download'}
          </button>
        {/if}
      </div>
    {/if}

    {#if facts.length || !track.unavailable}
      <dl>
        {#if !track.unavailable}
          <dt>BPM</dt>
          <dd class="editable">
            <span
              class:from-sc={track.bpm === null && track.scBpm !== null}
              title={track.bpm === null && track.scBpm !== null ? 'From SoundCloud' : undefined}
              >{bpm ? formatBpm(bpm) : '—'}</span
            >
            <!-- A tap counts when the pointer goes down (not on release), for timing; the
                 keyboard taps with `t`. WebKit still sends pointer events to a disabled
                 button, hence the check in the handler. -->
            <button
              class="mini"
              disabled={!loaded}
              title={loaded ? 'Tap in time with the music to set the BPM' : 'Play this track to tap along'}
              onpointerdown={(e) => loaded && e.button === 0 && tapping.tap(track, e.timeStamp)}>Tap</button
            >
          </dd>
          <dt>Key</dt>
          <dd class="editable">
            <button
              class="link-btn"
              bind:this={keyButton}
              title={track.key ? `${keyTitle(track.key)} · click to change` : 'Set the key'}
              onclick={() => (pickingKey = !pickingKey)}
              >{track.key ? formatKey(track.key, keyDisplay.notation) : 'Set'}</button
            >
          </dd>
        {/if}
        {#each facts as [label, value] (label)}
          <dt>{label}</dt>
          <dd>{value}</dd>
        {/each}
      </dl>
    {/if}

    {#if pickingKey && keyButton}
      <KeyPicker
        value={track.key ?? ''}
        anchor={keyButton}
        anchorToggles
        oncommit={(text) => edits.commit(track, 'key', text)}
        onclose={() => (pickingKey = false)}
      />
    {/if}

    {#if !track.unavailable}
      <TagPanel {app} />
    {/if}

    {#if !track.unavailable && details}
      <section>
        <h3 class="section-title">In crates</h3>
        {#if details.crates.length}
          <ul class="playlists">
            {#each details.crates as crate (crate.id)}
              <li class="crate">
                <button
                  class="playlist"
                  title={crate.path}
                  onclick={() => views.selectView({ kind: 'crate', id: crate.id })}
                >
                  <Icon name="list" size={13} />
                  <span>{crate.path}</span>
                </button>
                <button
                  class="icon-btn"
                  title={`Remove from “${crate.name}”`}
                  aria-label={`Remove from “${crate.name}”`}
                  onclick={() => crating.removeTrackFrom(crate.id, track)}
                >
                  <Icon name="x" size={12} />
                </button>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="dim">
            Not in a crate{#if bindingFor('addToLastCrate')}
              · {formatBinding(bindingFor('addToLastCrate'))} adds it to the last-used one{/if}
          </p>
        {/if}
      </section>
    {/if}

    {#if details?.tags.length}
      <section>
        <h3 class="section-title">SoundCloud tags</h3>
        <div class="chips">
          {#each details.tags as tag (tag)}<span class="chip">{tag}</span>{/each}
        </div>
      </section>
    {/if}

    {#if details?.playlists.length}
      <section>
        <h3 class="section-title">In your saved playlists</h3>
        <ul class="playlists">
          {#each details.playlists as playlist (playlist.id)}
            <li>
              <button
                class="playlist"
                onclick={() => views.selectView({ kind: 'playlist', id: playlist.id })}
              >
                <Icon name="list" size={13} />
                <span>{playlist.title}</span>
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    {#if description}
      <section>
        <h3 class="section-title">Description</h3>
        <p class="description" class:clamped={longDescription && !showFullDescription}>
          {description}
        </p>
        {#if longDescription}
          <button class="link-btn" onclick={() => (showFullDescription = !showFullDescription)}>
            {showFullDescription ? 'Show less' : 'Show more'}
          </button>
        {/if}
      </section>
    {/if}

    {#if details === null}
      <p class="dim loading">Loading…</p>
    {:else if !track.inLibrary && !details.description && !track.unavailable}
      <p class="dim note">Not in your library: only what SoundCloud listed is shown.</p>
    {/if}
  </div>
</aside>

<style>
  .panel {
    width: 320px;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-left: 1px solid var(--border);
    background: var(--bg-elev);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 12px 8px 18px;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 18px 20px;
  }
  .art {
    width: 100%;
    aspect-ratio: 1;
    border-radius: 8px;
    background: var(--bg-elev-2);
    overflow: hidden;
    margin-bottom: 14px;
  }
  h2 {
    margin: 0 0 4px;
    font-size: 16px;
    line-height: 1.3;
    word-break: break-word;
    user-select: text;
  }
  .artist {
    margin: 0 0 2px;
    color: var(--text-dim);
    user-select: text;
  }
  .dim {
    margin: 0;
    font-size: 12px;
    color: var(--text-faint);
  }
  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin: 10px 0 0;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin: 14px 0 4px;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    font-size: 12px;
    max-width: 100%;
  }
  .btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
    font-weight: 600;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 14px;
    margin: 16px 0 0;
    font-size: 12px;
  }
  dt {
    color: var(--text-faint);
  }
  dd {
    margin: 0;
    color: var(--text);
    font-variant-numeric: tabular-nums;
    user-select: text;
    word-break: break-word;
  }
  dd.editable {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .from-sc {
    color: var(--text-faint);
  }
  .mini {
    padding: 1px 8px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    color: var(--text);
    font-size: 11px;
    cursor: pointer;
  }
  .mini:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .mini:disabled {
    color: var(--text-faint);
    cursor: default;
  }
  section {
    margin-top: 18px;
  }
  h3 {
    margin: 0 0 8px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .chip {
    font-size: 11px;
    padding: 2px 8px;
    border-radius: 10px;
    background: var(--bg-elev-2);
    color: var(--text-dim);
    user-select: text;
  }
  .playlists {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .playlist {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 5px 6px;
    border: none;
    border-radius: var(--radius);
    background: none;
    color: var(--text-dim);
    text-align: left;
    cursor: pointer;
  }
  .crate {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .crate .playlist {
    flex: 1;
    min-width: 0;
  }
  .playlist span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .playlist:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  .description {
    margin: 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--text-dim);
    white-space: pre-wrap;
    word-break: break-word;
    user-select: text;
  }
  .description.clamped {
    display: -webkit-box;
    -webkit-line-clamp: 6;
    line-clamp: 6;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .loading,
  .note {
    margin-top: 16px;
  }
</style>
