<script lang="ts">
  // The header of the list shown: its title, the filter field and the view's actions.
  import Icon from '../Icon.svelte';
  import { bindingFor, formatBinding } from '../keybindings.svelte';
  import { VALUE_FILTER_WIDTH } from '../ValueFilterPopover.svelte';
  import { valueFilter } from '../valueFilter.svelte';
  import type { AppState } from './appState.svelte';

  let { app }: { app: AppState } = $props();
  // svelte-ignore state_referenced_locally
  const { views, feed, library, importer, details } = app;

  /** The popover closes on a press outside it, before the click that would toggle it. */
  let filtersWasOpen = false;
  function clickFilters(e: MouseEvent & { currentTarget: HTMLElement }) {
    // A keyboard click has no press before it: toggle by the popover's state.
    const wasOpen = e.detail === 0 ? valueFilter.popover !== null : filtersWasOpen;
    filtersWasOpen = false;
    if (wasOpen) {
      valueFilter.popover = null;
      return;
    }
    const rect = e.currentTarget.getBoundingClientRect();
    valueFilter.popover = {
      x: Math.min(rect.left, window.innerWidth - VALUE_FILTER_WIDTH - 4),
      y: rect.bottom + 4,
    };
  }
</script>

<header>
  <div class="titles">
    <h1>{views.heading}</h1>
    <span class="sub">{views.subheading}</span>
  </div>
  <label class="search">
    <Icon name="search" size={14} />
    <input
      bind:this={app.searchInput}
      bind:value={views.search}
      placeholder="Filter (Ctrl+F)"
      spellcheck="false"
    />
    {#if views.search}
      <button class="clear" aria-label="Clear filter" onclick={() => (views.search = '')}>
        <Icon name="x" size={13} />
      </button>
    {/if}
  </label>
  <button
    class="button filters"
    class:active={valueFilter.activeCount > 0}
    title="Filter by BPM, key, energy and rating"
    aria-haspopup="dialog"
    aria-expanded={valueFilter.popover !== null}
    onpointerdown={() => (filtersWasOpen = valueFilter.popover !== null)}
    onclick={clickFilters}
  >
    Filters{#if valueFilter.activeCount > 0}&nbsp;<span class="count">· {valueFilter.activeCount}</span>{/if}
  </button>
  {#if views.view.kind === 'feed'}
    <div class="segmented" role="group" aria-label="Which feed tracks to list">
      <button class:active={!feed.feedAll} onclick={() => feed.showAllFeed(false)}>New</button>
      <button class:active={feed.feedAll} onclick={() => feed.showAllFeed(true)}>All</button>
    </div>
    <button
      class="button"
      title="Mark the tracks listed as seen"
      disabled={views.unseenListed.length === 0}
      onclick={() => feed.markSeen(views.unseenListed, true)}
    >
      Mark all as seen
    </button>
  {/if}
  {#if importer.importTarget && (views.isPaged || (library.fromLibrary && !views.liveView))}
    <button
      class="button"
      title={`Save ${importer.importTarget}'s likes and playlists into the library`}
      disabled={importer.importing}
      onclick={() => importer.importLibrary()}
    >
      {importer.importing
        ? 'Importing…'
        : library.linkedAccount
          ? 'Update from SoundCloud'
          : 'Import from SoundCloud'}
    </button>
  {/if}
  <button
    class="icon"
    class:on={details.detailsOpen}
    title={`${details.detailsOpen ? 'Hide' : 'Show'} details${bindingFor('toggleDetails') ? ` (${formatBinding(bindingFor('toggleDetails'))})` : ''}`}
    aria-label="Details"
    aria-pressed={details.detailsOpen}
    onclick={() => (details.detailsOpen = !details.detailsOpen)}
  >
    <Icon name="panel" size={16} />
  </button>
  <button
    class="icon"
    title={views.isPaged || library.fromLibrary ? 'Reload from the library' : 'Reload from SoundCloud'}
    aria-label="Reload"
    onclick={() => views.refresh()}
  >
    <Icon name="refresh" size={16} />
  </button>
</header>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 18px 22px 14px;
  }
  .titles {
    flex: 1;
    min-width: 0;
  }
  h1 {
    margin: 0;
    font-size: 22px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sub {
    display: block;
    color: var(--text-dim);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 260px;
    padding: 0 10px;
    border-radius: var(--radius);
    background: var(--bg-elev);
    border: 1px solid var(--border);
    color: var(--text-faint);
  }
  .search:focus-within {
    border-color: var(--accent);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: none;
    background: none;
    outline: none;
    padding: 8px 0;
  }
  .filters.active,
  .filters .count {
    color: var(--accent);
  }
  .filters {
    white-space: nowrap;
  }
  .clear,
  .icon {
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    display: flex;
    padding: 6px;
    border-radius: var(--radius);
  }
  .clear {
    padding: 2px;
  }
  .icon.on {
    color: var(--accent);
  }
  .icon:hover,
  .clear:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .button {
    padding: 7px 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    cursor: pointer;
  }
  .button:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .segmented {
    display: flex;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .segmented button {
    padding: 7px 12px;
    border: none;
    background: var(--bg-elev);
    color: var(--text-dim);
    cursor: pointer;
  }
  .segmented button + button {
    border-left: 1px solid var(--border);
  }
  .segmented button.active {
    background: var(--accent-soft);
    color: var(--accent);
  }
</style>
