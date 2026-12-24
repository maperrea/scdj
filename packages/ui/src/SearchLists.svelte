<script lang="ts">
  // The "People" and "Playlists" tabs of a SoundCloud search.
  import type { PlaylistRow, UserRow } from '@scdj/types';
  import Artwork from './Artwork.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    tab: 'people' | 'playlists';
    users: UserRow[];
    playlists: PlaylistRow[];
    onuser: (user: UserRow) => void;
    onplaylist: (playlist: PlaylistRow) => void;
  }

  let { tab, users, playlists, onuser, onplaylist }: Props = $props();

  const count = (n: number | null, one: string, many: string) =>
    n == null ? null : `${n.toLocaleString()} ${n === 1 ? one : many}`;
</script>

<ul class="list">
  {#if tab === 'people'}
    {#each users as user (user.id)}
      <li>
        <button class="row" title="Browse {user.username}'s likes and playlists" onclick={() => onuser(user)}>
          <span class="art round">
            {#if user.avatarUrl}
              <Artwork url={user.avatarUrl} lazy />
            {:else}
              <Icon name="user" size={16} />
            {/if}
          </span>
          <span class="text">
            <span class="name">{user.username}</span>
            <span class="meta">
              {[
                user.fullName,
                user.city,
                count(user.followers, 'follower', 'followers'),
                count(user.tracks, 'track', 'tracks'),
              ]
                .filter(Boolean)
                .join(' · ')}
            </span>
          </span>
        </button>
      </li>
    {:else}
      <li class="empty">No people found.</li>
    {/each}
  {:else}
    {#each playlists as playlist (playlist.id)}
      <li>
        <button class="row" onclick={() => onplaylist(playlist)}>
          <span class="art">
            {#if playlist.artworkUrl}
              <Artwork url={playlist.artworkUrl} lazy />
            {:else}
              <Icon name="list" size={16} />
            {/if}
          </span>
          <span class="text">
            <span class="name">{playlist.title}</span>
            <span class="meta">
              {[
                playlist.setType ?? 'playlist',
                playlist.owner && `by ${playlist.owner}`,
                count(playlist.trackCount, 'track', 'tracks'),
              ]
                .filter(Boolean)
                .join(' · ')}
            </span>
          </span>
        </button>
      </li>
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
  .art {
    width: 40px;
    height: 40px;
    flex-shrink: 0;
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
