<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Account, PlaylistRow, Playlists } from '@scdj/types';
  import Artwork from './Artwork.svelte';
  import Icon, { type IconName } from './Icon.svelte';
  import SidebarHeading from './SidebarHeading.svelte';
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
  <SidebarHeading {label} {title} {badge} open={!collapsed.includes(key)} ontoggle={() => toggle(key)} />
{/snippet}

<!-- `section`: the category it hides with, if any. -->
{#snippet item(
  section: string | null,
  v: View,
  icon: IconName,
  label: string,
  count: number | null,
  title?: string,
)}
  {#if section === null || shown(section, v)}
    <button class="nav-item" class:active={isActive(v)} {title} onclick={() => onselect(v)}>
      <Icon name={icon} size={14} />
      <span class="label">{label}</span>
      {#if count !== null}<span class="count">{count}</span>{/if}
    </button>
  {/if}
{/snippet}

{#snippet tagBranch(parentId: string | null, depth: number, visible: boolean)}
  {#each tags.children(parentId) as tag (tag.id)}
    {@const key = `tagnode:${tag.id}`}
    {@const hasChildren = tags.children(tag.id).length > 0}
    {@const open = !collapsed.includes(key)}
    <!-- In a collapsed branch only the chain down to the active tag shows. -->
    {#if visible || (view.kind === 'tag' && tags.isInside(view.id, tag.id))}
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
          class="nav-item"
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
    <div class="nav-item empty">
      No tags yet
      <button class="link-btn" onclick={onmanagetags}>Manage tags</button>
    </div>
  {/if}
{/snippet}

{#snippet playlistItem(section: string, p: PlaylistRow)}
  {@render item(
    section,
    { kind: 'playlist', id: p.id },
    p.setType ? 'disc' : 'list',
    p.title,
    p.trackCount,
    p.owner ? `${p.title} — ${p.owner}` : p.title,
  )}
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
          <Artwork url={account.avatarUrl} size="large" />
        {:else}
          <span class="avatar"><Icon name="user" size={16} /></span>
        {/if}
        <span class="name" title={account.username}>{account.username}</span>
        <button class="icon-btn" title="Log out" aria-label="Log out" onclick={onlogout}>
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
          class="icon-btn"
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
      {@render item(
        null,
        { kind: 'search', query: lastSearch },
        'search',
        `“${lastSearch}”`,
        null,
        'Results of the last search',
      )}
    {/if}

    {@render heading('library', 'Library')}
    {@render item('library', { kind: 'library' }, 'disc', 'All tracks', libraryCount)}
    {@render item('library', { kind: 'notHeard' }, 'dot', 'Not heard yet', notHeardCount)}
    {@render item('library', { kind: 'untagged' }, 'tag', 'Untagged', untaggedCount)}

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
          class="nav-item"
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
      {@render item('soundcloud', { kind: 'likes' }, 'heart', 'Likes', likesCount)}

      {#if ownPlaylists.length > 0}
        {@render heading('own-playlists', profile ? 'Playlists' : 'Your playlists')}
        {#each ownPlaylists as p (p.id)}
          {@render playlistItem('own-playlists', p)}
        {/each}
      {/if}
      {#if likedPlaylists.length > 0}
        {@render heading('liked-playlists', 'Liked playlists')}
        {#each likedPlaylists as p (p.id)}
          {@render playlistItem('liked-playlists', p)}
        {/each}
      {/if}
    {/if}

    {@render crates()}
  </div>

  <div class="footer">
    <button class="nav-item footer-item" class:active={jobsOpen} onclick={onjobs}>
      <Icon name="activity" size={14} />
      <span class="label">Jobs</span>
      {#if activeJobs > 0}
        <span class="busy" title={`${activeJobs} running or waiting`}>
          <span class="spinner"></span>{activeJobs}
        </span>
      {/if}
    </button>
    <button class="nav-item footer-item" onclick={onlog}>
      <Icon name="list" size={14} />
      <span class="label">Log</span>
      {#if unseenLogErrors > 0}
        <span class="errors" title={`${unseenLogErrors} new errors`}>{unseenLogErrors}</span>
      {/if}
    </button>
    <button class="nav-item footer-item" onclick={onsettings}>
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
  .who :global(img),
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
  .sections > :global(h3:first-child) {
    margin-top: 4px;
  }
  :global(.chevron) {
    display: flex;
    transition: transform 0.12s;
  }
  :global(.chevron.open) {
    transform: rotate(90deg);
  }
  :global(.nav-item) {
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
  :global(.nav-item:hover) {
    background: var(--bg-hover);
    color: var(--text);
  }
  /* Shared with the Crates section, which is rendered in here. */
  :global(.nav-item.empty) {
    justify-content: space-between;
    cursor: default;
  }
  :global(.nav-item.empty),
  :global(.nav-item.empty:hover) {
    background: none;
    color: var(--text-faint);
  }
  .cat {
    display: flex;
    align-items: center;
  }
  .cat .nav-item {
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
  :global(.nav-item.active) {
    background: var(--accent-soft);
    color: var(--accent);
  }
  :global(.nav-item .label) {
    flex: 1;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  :global(.nav-item .count) {
    font-size: 11px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .nav-item .count.new {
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
  }
</style>
