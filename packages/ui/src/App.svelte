<script lang="ts">
  // The whole ScDJ app. It talks to the backend only through `ScdjBackend`, so the same
  // component runs in the desktop app now and in the web frontend later (PLAN.md Phase 10).
  import { onMount } from 'svelte';
  import { errorMessage, type ScdjBackend, type Unsubscribe } from '@scdj/backend';
  import type { Account, LoginProgress, PlaybackState, Playlists, TrackRow } from '@scdj/types';
  import Icon from './Icon.svelte';
  import PlayerBar from './PlayerBar.svelte';
  import Sidebar from './Sidebar.svelte';
  import Toasts from './Toasts.svelte';
  import TrackTable from './TrackTable.svelte';
  import Welcome from './Welcome.svelte';
  import { megabytes } from './format';
  import { notify } from './toasts.svelte';
  import type { DownloadState, View } from './types';

  let { backend }: { backend: ScdjBackend } = $props();
  let desktop = $derived(backend.desktop);
  const DOWNLOAD_DIR_KEY = 'scdj.downloadDir';

  // Session
  let account = $state<Account | null>(null);
  let sessionChecked = $state(false);
  let profile = $state<string | null>(null);
  let loggingIn = $state(false);
  let loginMessage = $state<string | null>(null);

  // Library
  let view = $state<View>({ kind: 'likes' });
  let likes = $state<TrackRow[] | null>(null);
  let playlists = $state<Playlists | null>(null);
  let playlistTracks = $state<Record<number, TrackRow[]>>({});
  let loadingView = $state(false);
  let loadError = $state<string | null>(null);
  let search = $state('');
  let selectedId = $state<number | null>(null);
  let searchInput: HTMLInputElement | undefined = $state();

  // Playback and downloads
  let playback = $state<PlaybackState>({
    status: 'idle',
    trackId: null,
    positionMs: 0,
    durationMs: null,
    stream: null,
    previewOnly: false,
    error: null,
  });
  let nowPlaying = $state<TrackRow | null>(null);
  let downloads = $state<Record<number, DownloadState>>({});
  let downloadDir = $state<string | null>(null);

  let hasLibrary = $derived(account !== null || profile !== null);
  let currentTracks = $derived(view.kind === 'likes' ? likes : (playlistTracks[view.id] ?? null));
  let filtered = $derived(filterTracks(currentTracks ?? [], search));
  let currentPlaylist = $derived.by(() => {
    if (view.kind !== 'playlist') return undefined;
    const id = view.id;
    return [...(playlists?.own ?? []), ...(playlists?.liked ?? [])].find((p) => p.id === id);
  });
  let heading = $derived(view.kind === 'likes' ? 'Likes' : (currentPlaylist?.title ?? 'Playlist'));
  let subheading = $derived.by(() => {
    if (!currentTracks) return '';
    const count = search ? `${filtered.length} of ${currentTracks.length}` : `${currentTracks.length}`;
    const owner = currentPlaylist?.owner ? ` · by ${currentPlaylist.owner}` : '';
    return `${count} tracks${owner}`;
  });

  function filterTracks(tracks: TrackRow[], query: string): TrackRow[] {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length === 0) return tracks;
    return tracks.filter((t) => {
      const text = `${t.title} ${t.artist} ${t.genre ?? ''}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
  }

  function describeLogin(progress: LoginProgress): string {
    switch (progress.step) {
      case 'searching':
        return 'Looking for your SoundCloud login in your browser…';
      case 'browserOpened':
        return 'Opened soundcloud.com in your browser. Log in there (in Firefox or a Firefox-based browser) and ScDJ continues automatically. Already logged in? Reload the page.';
      case 'browserOpenFailed':
        return `Couldn't open your browser (${progress.error}). Open soundcloud.com and log in there.`;
    }
  }

  // ---- Library ----

  async function loadLibrary() {
    view = { kind: 'likes' };
    likes = null;
    playlists = null;
    playlistTracks = {};
    loadError = null;
    search = '';
    if (!hasLibrary) return;
    const who = profile ?? undefined;
    const [likesResult, playlistsResult] = await Promise.allSettled([
      backend.loadLikes(who),
      backend.loadPlaylists(who),
    ]);
    if (who !== (profile ?? undefined)) return; // switched meanwhile
    if (likesResult.status === 'fulfilled') {
      likes = likesResult.value;
    } else {
      loadError = errorMessage(likesResult.reason);
    }
    if (playlistsResult.status === 'fulfilled') {
      playlists = playlistsResult.value;
    } else {
      notify('error', `Couldn't load playlists: ${errorMessage(playlistsResult.reason)}`);
    }
  }

  async function selectView(next: View) {
    view = next;
    search = '';
    loadError = null;
    if (next.kind === 'playlist' && !playlistTracks[next.id]) {
      loadingView = true;
      try {
        playlistTracks[next.id] = await backend.loadPlaylistTracks(next.id);
      } catch (e) {
        loadError = errorMessage(e);
      } finally {
        loadingView = false;
      }
    }
  }

  async function refresh() {
    if (view.kind === 'likes') {
      await loadLibrary();
    } else {
      const id = view.id;
      delete playlistTracks[id];
      await selectView({ kind: 'playlist', id });
    }
  }

  // ---- Session ----

  async function login() {
    loggingIn = true;
    loginMessage = null;
    try {
      const state = await backend.login();
      account = state.account;
      profile = null;
      if (account) notify('success', `Logged in as ${account.username}.`);
      await loadLibrary();
    } catch (e) {
      notify('error', `Login failed: ${errorMessage(e)}`);
    } finally {
      loggingIn = false;
      loginMessage = null;
    }
  }

  async function logout() {
    try {
      await backend.logout();
    } catch (e) {
      notify('error', errorMessage(e));
    }
    account = null;
    profile = null;
    await loadLibrary();
  }

  async function browse(who: string | null) {
    profile = who;
    await loadLibrary();
  }

  // ---- Playback ----

  async function play(track: TrackRow) {
    if (track.unavailable) {
      notify('info', 'This track is deleted or private on SoundCloud.');
      return;
    }
    nowPlaying = track;
    selectedId = track.id;
    try {
      playback = await backend.play(track.id);
    } catch (e) {
      notify('error', `Can't play “${track.title}”: ${errorMessage(e)}`);
    }
  }

  async function toggle() {
    try {
      if (playback.status === 'playing') {
        playback = await backend.pause();
      } else if (playback.status === 'paused') {
        playback = await backend.resume();
      } else {
        const track = filtered.find((t) => t.id === selectedId) ?? nowPlaying ?? filtered[0];
        if (track) await play(track);
      }
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  async function stop() {
    playback = await backend.stop();
  }

  // ---- Downloads ----

  async function download(track: TrackRow) {
    const desktop = backend.desktop;
    if (!desktop || downloads[track.id]) return;
    downloads[track.id] = { done: 0, total: null };
    try {
      const result = await desktop.download(track.id, downloadDir ?? undefined);
      const quality = result.lossless === true ? ', lossless' : result.lossless === false ? ', lossy' : '';
      notify('success', `Saved “${track.title}” (${result.format.toUpperCase()}${quality}, ${megabytes(result.size)}).`, [
        { label: 'Show in folder', run: () => void desktop.showInFolder(result.path) },
      ]);
    } catch (e) {
      const link = track.purchaseUrl;
      notify(
        'error',
        errorMessage(e),
        link ? [{ label: track.purchaseTitle ?? 'Get it', run: () => void desktop.openUrl(link) }] : [],
      );
    } finally {
      delete downloads[track.id];
    }
  }

  async function changeDownloadDir() {
    const desktop = backend.desktop;
    if (!desktop) return;
    const picked = await desktop.pickFolder(downloadDir ?? undefined);
    if (picked) {
      downloadDir = picked;
      try {
        localStorage.setItem(DOWNLOAD_DIR_KEY, picked);
      } catch {
        // Not persisted; fine for this session.
      }
    }
  }

  function openUrl(url: string) {
    void desktop?.openUrl(url);
  }

  // ---- Keyboard ----

  function onKeydown(e: KeyboardEvent) {
    const target = e.target as HTMLElement | null;
    const typing = target?.tagName === 'INPUT' || target?.tagName === 'TEXTAREA';
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      return;
    }
    if (typing) {
      if (e.key === 'Escape') {
        search = '';
        target?.blur();
      }
      return;
    }
    const index = filtered.findIndex((t) => t.id === selectedId);
    switch (e.key) {
      case ' ':
        e.preventDefault();
        void toggle();
        break;
      case 'ArrowDown':
        e.preventDefault();
        if (filtered.length) selectedId = filtered[Math.min(filtered.length - 1, index + 1)].id;
        break;
      case 'ArrowUp':
        e.preventDefault();
        if (filtered.length) selectedId = filtered[Math.max(0, index - 1)].id;
        break;
      case 'Enter': {
        const track = filtered[index];
        if (track) void play(track);
        break;
      }
    }
  }

  onMount(() => {
    const desktop = backend.desktop;
    const subscriptions: Promise<Unsubscribe>[] = [
      backend.onPlayback((state) => (playback = state)),
      backend.onLoginProgress((progress) => (loginMessage = describeLogin(progress))),
    ];
    if (desktop) {
      subscriptions.push(
        desktop.onDownloadProgress((p) => {
          if (downloads[p.trackId]) downloads[p.trackId] = { done: p.done, total: p.total };
        }),
      );
    }

    (async () => {
      if (desktop) {
        let saved: string | null = null;
        try {
          saved = localStorage.getItem(DOWNLOAD_DIR_KEY);
        } catch {
          saved = null;
        }
        downloadDir = saved ?? (await desktop.defaultDownloadDir());
      }
      try {
        const state = await backend.sessionState();
        account = state.account;
        if (state.problem) notify('error', state.problem);
      } catch (e) {
        notify('error', `Couldn't check the session: ${errorMessage(e)}`);
      }
      sessionChecked = true;
      playback = await backend.playbackState();
      if (account) await loadLibrary();
    })();

    return () => subscriptions.forEach((s) => s.then((unsubscribe) => unsubscribe()));
  });
</script>

<svelte:window onkeydown={onKeydown} />

<div class="app">
  <div class="body">
    <Sidebar
      {account}
      {profile}
      {playlists}
      {view}
      likesCount={likes?.length ?? null}
      {loggingIn}
      {downloadDir}
      onselect={selectView}
      onlogin={login}
      onlogout={logout}
      onbrowse={browse}
      onchangedir={desktop ? changeDownloadDir : undefined}
    />

    <main>
      {#if loggingIn && loginMessage && hasLibrary}
        <div class="banner">{loginMessage}</div>
      {/if}

      {#if !sessionChecked}
        <div class="center"><span class="spinner"></span></div>
      {:else if !hasLibrary}
        <Welcome {loggingIn} {loginMessage} onlogin={login} onbrowse={(p) => browse(p)} />
      {:else}
        <header>
          <div class="titles">
            <h1>{heading}</h1>
            <span class="sub">{subheading}</span>
          </div>
          <label class="search">
            <Icon name="search" size={14} />
            <input bind:this={searchInput} bind:value={search} placeholder="Filter (Ctrl+F)" spellcheck="false" />
            {#if search}
              <button class="clear" aria-label="Clear filter" onclick={() => (search = '')}>
                <Icon name="x" size={13} />
              </button>
            {/if}
          </label>
          <button class="icon" title="Reload from SoundCloud" aria-label="Reload" onclick={refresh}>
            <Icon name="refresh" size={16} />
          </button>
        </header>

        <section class="content">
          {#if loadError && !currentTracks}
            <div class="center message">
              <p>{loadError}</p>
              <button class="button" onclick={refresh}>Try again</button>
            </div>
          {:else if currentTracks === null || loadingView}
            <div class="center"><span class="spinner"></span><span class="loading">Loading from SoundCloud…</span></div>
          {:else if currentTracks.length === 0}
            <div class="center message"><p>Nothing here yet.</p></div>
          {:else if filtered.length === 0}
            <div class="center message"><p>No tracks match “{search}”.</p></div>
          {:else}
            <TrackTable
              tracks={filtered}
              showLikedAt={view.kind === 'likes'}
              bind:selectedId
              currentId={playback.trackId}
              status={playback.status}
              canDownload={!!desktop}
              {downloads}
              onplay={play}
              ondownload={download}
              onopen={desktop ? openUrl : undefined}
            />
          {/if}
        </section>
      {/if}
    </main>
  </div>

  <PlayerBar
    {playback}
    track={nowPlaying}
    ontoggle={toggle}
    onstop={stop}
    onopen={desktop ? openUrl : undefined}
  />
  <Toasts />
</div>

<style>
  .app {
    height: 100vh;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  main {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .banner {
    padding: 10px 20px;
    background: var(--accent-soft);
    color: var(--accent);
    border-bottom: 1px solid var(--border);
  }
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
    color: var(--text-dim);
    font-size: 12px;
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
  .icon:hover,
  .clear:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .content {
    flex: 1;
    min-height: 0;
  }
  .center {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
  }
  .message p {
    margin: 0;
    color: var(--text-dim);
    max-width: 520px;
    text-align: center;
    line-height: 1.5;
    user-select: text;
  }
  .loading {
    color: var(--text-dim);
  }
  .button {
    padding: 7px 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    cursor: pointer;
  }
  .spinner {
    width: 22px;
    height: 22px;
    border: 3px solid var(--accent-soft);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
