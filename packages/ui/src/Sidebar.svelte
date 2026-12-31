<script lang="ts">
  import type { PlaylistRow } from '@scdj/types';
  import type { AppState } from './app/appState.svelte';
  import Artwork from './Artwork.svelte';
  import CrateTree from './CrateTree.svelte';
  import { byTitle } from './format';
  import Icon, { type IconName } from './Icon.svelte';
  import SidebarHeading from './SidebarHeading.svelte';
  import { tags } from './tags.svelte';
  import type { View } from './types';

  let { app }: { app: AppState } = $props();
  // svelte-ignore state_referenced_locally
  const { session, library, views, feed, sc, ui } = app;

  /** Set when likes and playlists come from the library: the imported account's name. */
  let savedAccount = $derived(library.fromLibrary ? library.linkedAccount?.username : undefined);
  let collapsed = $derived(ui.sidebarCollapsed);
  let searchInput = $state('');

  let ownPlaylists = $derived([...(views.playlists?.own ?? [])].sort(byTitle));
  let likedPlaylists = $derived([...(views.playlists?.liked ?? [])].sort(byTitle));

  /** Items of a collapsed category stay hidden, except the one you are on. */
  function shown(key: string, v: View): boolean {
    return !collapsed.includes(key) || isActive(v);
  }

  function isActive(v: View): boolean {
    const { view } = views;
    if (v.kind === 'playlist' || v.kind === 'tag') {
      return view.kind === v.kind && v.id === (view as typeof v).id;
    }
    return v.kind === view.kind;
  }

  function submitSearch(e: SubmitEvent) {
    e.preventDefault();
    const value = searchInput.trim();
    if (value) {
      void sc.runSearch(value);
      searchInput = '';
    }
  }
</script>

{#snippet heading(key: string, label: string, title?: string, badge?: string)}
  <SidebarHeading
    {label}
    {title}
    {badge}
    open={!collapsed.includes(key)}
    ontoggle={() => ui.toggleCollapsed(key)}
  />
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
    <button class="nav-item" class:active={isActive(v)} {title} onclick={() => views.selectView(v)}>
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
    {#if visible || (views.view.kind === 'tag' && tags.isInside(views.view.id, tag.id))}
      <div class="cat" style:padding-left="{depth * 14}px">
        {#if hasChildren}
          <button
            class="chev"
            aria-expanded={open}
            aria-label={`${open ? 'Collapse' : 'Expand'} ${tag.name}`}
            onclick={() => ui.toggleCollapsed(key)}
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
          onclick={() => views.selectView({ kind: 'tag', id: tag.id })}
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
      <button class="link-btn" onclick={() => ui.openSettings('tags')}>Manage tags</button>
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
    {#if session.account}
      {@const { avatarUrl, username } = session.account}
      <div class="who">
        {#if avatarUrl}
          <Artwork url={avatarUrl} size="large" />
        {:else}
          <span class="avatar"><Icon name="user" size={16} /></span>
        {/if}
        <span class="name" title={username}>{username}</span>
        <button class="icon-btn" title="Log out" aria-label="Log out" onclick={() => session.logout()}>
          <Icon name="logout" size={15} />
        </button>
      </div>
    {:else}
      <button class="login" onclick={() => (session.showWelcome = true)} disabled={session.loggingIn}>
        <Icon name="login" size={15} />
        {session.loggingIn ? 'Waiting for login…' : 'Log in to SoundCloud'}
      </button>
    {/if}

    {#if session.profile}
      <div class="browsing">
        <span title={session.profile}>Viewing <strong>{session.profile}</strong></span>
        <button
          class="icon-btn"
          title="Back to your library"
          aria-label="Back to your library"
          onclick={() => session.browse(null)}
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
    {#if sc.lastSearch}
      {@render item(
        null,
        { kind: 'search', query: sc.lastSearch },
        'search',
        `“${sc.lastSearch}”`,
        null,
        'Results of the last search',
      )}
    {/if}

    {@render heading('library', 'Library')}
    {@render item('library', { kind: 'library' }, 'disc', 'All tracks', library.libraryTotal)}
    {@render item('library', { kind: 'notHeard' }, 'dot', 'Not heard yet', library.notHeardTotal)}
    {@render item('library', { kind: 'untagged' }, 'tag', 'Untagged', library.untaggedTotal)}

    {@render heading('tags', 'Tags')}
    {@render tagItems()}

    {#if session.account || session.profile || savedAccount}
      {@render heading(
        'soundcloud',
        'SoundCloud',
        savedAccount
          ? `${savedAccount}'s likes and playlists as last imported into your library`
          : 'Live from SoundCloud',
        savedAccount ? 'saved' : undefined,
      )}
      {#if library.fromLibrary && shown('soundcloud', { kind: 'feed' })}
        <button
          class="nav-item"
          class:active={isActive({ kind: 'feed' })}
          title="New tracks from the accounts you follow"
          onclick={() => views.selectView({ kind: 'feed' })}
        >
          <Icon name="inbox" size={14} />
          <span class="label">Feed</span>
          {#if feed.feedUnseen > 0}<span class="count new" title={`${feed.feedUnseen} not seen yet`}
              >{feed.feedUnseen}</span
            >{/if}
        </button>
      {/if}
      {@render item('soundcloud', { kind: 'likes' }, 'heart', 'Likes', views.likes?.length ?? null)}

      {#if ownPlaylists.length > 0}
        {@render heading('own-playlists', session.profile ? 'Playlists' : 'Your playlists')}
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

    <CrateTree {app} />
  </div>

  <div class="footer">
    {#if app.desktop}
      <button
        class="nav-item footer-item"
        class:active={isActive({ kind: 'exports' })}
        title="Export lists to a folder, and sync the saved exports for new tracks"
        onclick={() => views.selectView({ kind: 'exports' })}
      >
        <Icon name="folder" size={14} />
        <span class="label">Exports</span>
      </button>
    {/if}
    <button class="nav-item footer-item" class:on={ui.showJobs} onclick={() => (ui.showJobs = !ui.showJobs)}>
      <Icon name="activity" size={14} />
      <span class="label">Jobs</span>
      {#if ui.activeJobs > 0}
        <span class="busy" title={`${ui.activeJobs} running or waiting`}>
          <span class="spinner"></span>{ui.activeJobs}
        </span>
      {/if}
    </button>
    <button class="nav-item footer-item" onclick={() => ui.openLog()}>
      <Icon name="list" size={14} />
      <span class="label">Log</span>
      {#if ui.unseenLogErrors > 0}
        <span class="errors" title={`${ui.unseenLogErrors} new errors`}>{ui.unseenLogErrors}</span>
      {/if}
    </button>
    <button class="nav-item footer-item" onclick={() => ui.openSettings(null)}>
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
  /* The text lines up with the list above; a fill is as wide as there. */
  .footer-item {
    width: calc(100% - 16px);
    margin: 0 8px;
    padding: 8px 10px;
    font-size: 12px;
  }
  .footer-item.on {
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
