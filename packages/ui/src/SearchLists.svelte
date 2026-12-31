<script lang="ts">
  // The "People" and "Playlists" tabs of a search.
  import type { Source } from '@scdj/types';
  import type { ScSearch } from './app/scSearch.svelte';
  import Artwork from './Artwork.svelte';
  import { plural } from './format';
  import Icon from './Icon.svelte';
  import SourceBadge from './SourceBadge.svelte';

  let { sc }: { sc: ScSearch } = $props();

  const count = (n: number | null, noun: string) => (n === null ? null : plural(n, noun));
</script>

{#snippet row(
  source: Source,
  image: string | null,
  name: string,
  facts: (string | null)[],
  open: () => void,
  title?: string,
)}
  {@const people = sc.searchTab === 'people'}
  <li>
    <button class="row" {title} onclick={open}>
      <span class="picture">
        <span class="art" class:round={people}>
          {#if image}
            <Artwork url={image} lazy />
          {:else}
            <Icon name={people ? 'user' : 'list'} size={16} />
          {/if}
        </span>
        <SourceBadge {source} />
      </span>
      <span class="text">
        <span class="name">{name}</span>
        <span class="meta">{facts.filter(Boolean).join(' · ')}</span>
      </span>
    </button>
  </li>
{/snippet}

<ul class="list">
  {#if sc.searchTab === 'people'}
    {#each sc.scSearch?.users as user (user.id)}
      {@render row(
        user.source,
        user.avatarUrl,
        user.username,
        [user.fullName, user.city, count(user.followers, 'follower'), count(user.tracks, 'track')],
        () => sc.openUser(user),
        user.source === 'youTube' ? 'Open on YouTube' : `Browse ${user.username}'s likes and playlists`,
      )}
    {:else}
      <li class="empty">No people found.</li>
    {/each}
  {:else}
    {#each sc.scSearch?.playlists as playlist (playlist.id)}
      {@render row(
        playlist.source,
        playlist.artworkUrl,
        playlist.title,
        [
          playlist.setType ?? 'playlist',
          playlist.owner && `by ${playlist.owner}`,
          count(playlist.trackCount, 'track'),
        ],
        () => sc.openPlaylist(playlist),
        playlist.source === 'youTube' ? 'Open on YouTube' : undefined,
      )}
    {:else}
      <li class="empty">No playlists found.</li>
    {/each}
  {/if}
</ul>

<style>
  .list {
    list-style: none;
    margin: 0;
    padding: 4px 14px 20px;
    height: 100%;
    overflow-y: auto;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 6px 8px;
    border: none;
    border-radius: var(--radius);
    background: none;
    text-align: left;
    cursor: pointer;
  }
  .row:hover {
    background: var(--bg-hover);
  }
  .picture {
    position: relative;
    flex-shrink: 0;
  }
  .art {
    width: 40px;
    height: 40px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 4px;
    overflow: hidden;
    background: var(--bg-elev-2);
    color: var(--text-faint);
  }
  .art.round {
    border-radius: 50%;
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .name,
  .meta {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: 12px;
    color: var(--text-dim);
  }
  .empty {
    padding: 20px 8px;
    color: var(--text-dim);
  }
</style>
