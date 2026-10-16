<script lang="ts">
  // The Tracks / People / Playlists tabs over SoundCloud search results.
  import type { ScSearch } from './scSearch.svelte';

  let { sc }: { sc: ScSearch } = $props();
</script>

{#if sc.scSearch}
  <div class="tabs" role="tablist">
    {#each [['tracks', 'Tracks', sc.scSearch.tracks.length, sc.scSearch.moreTracks], ['people', 'People', sc.scSearch.users.length, false], ['playlists', 'Playlists', sc.scSearch.playlists.length, false]] as const as [tab, label, count, more] (tab)}
      <button
        class="tab"
        class:active={sc.searchTab === tab}
        role="tab"
        aria-selected={sc.searchTab === tab}
        onclick={() => (sc.searchTab = tab)}
      >
        {label} <span class="count">{count}{more ? '+' : ''}</span>
      </button>
    {/each}
  </div>
{/if}

<style>
  .tabs {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 34px;
    padding: 0 22px 8px;
  }
  .tab {
    padding: 5px 12px;
    border: none;
    border-radius: 14px;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
  }
  .tab:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .tab.active {
    color: var(--text);
    background: var(--bg-elev-2);
  }
  .tab .count {
    margin-left: 4px;
    font-size: 11px;
    color: var(--text-faint);
  }
</style>
