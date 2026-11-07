<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Account, PlaylistRow, Playlists } from '@scdj/types';
  import Icon from './Icon.svelte';
  import { artwork } from './format';
  import { tags } from './tags.svelte';
  import type { View } from './types';

  interface Props {
    account: Account | null;
    /** A public profile being browsed instead of the own account. */
    profile: string | null;
    /** Set when likes and playlists come from the library: the imported account's name. */
    savedAccount: string | null;
    playlists: Playlists | null;
    view: View;
    likesCount: number | null;
    /** Feed tracks not seen yet; `null` hides the feed (only the own library has one). */
    feedUnseen: number | null;
    /** Tracks in the local library; `null` while unknown. */
    libraryCount: number | null;
    /** Library tracks never played; `null` while unknown. */
    notHeardCount: number | null;
    /** Library tracks without tags; `null` while unknown. */
    untaggedCount: number | null;
    loggingIn: boolean;
    /** Opens Settings at the tag manager. */
    onmanagetags: () => void;
    onselect: (view: View) => void;
    onlogin: () => void;
    onlogout: () => void;
    onbrowse: (profile: string | null) => void;
    /** Searches SoundCloud (or opens a pasted soundcloud.com link). */
    onsearch: (query: string) => void;
    /** The last search, listed so its results stay reachable. */
    lastSearch: string | null;
    /** Keys of the collapsed categories. */
    collapsed: string[];
    oncollapse: (collapsed: string[]) => void;
    onsettings: () => void;
    /** Jobs waiting or running (imports, syncs, downloads). */
    activeJobs: number;
    jobsOpen: boolean;
    onjobs: () => void;
    /** Errors logged since the Log view was last opened. */
    unseenLogErrors: number;
    onlog: () => void;
    /** The Crates section (the crate tree). */
    crates: Snippet;
  }

  let {
    account,
    profile,
    savedAccount,
    playlists,
    view,
    likesCount,
    feedUnseen,
    libraryCount,
    notHeardCount,
    untaggedCount,
    loggingIn,
    onmanagetags,
    onselect,
    onlogin,
    onlogout,
    onbrowse,
    onsearch,
    lastSearch,
    collapsed,
    oncollapse,
    onsettings,
    activeJobs,
    jobsOpen,
    onjobs,
    unseenLogErrors,
    onlog,
    crates,
  }: Props = $props();

  let searchInput = $state('');

  const byTitle = (a: PlaylistRow, b: PlaylistRow) =>
    a.title.localeCompare(b.title, undefined, { sensitivity: 'base', numeric: true });
  let ownPlaylists = $derived([...(playlists?.own ?? [])].sort(byTitle));
  let likedPlaylists = $derived([...(playlists?.liked ?? [])].sort(byTitle));

  function toggle(key: string) {
    oncollapse(collapsed.includes(key) ? collapsed.filter((k) => k !== key) : [...collapsed, key]);
  }
  /** Items of a collapsed category stay hidden, except the one you are on. */
  function shown(key: string, v: View): boolean {
    return !collapsed.includes(key) || isActive(v);
  }

  function isActive(v: View): boolean {
    if (v.kind === 'playlist' || v.kind === 'tag') {
      return view.kind === v.kind && v.id === (view as typeof v).id;
    }
    return v.kind === view.kind;
  }

  function submitSearch(e: SubmitEvent) {
    e.preventDefault();
    const value = searchInput.trim();
    if (value) {
      onsearch(value);
      searchInput = '';
    }
  }
</script>

