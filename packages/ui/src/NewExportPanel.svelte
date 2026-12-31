<script lang="ts">
  // Creating exports: pick playlists and crates, a folder, and see the subfolder each list gets.
  import { onMount } from 'svelte';
  import type { NewExports } from './app/newExports.svelte';
  import { crates } from './crates.svelte';
  import { tracksText } from './downloadAll';
  import FolderPath from './FolderPath.svelte';
  import { plural } from './format';
  import Icon from './Icon.svelte';
  import TickBox from './TickBox.svelte';

  let { state: draft, onback }: { state: NewExports; onback: () => void } = $props();

  let blocked = $derived(draft.blocked);
  let summary = $derived.by(() => {
    const { plan } = draft;
    if (!plan) return null;
    const parts = [plural(plan.lists.length, 'list'), tracksText(plan.trackCount)];
    if (plan.toDownload) parts.push(`${plan.toDownload.toLocaleString()} downloaded first`);
    if (plan.unsaveable) parts.push(`${plan.unsaveable.toLocaleString()} can't be downloaded`);
    return parts.join(' · ');
  });

  onMount(() => void draft.load());

  $effect(() => {
    void draft.planKey;
    draft.replan();
  });
</script>

{#snippet none(text: string)}
  <p class="none">{draft.filter.trim() ? 'Nothing matches the filter.' : text}</p>
{/snippet}

<div class="frame">
  <div class="panel">
    <div class="lists">
      <label class="filter">
        <Icon name="search" size={14} />
        <input bind:value={draft.filter} placeholder="Filter playlists and crates" spellcheck="false" />
        {#if draft.filter}
          <button class="icon-btn" aria-label="Clear filter" onclick={() => (draft.filter = '')}>
            <Icon name="x" size={13} />
          </button>
        {/if}
      </label>

      <div class="rows">
        <section aria-label="Playlists">
          <div class="group">
            <h2 class="section-title">Playlists</h2>
            {#if draft.playlistRows.length > 0}
              <label class="all">
                Select all
                <TickBox ticked={draft.playlistsState} ontoggle={() => draft.toggleAllPlaylists()} />
              </label>
            {/if}
          </div>
          {#if draft.loadError !== null}
            <p class="failed" role="alert">
              Couldn't list the playlists: {draft.loadError}
              <button class="link-btn" onclick={() => draft.load()}>Retry</button>
            </p>
          {:else if draft.playlists === null}
            <p class="none"><span class="spinner"></span></p>
          {/if}
          {#each draft.playlistRows as playlist (playlist.id)}
            <label
              class="row"
              title={playlist.owner ? `${playlist.title} — ${playlist.owner}` : playlist.title}
            >
              <TickBox
                ticked={draft.playlistTicked(playlist.id) ? 'all' : 'none'}
                ontoggle={() => draft.togglePlaylist(playlist.id)}
              />
              <Icon name={playlist.setType ? 'disc' : 'list'} size={14} />
              <span class="name">{playlist.title}</span>
              <span class="count">{playlist.trackCount.toLocaleString()}</span>
            </label>
          {:else}
            {#if draft.playlists !== null}{@render none('No playlists are saved in your library.')}{/if}
          {/each}
        </section>

        <section aria-label="Crates">
          <div class="group">
            <h2 class="section-title">Crates</h2>
            {#if draft.crateRows.some((row) => row.listed.length > 0)}
              <label class="all">
                Select all
                <TickBox ticked={draft.cratesState} ontoggle={() => draft.toggleAllCrates()} />
              </label>
            {/if}
          </div>
          {#each draft.crateRows as row (row.item.id)}
            {@const isFolder = row.item.kind === 'folder'}
            <label
              class="row"
              class:faint={row.all.length === 0}
              style:padding-left="{10 + row.depth * 22}px"
              title={crates.path(row.item.id)}
            >
              <TickBox
                ticked={draft.crateState(row)}
                disabled={row.all.length === 0}
                ontoggle={() => draft.toggleCrates(row)}
              />
              <Icon name={isFolder ? 'folder' : 'list'} size={14} />
              <span class="name">{row.item.name}</span>
              <span class="count">
                {isFolder ? plural(row.all.length, 'crate') : row.item.trackCount.toLocaleString()}
              </span>
            </label>
          {:else}
            {@render none('No crates yet.')}
          {/each}
        </section>
      </div>
    </div>

    <div class="result">
      <div>
        <div class="folder">
          <h2 class="section-title">Folder</h2>
          <button class="btn" onclick={() => draft.chooseFolder()}>Choose folder…</button>
        </div>
        {#if draft.folder}
          <FolderPath path={draft.folder} />
        {:else}
          <p class="none">No folder chosen</p>
        {/if}
      </div>

      <div class="preview">
        <h2 class="section-title">Preview</h2>
        {#if draft.planError !== null}
          <p class="failed" role="alert">
            Couldn't check the selection: {draft.planError}
            <button class="link-btn" onclick={() => draft.replan()}>Retry</button>
          </p>
        {:else if draft.plan}
          <p class="summary" class:stale={draft.planning}>{summary}</p>
          <ul class:stale={draft.planning}>
            {#each draft.plan.lists as list (`${list.source.kind}:${'id' in list.source ? list.source.id : ''}`)}
              <li>
                <Icon name="folder" size={14} />
                <span class="to">
                  <span class="subfolder">{list.subfolder}</span>
                  {#if list.name !== list.subfolder}<span class="from">{list.name}</span>{/if}
                </span>
                <span class="count">{list.trackCount.toLocaleString()}</span>
              </li>
            {/each}
          </ul>
        {:else if draft.planning}
          <p class="none"><span class="spinner"></span></p>
        {:else}
          <p class="none">Each playlist or crate you tick gets its own subfolder.</p>
        {/if}
      </div>

      <div class="actions">
        <button class="btn" onclick={onback}>Cancel</button>
        <button
          class="btn primary"
          disabled={blocked !== null}
          title={blocked ?? 'Copy the tracks, and save each list as an export to sync later'}
          onclick={() => draft.create()}
        >
          Export {plural(draft.count, 'list')}
        </button>
      </div>
    </div>
  </div>
</div>

<style>
  .frame {
    flex: 1;
    min-height: 0;
    container-type: inline-size;
    /* Lines up with the page's header. */
    overflow-y: scroll;
  }
  /* The lists get at least half of it. Only they and the preview's list scroll. */
  .panel {
    height: 100%;
    max-width: var(--page-width);
    display: grid;
    grid-template-columns: minmax(50%, 1fr) minmax(0, 380px);
    grid-template-rows: minmax(0, 1fr);
  }
  .lists {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding-left: 12px;
  }
  .rows {
    flex: 1;
    min-height: 0;
    padding-bottom: 14px;
    /* Always there: WebKitGTK ignores `scrollbar-gutter`. */
    overflow-y: scroll;
  }
  .result {
    display: flex;
    flex-direction: column;
    gap: 18px;
    min-height: 0;
    padding: 0 22px 14px;
    border-left: 1px solid var(--border);
  }
  @container (max-width: 560px) {
    .panel {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 1fr) auto;
    }
    .result {
      gap: 10px;
      padding-top: 10px;
      border-top: 1px solid var(--border);
      border-left: none;
    }
    .preview ul {
      max-height: 20vh;
    }
  }
  .filter {
    display: flex;
    align-items: center;
    gap: 8px;
    /* As wide as the rows, which leave 10px for their scrollbar. */
    margin: 0 20px 0 10px;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elev);
    color: var(--text-faint);
  }
  .filter:focus-within {
    border-color: var(--accent);
  }
  .filter input {
    flex: 1;
    min-width: 0;
    padding: 8px 0;
    border: none;
    background: none;
    outline: none;
  }
  .group {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 18px 10px 6px;
  }
  h2 {
    margin: 0;
  }
  .all {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-dim);
    font-size: 12px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 10px;
    border-radius: var(--radius);
    color: var(--text-dim);
  }
  .row:hover {
    background: var(--bg-hover);
  }
  .row.faint {
    opacity: 0.5;
  }
  .name {
    flex: 1;
    min-width: 0;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .count {
    flex: none;
    color: var(--text-faint);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .none {
    margin: 0;
    color: var(--text-dim);
  }
  section > .none,
  section > .failed {
    padding: 4px 10px;
  }
  .failed {
    margin: 0;
    color: var(--danger);
    overflow-wrap: anywhere;
  }
  .folder {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 8px;
  }
  .preview {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .preview .section-title {
    margin-bottom: 8px;
  }
  .stale {
    opacity: 0.6;
  }
  .summary {
    margin: 0 0 8px;
  }
  ul {
    flex: 0 1 auto;
    min-height: 0;
    list-style: none;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    scrollbar-gutter: stable;
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 5px 0;
    color: var(--text-faint);
  }
  .to {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .subfolder {
    display: block;
    color: var(--text);
  }
  .from {
    display: block;
    font-size: 12px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
