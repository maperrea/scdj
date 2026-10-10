<script lang="ts">
  import type { Account, PlaylistRow, Playlists } from '@scdj/types';
  import Icon from './Icon.svelte';
  import type { View } from './types';

  interface Props {
    account: Account | null;
    /** A public profile being browsed instead of the own account. */
    profile: string | null;
    playlists: Playlists | null;
    view: View;
    likesCount: number | null;
    /** Tracks in the local library; `null` while unknown. */
    libraryCount: number | null;
    loggingIn: boolean;
    downloadDir: string | null;
    onselect: (view: View) => void;
    onlogin: () => void;
    onlogout: () => void;
    onbrowse: (profile: string | null) => void;
    onchangedir?: () => void;
  }

  let {
    account,
    profile,
    playlists,
    view,
    likesCount,
    libraryCount,
    loggingIn,
    downloadDir,
    onselect,
    onlogin,
    onlogout,
    onbrowse,
    onchangedir,
  }: Props = $props();

  let profileInput = $state('');

  function isActive(v: View): boolean {
    if (v.kind === 'playlist') return view.kind === 'playlist' && v.id === view.id;
    return v.kind === view.kind;
  }

  function browse(e: SubmitEvent) {
    e.preventDefault();
    const value = profileInput.trim();
    if (value) {
      onbrowse(value);
      profileInput = '';
    }
  }

  function shortDir(dir: string): string {
    return dir.replace(/^\/home\/[^/]+/, '~');
  }
</script>

{#snippet playlistItem(p: PlaylistRow)}
  <button
    class="item playlist"
    class:active={isActive({ kind: 'playlist', id: p.id })}
    title={p.owner ? `${p.title} — ${p.owner}` : p.title}
    onclick={() => onselect({ kind: 'playlist', id: p.id })}
  >
    <Icon name={p.setType ? 'disc' : 'list'} size={14} />
    <span class="label">{p.title}</span>
    <span class="count">{p.trackCount}</span>
  </button>
{/snippet}

<nav class="sidebar">
  <div class="brand">
    <span class="logo"></span>
    <span>ScDJ</span>
  </div>

  <div class="account">
    {#if account}
      <div class="who">
        {#if account.avatarUrl}
          <img src={account.avatarUrl} alt="" draggable="false" />
        {:else}
          <span class="avatar"><Icon name="user" size={16} /></span>
        {/if}
        <span class="name" title={account.username}>{account.username}</span>
        <button class="icon" title="Log out" aria-label="Log out" onclick={onlogout}>
          <Icon name="logout" size={15} />
        </button>
      </div>
    {:else}
      <button class="login" onclick={onlogin} disabled={loggingIn}>
        <Icon name="login" size={15} />
        {loggingIn ? 'Waiting for login…' : 'Log in with your browser'}
      </button>
    {/if}

    {#if profile}
      <div class="browsing">
        <span title={profile}>Viewing <strong>{profile}</strong></span>
        <button class="icon" title="Back to your library" aria-label="Back to your library" onclick={() => onbrowse(null)}>
          <Icon name="x" size={13} />
        </button>
      </div>
    {/if}
    <form class="browse" onsubmit={browse}>
      <Icon name="search" size={13} />
      <input bind:value={profileInput} placeholder="Browse a profile…" spellcheck="false" />
    </form>
  </div>

  <div class="sections">
    <button class="item" class:active={isActive({ kind: 'library' })} onclick={() => onselect({ kind: 'library' })}>
      <Icon name="disc" size={14} />
      <span class="label">Library</span>
      {#if libraryCount != null}<span class="count">{libraryCount}</span>{/if}
    </button>

    {#if account || profile}
    <h3>SoundCloud</h3>
    <button class="item" class:active={isActive({ kind: 'likes' })} onclick={() => onselect({ kind: 'likes' })}>
      <Icon name="heart" size={14} />
      <span class="label">Likes</span>
      {#if likesCount != null}<span class="count">{likesCount}</span>{/if}
    </button>

    {#if playlists && playlists.own.length > 0}
      <h3>{profile ? 'Playlists' : 'Your playlists'}</h3>
      {#each playlists.own as p (p.id)}
        {@render playlistItem(p)}
      {/each}
    {/if}
    {#if playlists && playlists.liked.length > 0}
      <h3>Liked playlists</h3>
      {#each playlists.liked as p (p.id)}
        {@render playlistItem(p)}
      {/each}
    {/if}
    {/if}
  </div>

  {#if downloadDir && onchangedir}
    <button class="downloads" title="Download folder: {downloadDir} (click to change)" onclick={onchangedir}>
      <Icon name="folder" size={14} />
      <span class="label">{shortDir(downloadDir)}</span>
    </button>
  {/if}
</nav>

<style>
  .sidebar {
    width: 250px;
    flex: none;
    display: flex;
    flex-direction: column;
    background: var(--bg-elev);
    border-right: 1px solid var(--border);
    min-height: 0;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 16px 18px 12px;
    font-weight: 700;
    font-size: 15px;
    letter-spacing: 0.02em;
  }
  .logo {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: radial-gradient(circle, var(--bg-elev) 0 22%, var(--accent) 24% 100%);
  }
  .account {
    padding: 4px 12px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    border-bottom: 1px solid var(--border);
  }
  .who {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 4px 6px;
  }
  .who img,
  .avatar {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    object-fit: cover;
    background: var(--bg-elev-2);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-dim);
  }
  .name {
    flex: 1;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .login {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--radius);
    border: none;
    background: var(--accent);
    color: #fff;
    font-weight: 600;
    cursor: pointer;
  }
  .login:disabled {
    opacity: 0.7;
    cursor: progress;
  }
  .browsing {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    border-radius: var(--radius);
    background: var(--accent-soft);
    color: var(--text-dim);
    font-size: 12px;
  }
  .browsing span {
    flex: 1;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .browsing strong {
    color: var(--text);
  }
  .browse {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border-radius: var(--radius);
    background: var(--bg-elev-2);
    color: var(--text-faint);
  }
  .browse input {
    flex: 1;
    min-width: 0;
    border: none;
    background: none;
    padding: 7px 0;
    outline: none;
  }
  .sections {
    flex: 1;
    overflow-y: auto;
    padding: 10px 8px;
  }
  h3 {
    margin: 16px 10px 6px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-faint);
  }
  .item,
  .downloads {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 7px 10px;
    border: none;
    border-radius: var(--radius);
    background: none;
    color: var(--text-dim);
    text-align: left;
    cursor: pointer;
  }
  .item:hover,
  .downloads:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  .item.active {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .label {
    flex: 1;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .count {
    font-size: 11px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .downloads {
    border-top: 1px solid var(--border);
    border-radius: 0;
    padding: 12px 18px;
    font-size: 12px;
  }
  .icon {
    background: none;
    border: none;
    color: var(--text-faint);
    cursor: pointer;
    display: flex;
    padding: 4px;
    border-radius: 4px;
  }
  .icon:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
</style>