{#snippet heading(key: string, label: string, title?: string, badge?: string)}
  {@const open = !collapsed.includes(key)}
  <h3>
    <button class="toggle" aria-expanded={open} {title} onclick={() => toggle(key)}>
      <span class="chevron" class:open><Icon name="chevron" size={12} /></span>
      {label}
      {#if badge}<span class="saved">{badge}</span>{/if}
    </button>
  </h3>
{/snippet}

{#snippet tagBranch(parentId: string | null, depth: number, visible: boolean)}
  {#each tags.children(parentId) as tag (tag.id)}
    {@const key = `tagnode:${tag.id}`}
    {@const hasChildren = tags.children(tag.id).length > 0}
    {@const open = !collapsed.includes(key)}
    <!-- In a collapsed branch only the chain down to the active tag shows. -->
    {#if visible || [...tags.subtree(tag.id)].some((id) => isActive({ kind: 'tag', id }))}
      <div class="cat" style:padding-left="{depth * 14}px">
        {#if hasChildren}
          <button
            class="chev"
            aria-expanded={open}
            aria-label={`${open ? 'Collapse' : 'Expand'} ${tag.name}`}
            onclick={() => toggle(key)}
          >
            <span class="chevron" class:open><Icon name="chevron" size={12} /></span>
          </button>
        {:else}
          <span class="chev-space"></span>
        {/if}
        <button
          class="item"
          class:active={isActive({ kind: 'tag', id: tag.id })}
          title={tags.path(tag.id)}
          onclick={() => onselect({ kind: 'tag', id: tag.id })}
        >
          <span class="dot" style:background={tags.colorOf(tag.id) ?? 'var(--text-faint)'}></span>
          <span class="label">{tag.name}</span>
          <span class="count">{tag.trackCount}</span>
        </button>
      </div>
    {/if}
    {#if hasChildren}
      {@render tagBranch(tag.id, depth + 1, visible && open)}
    {/if}
  {/each}
{/snippet}

{#snippet tagItems()}
  {@const sectionOpen = !collapsed.includes('tags')}
  {@render tagBranch(null, 0, sectionOpen)}
  {#if tags.loaded && tags.list.length === 0 && sectionOpen}
    <div class="item empty">
      No tags yet
      <button class="link" onclick={onmanagetags}>Manage tags</button>
    </div>
  {/if}
{/snippet}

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
          <img
            src={artwork(account.avatarUrl, 'large')}
            alt=""
            draggable="false"
            onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')}
            onload={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = '')}
          />
        {:else}
          <span class="avatar"><Icon name="user" size={16} /></span>
        {/if}
        <span class="name" title={account.username}>{account.username}</span>
        <button class="icon" title="Log out" aria-label="Log out" onclick={onlogout}>
          <Icon name="logout" size={15} />
        </button>
      </div>
    {:else}
      <button class="login" onclick={() => onlogin()} disabled={loggingIn}>
        <Icon name="login" size={15} />
        {loggingIn ? 'Waiting for login…' : 'Log in to SoundCloud'}
      </button>
    {/if}

    {#if profile}
      <div class="browsing">
        <span title={profile}>Viewing <strong>{profile}</strong></span>
        <button
          class="icon"
          title="Back to your library"
          aria-label="Back to your library"
          onclick={() => onbrowse(null)}
        >
          <Icon name="x" size={13} />
        </button>
      </div>
    {/if}
    <form
      class="browse"
      onsubmit={submitSearch}
      title="Search SoundCloud (Enter), or paste a soundcloud.com link"
    >
      <Icon name="search" size={13} />
      <input bind:value={searchInput} placeholder="Search SoundCloud or paste a link…" spellcheck="false" />
    </form>
  </div>

  <div class="sections">
    {#if lastSearch}
      <button
        class="item"
        class:active={isActive({ kind: 'search', query: lastSearch })}
        title="Results of the last search"
        onclick={() => onselect({ kind: 'search', query: lastSearch })}
      >
        <Icon name="search" size={14} />
        <span class="label">“{lastSearch}”</span>
      </button>
    {/if}

    {@render heading('library', 'Library')}
    {#if shown('library', { kind: 'library' })}
      <button
        class="item"
        class:active={isActive({ kind: 'library' })}
        onclick={() => onselect({ kind: 'library' })}
      >
        <Icon name="disc" size={14} />
        <span class="label">All tracks</span>
        {#if libraryCount != null}<span class="count">{libraryCount}</span>{/if}
      </button>
    {/if}
    {#if shown('library', { kind: 'notHeard' })}
      <button
        class="item"
        class:active={isActive({ kind: 'notHeard' })}
        onclick={() => onselect({ kind: 'notHeard' })}
      >
        <Icon name="dot" size={14} />
        <span class="label">Not heard yet</span>
        {#if notHeardCount != null}<span class="count">{notHeardCount}</span>{/if}
      </button>
    {/if}
    {#if shown('library', { kind: 'untagged' })}
      <button
        class="item"
        class:active={isActive({ kind: 'untagged' })}
        onclick={() => onselect({ kind: 'untagged' })}
      >
        <Icon name="tag" size={14} />
        <span class="label">Untagged</span>
        {#if untaggedCount != null}<span class="count">{untaggedCount}</span>{/if}
      </button>
    {/if}

    {@render heading('tags', 'Tags')}
    {@render tagItems()}

    {#if account || profile || savedAccount}
      {@render heading(
        'soundcloud',
        'SoundCloud',
        savedAccount
          ? `${savedAccount}'s likes and playlists as last imported into your library`
          : 'Live from SoundCloud',
        savedAccount ? 'saved' : undefined,
      )}
      {#if feedUnseen !== null && shown('soundcloud', { kind: 'feed' })}
        <button
          class="item"
          class:active={isActive({ kind: 'feed' })}
          title="New tracks from the accounts you follow"
          onclick={() => onselect({ kind: 'feed' })}
        >
          <Icon name="inbox" size={14} />
          <span class="label">Feed</span>
          {#if feedUnseen > 0}<span class="count new" title={`${feedUnseen} not seen yet`}>{feedUnseen}</span
            >{/if}
        </button>
      {/if}
      {#if shown('soundcloud', { kind: 'likes' })}
        <button
          class="item"
          class:active={isActive({ kind: 'likes' })}
          onclick={() => onselect({ kind: 'likes' })}
        >
          <Icon name="heart" size={14} />
          <span class="label">Likes</span>
          {#if likesCount != null}<span class="count">{likesCount}</span>{/if}
        </button>
      {/if}

      {#if ownPlaylists.length > 0}
        {@render heading('own-playlists', profile ? 'Playlists' : 'Your playlists')}
        {#each ownPlaylists as p (p.id)}
          {#if shown('own-playlists', { kind: 'playlist', id: p.id })}
            {@render playlistItem(p)}
          {/if}
        {/each}
      {/if}
      {#if likedPlaylists.length > 0}
        {@render heading('liked-playlists', 'Liked playlists')}
        {#each likedPlaylists as p (p.id)}
          {#if shown('liked-playlists', { kind: 'playlist', id: p.id })}
            {@render playlistItem(p)}
          {/if}
        {/each}
      {/if}
    {/if}

    {@render crates()}
  </div>

  <div class="footer">
    <button class="footer-item" class:active={jobsOpen} onclick={onjobs}>
      <Icon name="activity" size={14} />
      <span class="label">Jobs</span>
      {#if activeJobs > 0}
        <span class="busy" title={`${activeJobs} running or waiting`}>
          <span class="spinner"></span>{activeJobs}
        </span>
      {/if}
    </button>
    <button class="footer-item" onclick={onlog}>
      <Icon name="list" size={14} />
      <span class="label">Log</span>
      {#if unseenLogErrors > 0}
        <span class="errors" title={`${unseenLogErrors} new errors`}>{unseenLogErrors}</span>
      {/if}
    </button>
    <button class="footer-item" onclick={onsettings}>
      <Icon name="settings" size={14} />
      <span class="label">Settings</span>
    </button>
  </div>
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
  .sections > h3:first-child {
    margin-top: 4px;
  }
  h3 {
    margin: 16px 10px 6px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-faint);
  }
  .toggle {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    padding: 0;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    text-transform: inherit;
    letter-spacing: inherit;
    text-align: left;
    cursor: pointer;
  }
  .toggle:hover {
    color: var(--text-dim);
  }
  .chevron {
    display: flex;
    transition: transform 0.12s;
  }
  .chevron.open {
    transform: rotate(90deg);
  }
  .saved {
    margin-left: 6px;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--bg-elev-2);
    font-size: 9px;
    font-weight: 500;
    letter-spacing: 0.04em;
  }
  .item,
  .footer-item {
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
  .footer-item:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  .item.empty {
    cursor: default;
  }
  .item.empty {
    color: var(--text-faint);
  }
  .item.empty:hover {
    background: none;
    color: var(--text-faint);
  }
  .item.empty {
    justify-content: space-between;
  }
  .link {
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
  .cat {
    display: flex;
    align-items: center;
  }
  .cat .item {
    flex: 1;
    min-width: 0;
    gap: 8px;
    padding-left: 4px;
  }
  .chev {
    display: flex;
    padding: 4px;
    border: none;
    background: none;
    color: var(--text-faint);
    cursor: pointer;
  }
  .chev:hover {
    color: var(--text);
  }
  .chev-space {
    flex: none;
    width: 20px;
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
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
  .count.new {
    padding: 0 6px;
    border-radius: 8px;
    background: var(--accent);
    color: #fff;
    font-weight: 600;
  }
  .footer {
    border-top: 1px solid var(--border);
    padding: 6px 0;
  }
  .footer-item {
    border-radius: 0;
    padding: 8px 18px;
    font-size: 12px;
  }
  .footer-item.active {
    color: var(--accent);
  }
  .busy {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--accent);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .errors {
    min-width: 16px;
    padding: 0 5px;
    border-radius: 8px;
    background: var(--danger);
    color: #fff;
    font-size: 10px;
    line-height: 16px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
  .spinner {
    width: 10px;
    height: 10px;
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
