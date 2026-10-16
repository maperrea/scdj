<script lang="ts">
  // The whole ScDJ app. It talks to the backend only through `ScdjBackend`, so the same
  // component runs in the desktop app now and in the web frontend later (PLAN.md Phase 10).
  import { onMount, untrack } from 'svelte';
  import { SvelteMap, SvelteSet } from 'svelte/reactivity';
  import { errorMessage, type ScdjBackend, type Unsubscribe } from '@scdj/backend';
  import type {
    Account,
    AppSettings,
    LinkedAccount,
    LoginMethod,
    LoginProgress,
    Playability,
    LibraryScope,
    PlayRecorded,
    PlaybackState,
    PlaylistRow,
    Playlists,
    SearchResults,
    TagDto,
    TrackDetails,
    TrackFieldDto,
    TrackFieldsDto,
    TrackRow,
    TrackSortDto,
    TrackTagsDto,
    UserRow,
  } from '@scdj/types';
  import DetailPanel from './DetailPanel.svelte';
  import Icon from './Icon.svelte';
  import SearchLists from './SearchLists.svelte';
  import JobsDrawer from './JobsDrawer.svelte';
  import PlayerBar from './PlayerBar.svelte';
  import SettingsDialog from './SettingsDialog.svelte';
  import Sidebar from './Sidebar.svelte';
  import Toasts from './Toasts.svelte';
  import TrackTable from './TrackTable.svelte';
  import Welcome from './Welcome.svelte';
  import { megabytes, setImageSource } from './format';
  import { applyJobEvent, isActive, jobs, setJobs } from './jobs.svelte';
  import {
    actionFor,
    bindingFor,
    formatBinding,
    isArrowBinding,
    setOverrides,
    tagSlotFromEvent,
  } from './keybindings.svelte';
  import { PagedTracks, type PagedSource } from './pagedTracks.svelte';
  import { PlayQueue } from './queue.svelte';
  import { rangeIds } from './selection';
  import { tags } from './tags.svelte';
  import { notify } from './toasts.svelte';
  import { StableSorter } from './trackColumns';
  import { trackTable } from './trackTable.svelte';
  import type { DownloadState, EditTarget, View } from './types';

  let { backend }: { backend: ScdjBackend } = $props();
  let desktop = $derived(backend.desktop);
  // svelte-ignore state_referenced_locally
  setImageSource(backend.imageSrc);
  // svelte-ignore state_referenced_locally
  trackTable.attach(backend);

  // Session
  let account = $state<Account | null>(null);
  let sessionChecked = $state(false);
  let profile = $state<string | null>(null);
  let loggingIn = $state(false);
  let loginMessage = $state<string | null>(null);
  /** SoundCloud couldn't be reached when the session was checked. */
  let offline = $state(false);
  /** The welcome screen (login options) over the library, opened from the sidebar. */
  let showWelcome = $state(false);
  /** Set when the session is saved in a file because no system keychain is running. */
  let storageWarning = $state<string | null>(null);
  /** The session comes from the `SCDJ_SC_OAUTH_TOKEN` environment variable. */
  let sessionFromEnv = $state(false);

  // Local library (SQLite via scdj-core), loaded page by page
  /** Where a paged library list gets its rows (the scope is read when a request starts). */
  const pagedSource = (scope: () => LibraryScope | undefined): PagedSource => ({
    page: (query, offset, limit) => backend.libraryPage(offset, limit, query, scope()),
    count: (query) => backend.libraryCount(query, scope()),
    order: (query, sort) => backend.libraryOrder(query, scope(), sort),
    rows: (ids) => backend.libraryRows(ids),
  });
  const library = new PagedTracks(pagedSource(() => undefined));
  /**
   * The library's tracks never played ("Not heard yet"), as the play history was at
   * `notHeardMark`: tracks heard since stay listed, so paging doesn't shift under the queue.
   */
  const notHeard = new PagedTracks(pagedSource(() => notHeardScope()));
  /**
   * Library tracks without any tag, as tags were at `untaggedMark`: tracks tagged while it
   * is shown stay listed until it reloads, so paging doesn't shift.
   */
  const untagged = new PagedTracks(pagedSource(() => untaggedScope()));
  /**
   * Library tracks with one tag, or any tag of one category (the tag views). Like the
   * untagged view, rows stay listed when untagged until the list reloads.
   */
  const tagged = new PagedTracks(pagedSource(() => taggedScope));
  /** The scope `tagged` lists: set when the tag view opens, so pages in flight keep their own. */
  let taggedScope: LibraryScope = { kind: 'all' };
  const scopeOfView = (v: View): LibraryScope =>
    v.kind === 'tag'
      ? { kind: 'tag', tagId: v.id }
      : v.kind === 'tagCategory'
        ? { kind: 'tagCategory', categoryId: v.id }
        : { kind: 'all' };
  let untaggedMark = 0;
  const untaggedScope = (): LibraryScope => ({ kind: 'untagged', asOf: untaggedMark });
  /** Untagged right now (for the sidebar count). */
  const UNTAGGED_NOW: LibraryScope = { kind: 'untagged', asOf: null };
  let notHeardMark = 0;
  /** Tracks never played as of `notHeardMark` (unfiltered): what the view's count is out of. */
  let notHeardViewTotal = $state<number | null>(null);
  const notHeardScope = (): LibraryScope => ({ kind: 'notHeard', asOf: notHeardMark });
  /** All tracks in the local library (unfiltered). */
  let libraryTotal = $state<number | null>(null);
  /** All never-played tracks in the library (unfiltered). */
  let notHeardTotal = $state<number | null>(null);
  /** All untagged tracks in the library (unfiltered). */
  let untaggedTotal = $state<number | null>(null);
  /** The SoundCloud account the library belongs to (after the first import). */
  let linkedAccount = $state<LinkedAccount | null>(null);
  /** Likes and playlists come from the library (works offline), except while browsing a profile. */
  let fromLibrary = $derived(profile === null && linkedAccount !== null);

  // SoundCloud
  let view = $state<View>({ kind: 'likes' });
  let likes = $state<TrackRow[] | null>(null);
  let playlists = $state<Playlists | null>(null);
  let playlistTracks = $state<Record<number, TrackRow[]>>({});
  /** The feed as loaded (seen tracks stay listed until it's loaded again). */
  let feed = $state<TrackRow[] | null>(null);
  /** List seen feed tracks too, not only new ones. */
  let feedAll = $state(false);
  /** Feed tracks not seen yet (for the sidebar). */
  let feedUnseen = $state(0);
  let loadingView = $state(false);
  let loadError = $state<string | null>(null);
  let search = $state('');
  /** The focused row (the detail panel's track); `selectedIds` holds the whole selection. */
  let selectedId = $state<number | null>(null);
  let selectedIds = $state.raw<ReadonlySet<number>>(new Set());
  /** Where a Shift-selection starts. */
  let anchorId = $state<number | null>(null);

  // SoundCloud search (the sidebar's search field) and playlists opened from it
  let scSearch = $state<SearchResults | null>(null);
  let lastSearch = $state<string | null>(null);
  let searchTab = $state<'tracks' | 'people' | 'playlists'>('tracks');
  let loadingMoreTracks = $state(false);
  const remoteTracks = $state<Record<number, TrackRow[]>>({});

  // Detail panel: the selected track, or the playing one when nothing is selected.
  let detailsOpen = $state(true);
  let details = $state<TrackDetails | null>(null);
  /** Bumped when the library changed, so the panel reloads. */
  let detailsVersion = $state(0);
  let detailTrack = $derived.by((): TrackRow | null => {
    const selected = filtered.find((t): t is TrackRow => t !== null && t.id === selectedId);
    return selected ?? nowPlaying;
  });
  /** The tracks the selection stands for (loaded rows of the list shown), else the detail panel's track. */
  let tagTargets = $derived.by((): TrackRow[] => {
    const rows = selectedIds.size ? filtered.filter((t): t is TrackRow => !!t && selectedIds.has(t.id)) : [];
    return rows.length ? rows : detailTrack ? [detailTrack] : [];
  });
  let detailsRequest = 0;
  // The focused row is always part of the selection.
  $effect(() => {
    const id = selectedId;
    untrack(() => {
      if (id === null) selectedIds = new Set();
      else if (!selectedIds.has(id)) selectedIds = new Set([id]);
      if (id !== null && !selectedIds.has(anchorId ?? -1)) anchorId = id;
    });
  });
  // Another view keeps the focused row (it stays the detail panel's track) as the whole selection.
  $effect(() => {
    void viewKey;
    untrack(() => {
      selectedIds = selectedId === null ? new Set() : new Set([selectedId]);
      anchorId = selectedId;
    });
  });
  $effect(() => {
    const id = detailTrack?.id;
    void detailsVersion;
    if (!detailsOpen || id === undefined) return;
    const request = ++detailsRequest;
    details = null;
    backend
      .trackDetails(id)
      .then((d) => {
        if (request === detailsRequest) details = d;
      })
      .catch(() => {
        if (request === detailsRequest) details = noDetails(id);
      });
  });

  function noDetails(id: number): TrackDetails {
    return {
      id,
      uploader: null,
      uploaderUrl: null,
      tags: [],
      label: null,
      released: null,
      uploadedAt: null,
      description: null,
      bpm: null,
      plays: null,
      likes: null,
      likedAt: null,
      inLibrary: false,
      playlists: [],
    };
  }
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
    drmOnly: false,
  });
  let nowPlaying = $state<TrackRow | null>(null);
  // Waveforms of the tracks played this session (`null`: none), by track id.
  const waveforms = new SvelteMap<number, number[] | null>();
  let waveform = $derived(playback.trackId === null ? null : (waveforms.get(playback.trackId) ?? null));
  // Tracks whose waveform request failed (offline, server error); they're asked again on
  // their next play.
  const waveformFailed = new Set<number>();
  // The track to get the waveform of: once playing has started (it has loaded the full
  // track by then; a failed or DRM-only play never gets here) and not for a preview (the
  // bar hides it). A primitive, so the effect below only runs when it changes, not with
  // every playback event.
  let waveformTrack = $derived(
    playback.trackId !== null &&
      (playback.status === 'playing' || playback.status === 'paused' || playback.status === 'ended') &&
      !playback.previewOnly
      ? playback.trackId
      : null,
  );

  $effect(() => {
    const id = waveformTrack;
    if (id === null) return;
    untrack(() => {
      if (waveforms.has(id) && !waveformFailed.has(id)) return;
      waveformFailed.delete(id);
      // Remember the miss at once, so the same track isn't asked for again while loading.
      waveforms.set(id, null);
      backend
        .waveform(id)
        .then((samples) => waveforms.set(id, samples))
        .catch(() => waveformFailed.add(id));
    });
  });
  /** Downloads asked for, until their job ends (so a double click starts only one). */
  const requestedDownloads = new SvelteSet<number>();
  /** Download progress by track id, from the download jobs. */
  let downloads = $derived.by(() => {
    const progress: Record<number, DownloadState> = {};
    for (const id of requestedDownloads) progress[id] = { done: 0, total: null };
    for (const job of jobs.items) {
      if (job.kind === 'download' && job.trackId !== null && isActive(job)) {
        progress[job.trackId] = { done: job.done ?? 0, total: job.total };
      }
    }
    return progress;
  });

  // Background jobs (imports, syncs, downloads)
  let showJobs = $state(false);
  let activeJobs = $derived(jobs.items.filter(isActive).length);

  // Settings (stored in the library, shared with the CLI)
  let settings = $state<AppSettings | null>(null);
  let showSettings = $state(false);
  /** The settings section to scroll to when the dialog opens. */
  let settingsSection = $state<'tags' | null>(null);
  function openSettings(section: 'tags' | null) {
    settingsSection = section;
    showSettings = true;
  }
  let sidebarCollapsed = $state<string[]>([]);
  // Set once the user toggled a category, so the saved settings arriving late don't overwrite that.
  let sidebarTouched = false;
  // Saves go one after the other, so a fast double toggle can't write the older list last.
  let sidebarSave: Promise<void> = Promise.resolve();

  let hasSoundCloud = $derived(account !== null || profile !== null || linkedAccount !== null);
  let hasLibrary = $derived(hasSoundCloud || (libraryTotal ?? 0) > 0);
  /** The paged list of a library view (the library or its never-played tracks). */
  let paged = $derived(
    view.kind === 'notHeard'
      ? notHeard
      : view.kind === 'untagged'
        ? untagged
        : view.kind === 'tag' || view.kind === 'tagCategory'
          ? tagged
          : library,
  );
  let isPaged = $derived(
    view.kind === 'library' ||
      view.kind === 'notHeard' ||
      view.kind === 'untagged' ||
      view.kind === 'tag' ||
      view.kind === 'tagCategory',
  );
  /** The tag or category a tag view shows, from the store (so renames show live). */
  let tagViewTag = $derived(view.kind === 'tag' ? tags.tagById(view.id) : undefined);
  let tagViewCategory = $derived.by(() => {
    if (view.kind === 'tag') return tags.categoryOf(view.id);
    const id = view.kind === 'tagCategory' ? view.id : null;
    return tags.categories.find((c) => c.id === id);
  });
  /** The list shown; `null` while it loads. Library rows may be `null` until their page loads. */
  let currentTracks = $derived.by((): (TrackRow | null)[] | null => {
    switch (view.kind) {
      case 'library':
      case 'notHeard':
      case 'untagged':
      case 'tag':
      case 'tagCategory':
        return paged.count === null ? null : paged.rows;
      case 'likes':
        return likes;
      case 'feed':
        return feed;
      case 'playlist':
        return playlistTracks[view.id] ?? null;
      case 'search':
        return scSearch?.tracks ?? null;
      case 'remotePlaylist':
        return remoteTracks[view.id] ?? null;
    }
  });
  // The library filters in the database; SoundCloud lists filter here.
  const sorter = new StableSorter();
  /** Counts reloads of the shown list, which sort its rows anew. */
  let reloads = $state(0);
  const sortVersion = () => `${viewKey}|${reloads}`;
  let filtered = $derived(
    isPaged
      ? (currentTracks ?? [])
      : sorter.apply(
          filterTracks((currentTracks ?? []) as TrackRow[], search),
          trackTable.sort,
          sortVersion(),
        ),
  );
  let viewError = $derived(isPaged ? paged.error : loadError);
  let viewKey = $derived(
    view.kind === 'playlist'
      ? `playlist-${view.id}`
      : view.kind === 'remotePlaylist'
        ? `remote-${view.id}`
        : view.kind === 'search'
          ? `search-${view.query}`
          : view.kind === 'tag' || view.kind === 'tagCategory'
            ? `${view.kind}-${view.id}`
            : view.kind,
  );
  /** The list comes live from SoundCloud (not from the library). */
  let liveView = $derived(
    view.kind === 'search' || view.kind === 'remotePlaylist' || (!isPaged && !fromLibrary),
  );
  let currentPlaylist = $derived.by(() => {
    if (view.kind !== 'playlist') return undefined;
    const id = view.id;
    return [...(playlists?.own ?? []), ...(playlists?.liked ?? [])].find((p) => p.id === id);
  });
  let heading = $derived(
    view.kind === 'library'
      ? 'All tracks'
      : view.kind === 'notHeard'
        ? 'Not heard yet'
        : view.kind === 'untagged'
          ? 'Untagged'
          : view.kind === 'tag' || view.kind === 'tagCategory'
            ? tagViewTag
              ? `${tagViewCategory?.name} › ${tagViewTag.name}`
              : (tagViewCategory?.name ?? 'Tag')
            : view.kind === 'likes'
              ? 'Likes'
              : view.kind === 'feed'
                ? 'Feed'
                : view.kind === 'search'
                  ? `Search: “${view.query}”`
                  : view.kind === 'remotePlaylist'
                    ? view.title
                    : (currentPlaylist?.title ?? 'Playlist'),
  );
  /** Listed feed tracks not seen yet (what "Mark all as seen" marks). */
  let unseenListed = $derived(
    view.kind === 'feed' ? (filtered as TrackRow[]).filter((t) => t.feed && !t.feed.seen) : [],
  );
  let subheading = $derived.by(() => {
    if (isPaged) {
      if (paged.count === null) return '';
      const total =
        view.kind === 'notHeard'
          ? notHeardViewTotal
          : view.kind === 'untagged'
            ? untaggedTotal
            : view.kind === 'tag'
              ? (tagViewTag?.trackCount ?? null)
              : view.kind === 'tagCategory'
                ? (tagViewCategory?.trackCount ?? null)
                : libraryTotal;
      return search && total !== null ? `${paged.count} of ${total} tracks` : `${paged.count} tracks`;
    }
    if (!currentTracks) return '';
    const count = search ? `${filtered.length} of ${currentTracks.length}` : `${currentTracks.length}`;
    if (view.kind === 'feed') {
      return `${count} tracks · ${feedUnseen} not seen yet`;
    }
    if (view.kind === 'search' && scSearch) {
      const more = scSearch.moreTracks ? '+' : '';
      return `${count}${more} tracks · ${scSearch.users.length} people · ${scSearch.playlists.length} playlists`;
    }
    const playlistOwner = view.kind === 'remotePlaylist' ? view.owner : currentPlaylist?.owner;
    const owner = playlistOwner ? ` · by ${playlistOwner}` : '';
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
      case 'windowOpened':
        return 'Log in in the window that opened; ScDJ continues automatically. Close the window to cancel.';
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
    likes = null;
    playlists = null;
    playlistTracks = {};
    feed = null;
    loadError = null;
    search = '';
    if (!hasSoundCloud || (offline && !fromLibrary && profile === null)) {
      // Nothing to show from SoundCloud (or it can't be reached and nothing was
      // imported yet): the local library, if it has tracks.
      if ((libraryTotal ?? 0) > 0) await selectView({ kind: 'library' });
      return;
    }
    view = { kind: 'likes' };
    if (!(await loadSoundCloudLists())) return; // switched meanwhile
    if (!profile) await restoreLastView();
  }

  /** Loads the likes and playlists shown in the sidebar: from the library or live.
   *  `false` if the profile changed meanwhile (the result was dropped). */
  async function loadSoundCloudLists(): Promise<boolean> {
    const who = profile ?? undefined;
    const mirror = fromLibrary;
    const likesPromise = mirror ? backend.libraryLikes() : backend.loadLikes(who);
    const playlistsPromise = mirror ? backend.libraryPlaylists() : backend.loadPlaylists(who);
    const [likesResult, playlistsResult] = await Promise.allSettled([likesPromise, playlistsPromise]);
    if (who !== (profile ?? undefined)) return false;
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
    return true;
  }

  /** Goes back to the view of the last session, if it still exists. */
  async function restoreLastView() {
    const last = settings?.lastView;
    if (!last || last === 'likes') return;
    if (last === 'library' || last === 'notHeard' || last === 'untagged') {
      await selectView({ kind: last });
      return;
    }
    if (last.startsWith('tag:') || last.startsWith('tagCategory:')) {
      if (!tags.loaded) {
        const before = view;
        await tags.load(backend);
        // You went somewhere else while the tags loaded.
        if (view !== before) return;
      }
      const id = last.slice(last.indexOf(':') + 1);
      if (last.startsWith('tag:')) {
        if (tags.tagById(id)) await selectView({ kind: 'tag', id });
      } else if (tags.categories.some((c) => c.id === id)) {
        await selectView({ kind: 'tagCategory', id });
      }
      return;
    }
    // `inbox`: the feed's earlier name.
    if (last === 'feed' || last === 'inbox') {
      if (fromLibrary) await selectView({ kind: 'feed' });
      return;
    }
    const id = Number(last.replace(/^playlist:/, ''));
    const known = [...(playlists?.own ?? []), ...(playlists?.liked ?? [])].some((p) => p.id === id);
    if (last.startsWith('playlist:') && known) await selectView({ kind: 'playlist', id });
  }

  /** `library`, `notHeard`, `likes`, `feed`, `playlist:<id>`, `tag:<id>`, or `tagCategory:<id>`: how the last view is remembered. */
  function viewName(v: View): string {
    return v.kind === 'playlist' || v.kind === 'tag' || v.kind === 'tagCategory'
      ? `${v.kind}:${v.id}`
      : v.kind;
  }

  async function selectView(next: View) {
    showWelcome = false;
    view = next;
    search = '';
    loadError = null;
    // Remember your own views only, not those of a profile being browsed or a search.
    if (!profile && next.kind !== 'search' && next.kind !== 'remotePlaylist') {
      void backend.setLastView(viewName(next)).catch(() => {});
    }
    if (
      next.kind === 'library' ||
      next.kind === 'notHeard' ||
      next.kind === 'untagged' ||
      next.kind === 'tag' ||
      next.kind === 'tagCategory'
    ) {
      await reloadLibrary();
    } else if (next.kind === 'feed') {
      await loadFeed();
    } else if (next.kind === 'search') {
      if (scSearch === null || lastSearch !== next.query) await runSearch(next.query);
    } else if (next.kind === 'remotePlaylist' && !remoteTracks[next.id]) {
      loadingView = true;
      try {
        remoteTracks[next.id] = await backend.loadPlaylistTracks(next.id);
      } catch (e) {
        loadError = errorMessage(e);
      } finally {
        loadingView = false;
      }
    } else if (next.kind === 'playlist' && !playlistTracks[next.id]) {
      loadingView = true;
      try {
        playlistTracks[next.id] = await (fromLibrary
          ? backend.libraryPlaylistTracks(next.id)
          : backend.loadPlaylistTracks(next.id));
      } catch (e) {
        loadError = errorMessage(e);
      } finally {
        loadingView = false;
      }
    }
  }

  // ---- SoundCloud search ----

  /** Searches SoundCloud, or opens what a pasted link points to. */
  async function runSearch(query: string) {
    showWelcome = false;
    view = { kind: 'search', query };
    search = '';
    loadError = null;
    // A link to a profile or playlist opens it instead; the previous search stays.
    const previous = { results: scSearch, query: lastSearch };
    scSearch = null;
    lastSearch = query;
    try {
      const results = await backend.searchSoundCloud(query);
      if (view.kind !== 'search' || view.query !== query) return; // searched again meanwhile
      if (
        (results.resolved === 'user' && results.users[0]) ||
        (results.resolved === 'playlist' && results.playlists[0])
      ) {
        scSearch = previous.results;
        lastSearch = previous.query;
        if (results.resolved === 'user') await openUser(results.users[0]);
        else await openPlaylist(results.playlists[0]);
        return;
      }
      scSearch = results;
      searchTab =
        results.tracks.length || results.resolved
          ? 'tracks'
          : results.users.length
            ? 'people'
            : results.playlists.length
              ? 'playlists'
              : 'tracks';
    } catch (e) {
      if (view.kind === 'search' && view.query === query) {
        loadError = errorMessage(e);
        scSearch = { tracks: [], moreTracks: false, users: [], playlists: [], resolved: null };
      }
    }
  }

  async function moreSearchTracks() {
    if (!scSearch || view.kind !== 'search' || loadingMoreTracks) return;
    const query = view.query;
    loadingMoreTracks = true;
    try {
      const page = await backend.searchMoreTracks(query, scSearch.tracks.length);
      if (scSearch && view.kind === 'search' && view.query === query) {
        const known = new Set(scSearch.tracks.map((t) => t.id));
        scSearch = {
          ...scSearch,
          tracks: [...scSearch.tracks, ...page.tracks.filter((t) => !known.has(t.id))],
          moreTracks: page.more,
        };
      }
    } catch (e) {
      notify('error', `Couldn't load more tracks: ${errorMessage(e)}`);
    } finally {
      loadingMoreTracks = false;
    }
  }

  /** Browses a profile found by a search. */
  async function openUser(user: UserRow) {
    const url = user.permalinkUrl ?? user.username;
    await browse(url.replace(/^https:\/\/soundcloud\.com\//, ''));
  }

  async function openPlaylist(playlist: PlaylistRow) {
    await selectView({
      kind: 'remotePlaylist',
      id: playlist.id,
      title: playlist.title,
      owner: playlist.owner,
    });
  }

  // ---- Import into the library ----

  let importing = $state(false);
  /** The import waiting or running, if any (its progress shows as a banner). */
  let importJob = $derived(jobs.items.findLast((j) => j.kind === 'import' && isActive(j)));
  let importMessage = $derived.by(() => {
    if (!importJob) return null;
    if (importJob.status === 'queued') return 'Import: waiting for the running sync to finish…';
    return `${importJob.title}: ${importJob.step ?? 'starting…'}`;
  });
  /** Whose likes an import brings in: the profile being browsed, else the logged-in account. */
  let importTarget = $derived(profile ?? account?.username ?? linkedAccount?.username ?? null);

  async function importLibrary() {
    if (importing) return;
    importing = true;
    try {
      // Without a login, update the imported account through its public profile.
      const who = profile ?? (account ? undefined : (linkedAccount?.permalinkUrl ?? undefined));
      const r = await backend.importLibrary(who);
      if (!r) return; // cancelled
      notify('success', r.changed ? `Imported ${r.account}: ${r.changes}.` : `${r.account} is up to date.`);
      if (r.changed) await refreshAfterImport();
    } catch (e) {
      notify('error', `Import failed: ${errorMessage(e)}`);
    } finally {
      importing = false;
    }
  }

  /** Shows what an import changed: the library, and the sidebar if it lists the library. */
  async function refreshAfterImport() {
    reloads++;
    detailsVersion++;
    await loadLinkedAccount();
    await reloadLibrary();
    if (!fromLibrary) return;
    const current = view;
    playlistTracks = {};
    await loadSoundCloudLists();
    if (current.kind === 'playlist') await selectView(current);
    if (current.kind === 'feed' && view.kind === 'feed') await loadFeed();
  }

  async function loadLinkedAccount() {
    try {
      const info = await backend.libraryInfo();
      linkedAccount = info.account;
      feedUnseen = info.feedUnseen;
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
  }

  /** Reloads the library's list (the "Not heard yet" or "Untagged" one when that is shown) and the counts. */
  async function reloadLibrary() {
    // The list resets first (its synchronous part clears the rows), so a switch between
    // tag views never shows the old rows under the new header while the counts load.
    const reset = resetPaged(search);
    await Promise.all([loadLibraryCounts(), reset]);
  }

  /** Reloads the "Not heard yet" list as of now. */
  async function resetNotHeard(query: string) {
    try {
      notHeardMark = await backend.playHistoryMark();
      notHeardViewTotal = await backend.libraryCount(undefined, notHeardScope());
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
    await notHeard.reset(query, trackTable.sort);
  }

  /** Reloads the "Untagged" list as of now. */
  async function resetUntagged(query: string) {
    try {
      untaggedMark = await backend.tagMark();
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
    await untagged.reset(query, trackTable.sort);
  }

  async function resetPaged(query: string) {
    if (view.kind === 'notHeard') await resetNotHeard(query);
    else if (view.kind === 'untagged') await resetUntagged(query);
    else if (view.kind === 'tag' || view.kind === 'tagCategory') {
      taggedScope = scopeOfView(view);
      await tagged.reset(query, trackTable.sort);
    } else await library.reset(query, trackTable.sort);
  }

  async function loadLibraryCounts() {
    try {
      libraryTotal = await backend.libraryCount();
      notHeardTotal = await backend.libraryCount(undefined, { kind: 'notHeard', asOf: null });
      untaggedTotal = await backend.libraryCount(undefined, UNTAGGED_NOW);
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
  }

  // Filtering the library runs in the database; wait until typing pauses.
  let libraryFilterTimer: ReturnType<typeof setTimeout> | undefined;
  let lastLibraryQuery = '';
  $effect(() => {
    const query = search;
    if (!isPaged || query === lastLibraryQuery) return;
    clearTimeout(libraryFilterTimer);
    libraryFilterTimer = setTimeout(() => {
      lastLibraryQuery = query;
      void resetPaged(query);
    }, 200);
  });

  async function refresh() {
    reloads++;
    if (isPaged) {
      await reloadLibrary();
    } else if (view.kind === 'likes') {
      await loadLibrary();
    } else if (view.kind === 'feed') {
      await loadFeed();
    } else if (view.kind === 'search') {
      await runSearch(view.query);
    } else if (view.kind === 'remotePlaylist') {
      const current = view;
      delete remoteTracks[current.id];
      await selectView(current);
    } else if (view.kind === 'playlist') {
      const id = view.id;
      delete playlistTracks[id];
      await selectView({ kind: 'playlist', id });
    }
  }

  // ---- Feed ----

  async function loadFeed() {
    const all = feedAll;
    loadingView = true;
    try {
      const rows = await backend.libraryFeed(all);
      if (all === feedAll) feed = rows;
    } catch (e) {
      loadError = errorMessage(e);
    } finally {
      loadingView = false;
    }
  }

  async function showAllFeed(all: boolean) {
    if (feedAll === all) return;
    feedAll = all;
    feed = null;
    await loadFeed();
  }

  /** Marks feed tracks seen (or new again); they stay listed until the feed reloads. */
  async function markSeen(tracks: TrackRow[], seen: boolean) {
    const ids = new Set(tracks.filter((t) => t.feed && t.feed.seen !== seen).map((t) => t.id));
    if (ids.size === 0) return;
    const mark = (t: TrackRow) => (ids.has(t.id) && t.feed ? { ...t, feed: { ...t.feed, seen } } : t);
    if (feed) feed = feed.map(mark);
    if (nowPlaying) nowPlaying = mark(nowPlaying);
    try {
      feedUnseen = await backend.setFeedSeen([...ids], seen);
    } catch (e) {
      notify('error', `Couldn't update the feed: ${errorMessage(e)}`);
    }
  }

  /** Puts a track that's only in the feed into the library. */
  async function addToLibrary(track: TrackRow) {
    try {
      libraryTotal = await backend.addToLibrary([track.id]);
      void refreshNotHeardCount();
      const added = (t: TrackRow) => (t.id === track.id ? { ...t, inLibrary: true } : t);
      if (feed) feed = feed.map(added);
      if (scSearch) scSearch = { ...scSearch, tracks: scSearch.tracks.map(added) };
      for (const [id, rows] of Object.entries(remoteTracks)) remoteTracks[Number(id)] = rows.map(added);
      if (nowPlaying) nowPlaying = added(nowPlaying);
      notify('success', `Added “${track.title}” to the library.`);
    } catch (e) {
      notify('error', `Couldn't add “${track.title}” to the library: ${errorMessage(e)}`);
    }
  }

  async function setKeybindings(bindings: Record<string, string>) {
    try {
      settings = await backend.setKeybindings(bindings);
      setOverrides(settings.keybindings);
    } catch (e) {
      notify('error', `Couldn't save the shortcuts: ${errorMessage(e)}`);
      throw e; // the settings dialog puts the old shortcuts back
    }
  }

  async function setFeedAddsToLibrary(enabled: boolean) {
    try {
      settings = await backend.setFeedAddsToLibrary(enabled);
    } catch (e) {
      notify('error', `Couldn't save the setting: ${errorMessage(e)}`);
    }
  }

  // ---- Session ----

  async function login(method: LoginMethod) {
    loggingIn = true;
    loginMessage = null;
    try {
      const state = await backend.login(method);
      account = state.account;
      storageWarning = state.storageWarning;
      sessionFromEnv = state.fromEnv;
      profile = null;
      if (account) {
        showWelcome = false;
        offline = false;
        notify('success', `Logged in as ${account.username}.`);
      }
      if (storageWarning) notify('warning', storageWarning);
      await loadLibrary();
    } catch (e) {
      notify('error', `Login failed: ${errorMessage(e)}`);
    } finally {
      loggingIn = false;
      loginMessage = null;
    }
  }

  async function checkSession() {
    try {
      const state = await backend.sessionState();
      account = state.account;
      storageWarning = state.storageWarning;
      sessionFromEnv = state.fromEnv;
      offline = state.offline;
      if (state.offline) {
        notify(
          'info',
          "Can't reach SoundCloud. Showing your library; playing and updating need a connection.",
        );
      } else if (state.problem) {
        notify('error', state.problem);
      }
    } catch (e) {
      notify('error', `Couldn't check the session: ${errorMessage(e)}`);
    }
  }

  async function logout() {
    try {
      await backend.logout();
    } catch (e) {
      notify('error', errorMessage(e));
    }
    account = null;
    storageWarning = null;
    sessionFromEnv = false;
    profile = null;
    await loadLibrary();
  }

  async function browse(who: string | null) {
    showWelcome = false;
    profile = who;
    await loadLibrary();
  }

  // ---- Playback ----

  // The play queue: what the next/previous keys and the end of a track move through.
  const queue = new PlayQueue();
  /** The track the queue is at (the one it last played). */
  let queueTrackId: number | null = null;
  /** Counts plays, so a next/previous that waited for rows doesn't override a newer play. */
  let playRequest = 0;
  /** The latest play that got its answer; an event of an older play is stale. */
  let settledRequest = 0;
  /** Tracks whose end already moved on, whose preload was asked, and failures in a row. */
  let advancedFor: number | null = null;
  let preloadedFor: number | null = null;
  let failedInARow = 0;
  const MAX_FAILURES_IN_A_ROW = 5;

  /** Identifies the list shown, for the queue (library lists are by their loaded query). */
  function listKey(): string {
    const order = trackTable.sortId;
    if (view.kind === 'notHeard') return `notHeard|${notHeardMark}|${paged.query}|${order}`;
    if (view.kind === 'tag' || view.kind === 'tagCategory') return `${viewKey}|${paged.query}|${order}`;
    return isPaged ? `${view.kind}|${paged.query}|${order}` : `${viewKey}|${search}|${order}`;
  }

  /** Makes the queue the list shown, at `track`; `false` if the track isn't in it. */
  function queueFromView(track: TrackRow | null): boolean {
    const index = track ? filtered.findIndex((t) => t?.id === track.id) : -1;
    if (track && index < 0) return false;
    const key = listKey();
    if (isPaged) {
      // The queue's own copy may be out of date (the library changed meanwhile).
      // The queue matches what is on screen: same snapshot of the play history.
      const scope: LibraryScope | undefined =
        view.kind === 'notHeard'
          ? notHeardScope()
          : view.kind === 'untagged'
            ? untaggedScope()
            : view.kind === 'tag' || view.kind === 'tagCategory'
              ? taggedScope
              : undefined;
      // ...and in the order shown, from the same snapshot.
      if (queue.matches(key) && (!track || queue.loadedRow(index)?.id === track.id)) {
        queue.moveTo(index);
      } else {
        queue.setLibrary(
          key,
          pagedSource(() => scope),
          paged.query,
          paged.sort,
          paged.order,
          index,
        );
      }
    } else {
      queue.setRows(key, filtered as TrackRow[], index);
    }
    return true;
  }

  async function play(track: TrackRow, fromQueue = false) {
    if (track.unavailable) {
      notify('info', 'This track is deleted or private on SoundCloud.');
      return;
    }
    const request = ++playRequest;
    advancedFor = null;
    preloadedFor = null;
    if (!fromQueue) {
      failedInARow = 0;
      // A track from outside the shown list (e.g. the playing one) leaves no queue.
      if (!queueFromView(track)) queue.clear();
    }
    queueTrackId = track.id;
    nowPlaying = track;
    // The selection follows the playing track in the list it is queued from.
    if (!fromQueue || queue.matches(listKey())) selectedId = track.id;
    if (track.feed && !track.feed.seen) void markSeen([track], true);
    try {
      playback = await backend.play(track.id);
      settledRequest = request;
    } catch (e) {
      settledRequest = request;
      // The error event came first: it says whether this track is DRM-only.
      const drmOnly = playback.trackId === track.id && playback.status === 'error' && playback.drmOnly;
      if (fromQueue && drmOnly && request === playRequest) {
        // Skipping DRM-only tracks while previewing is routine: no toast for each.
        queue.markUnplayable(track.id);
        if (++failedInARow >= MAX_FAILURES_IN_A_ROW) {
          notify('info', `Stopped skipping after ${MAX_FAILURES_IN_A_ROW} tracks that can't be played.`);
        } else {
          void playNext(true);
        }
      } else {
        notify('error', `Can't play “${track.title}”: ${errorMessage(e)}`);
      }
    }
  }

  /** Plays the next track of the queue (built from the shown list if there is none). */
  async function playNext(auto = false) {
    // Moving on by itself needs a queue that holds the track that was playing.
    if (queue.index < 0 && (auto || !queueFromView(filtered.find((t) => t?.id === selectedId) ?? null))) {
      return;
    }
    const request = playRequest;
    const track = await queue.next();
    if (track && request === playRequest) await play(track, true);
  }

  /** Plays the previous track; after the first seconds of a track it restarts it instead. */
  async function playPrevious() {
    const active = playback.status === 'playing' || playback.status === 'paused';
    if (active && playback.positionMs > RESTART_AFTER_MS) {
      void seek(0);
      return;
    }
    if (queue.index < 0 && !queueFromView(filtered.find((t) => t?.id === selectedId) ?? null)) return;
    const request = playRequest;
    const track = await queue.previous();
    if (request !== playRequest) return;
    if (track) await play(track, true);
    else if (active) void seek(0);
  }

  async function toggle() {
    try {
      if (playback.status === 'playing') {
        playback = await backend.pause();
      } else if (playback.status === 'paused') {
        playback = await backend.resume();
      } else {
        const track =
          filtered.find((t) => t?.id === selectedId) ?? nowPlaying ?? filtered.find((t) => t !== null);
        if (track) await play(track);
      }
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  let seekCount = 0;
  /** A track played longer than this restarts on "previous" instead of going back. */
  const RESTART_AFTER_MS = 3000;
  const SKIP_INTRO_MS = 60_000;

  /** Jumps by `deltaMs` (negative: back), within the track. Only while a track is loaded. */
  function seekBy(deltaMs: number) {
    seekTo(playback.positionMs + deltaMs);
  }

  function seekTo(positionMs: number) {
    if (playback.status !== 'playing' && playback.status !== 'paused') return;
    const end = playback.durationMs ?? Infinity;
    void seek(Math.round(Math.min(Math.max(positionMs, 0), end)));
  }

  async function seek(positionMs: number) {
    // Show the jump right away; the next playback event confirms it. Further seeks
    // (arrow-key repeats) start from this position.
    const mine = ++seekCount;
    playback = { ...playback, positionMs };
    try {
      const result = await backend.seek(positionMs);
      // An older answer must not undo the position of a newer seek.
      if (mine === seekCount) playback = result;
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  async function stop() {
    playRequest++;
    playback = await backend.stop();
  }

  // ---- Volume ----

  let volume = $state(100);
  let muted = $state(false);
  // Set once the user changed them, so the saved settings arriving late don't overwrite that.
  let volumeTouched = false;
  let mutedTouched = false;
  // Dragging the slider sends about one change per 50 ms, and always the final value.
  const VOLUME_INTERVAL_MS = 50;
  let volumePending: number | null = null;
  let volumeSentAt = 0;
  let volumeTimer: ReturnType<typeof setTimeout> | undefined;

  function sendVolume() {
    volumeTimer = undefined;
    if (volumePending === null) return;
    const value = volumePending;
    volumePending = null;
    volumeSentAt = Date.now();
    void backend.setVolume(value);
  }

  function setVolume(value: number) {
    volumeTouched = true;
    volume = value;
    if (muted) void setMuted(false); // moving the slider unmutes
    volumePending = value;
    if (volumeTimer !== undefined) return;
    const wait = VOLUME_INTERVAL_MS - (Date.now() - volumeSentAt);
    if (wait <= 0) sendVolume();
    else volumeTimer = setTimeout(sendVolume, wait);
  }

  async function setMuted(next: boolean) {
    const before = muted;
    mutedTouched = true;
    muted = next;
    try {
      await backend.setMuted(next);
    } catch (e) {
      if (muted === next) muted = before;
      notify('error', `Couldn't change the sound: ${errorMessage(e)}`);
    }
  }

  // ---- Downloads ----

  async function download(track: TrackRow) {
    const desktop = backend.desktop;
    if (!desktop || downloads[track.id]) return;
    requestedDownloads.add(track.id);
    try {
      const result = await desktop.download(track.id);
      if (!result) return; // cancelled
      const quality = result.lossless === true ? ', lossless' : result.lossless === false ? ', lossy' : '';
      notify(
        'success',
        `Saved “${track.title}” (${result.format.toUpperCase()}${quality}, ${megabytes(result.size)}).`,
        [{ label: 'Show in folder', run: () => void desktop.showInFolder(result.path) }],
      );
    } catch (e) {
      const link = track.purchaseUrl;
      notify('error', errorMessage(e), link ? [{ label: 'Open link', run: () => openUrl(link) }] : []);
    } finally {
      requestedDownloads.delete(track.id);
    }
  }

  function openUrl(url: string) {
    desktop?.openUrl(url).catch((e) => notify('error', `Couldn't open ${url}: ${errorMessage(e)}`));
  }

  // ---- Jobs ----

  async function cancelJob(id: number) {
    try {
      await backend.cancelJob(id);
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  async function clearFinishedJobs() {
    try {
      await backend.clearFinishedJobs();
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  // ---- Keyboard ----

  /** Where typing enters text (not a slider, checkbox or button, which keep the hotkeys). */
  function isTextEntry(target: HTMLElement | null): boolean {
    if (!target) return false;
    if (target.tagName === 'TEXTAREA' || target.isContentEditable) return true;
    if (target.tagName !== 'INPUT') return false;
    const type = (target as HTMLInputElement).type;
    return !['range', 'checkbox', 'radio', 'button', 'submit', 'reset', 'color', 'file'].includes(type);
  }

  function onKeydown(e: KeyboardEvent) {
    if (showSettings) return; // the dialog handles its own keys
    const target = e.target as HTMLElement | null;
    const typing = isTextEntry(target);
    const action = actionFor(e);
    // Only a Ctrl/Alt combination may reach the search box from a text field.
    if (action === 'focusSearch' && /(^|\+)(Ctrl|Alt)\+/.test(bindingFor(action))) {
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
    if (e.defaultPrevented) return;
    // The number keys toggle the active category's tags (the physical keys, any layout).
    const slot = tagSlotFromEvent(e);
    if (slot !== null) {
      if (!e.repeat && tagSlot(slot)) e.preventDefault();
      return;
    }
    if (e.key === 'Escape' && selectedIds.size > 1) {
      selectedIds = new Set(selectedId === null ? [] : [selectedId]);
      anchorId = selectedId;
      return;
    }
    if (!action) return;
    if (action === 'focusSearch') {
      e.preventDefault();
      searchInput?.focus();
      return;
    }
    // Sliders keep all their arrow keys.
    if (isArrowBinding(bindingFor(action)) && target?.matches('[role="slider"], input[type="range"]')) return;
    const duration = playback.durationMs;
    const index = filtered.findIndex((t) => t?.id === selectedId);
    // Rows of the library that haven't loaded yet can't be selected.
    const select = (i: number) => focusRow(filtered[i]);
    switch (action) {
      case 'seekBack':
        seekBy(-10_000);
        break;
      case 'seekForward':
        seekBy(10_000);
        break;
      case 'seekBackLong':
        seekBy(-30_000);
        break;
      case 'seekForwardLong':
        seekBy(30_000);
        break;
      case 'jump25':
        if (duration) seekTo(duration / 4);
        break;
      case 'jump50':
        if (duration) seekTo(duration / 2);
        break;
      case 'jump75':
        if (duration) seekTo((duration * 3) / 4);
        break;
      case 'skipIntro':
        if (duration && duration > SKIP_INTRO_MS) seekTo(SKIP_INTRO_MS);
        break;
      case 'next':
        void playNext();
        break;
      case 'previous':
        void playPrevious();
        break;
      case 'playPause':
        void toggle();
        break;
      case 'selectNext':
        if (filtered.length) select(Math.min(filtered.length - 1, index + 1));
        break;
      case 'selectPrevious':
        if (filtered.length) select(Math.max(0, index - 1));
        break;
      case 'extendSelectionDown':
        extendSelection(1);
        break;
      case 'extendSelectionUp':
        extendSelection(-1);
        break;
      case 'selectAll':
        selectAll();
        break;
      case 'nextTagCategory':
        switchTagCategory(1);
        break;
      case 'previousTagCategory':
        switchTagCategory(-1);
        break;
      case 'toggleDetails':
        detailsOpen = !detailsOpen;
        break;
      case 'playSelected': {
        const track = filtered[index];
        if (track) void play(track);
        break;
      }
      case 'editTrack': {
        const track = filtered[index];
        if (track && !track.unavailable) editing = { id: track.id, cell: 'title' };
        break;
      }
    }
    // Enter keeps working on a focused button.
    if (e.key !== 'Enter') e.preventDefault();
  }

  /** The queue's track ended: go on with the next one; or get the next one ready. */
  function advanceQueue(state: PlaybackState) {
    const id = state.trackId;
    if (id === null || id !== queueTrackId) return;
    if (state.status === 'playing') {
      failedInARow = 0;
      // The first time: get the next track ready, so it starts at once.
      if (preloadedFor !== id) {
        preloadedFor = id;
        void queue
          .peekNext()
          .then((next) => {
            if (next && queueTrackId === id && next.id !== id) return backend.preload(next.id);
          })
          .catch(() => {});
      }
      return;
    }
    // Only the end of a play that already got its answer counts.
    if (state.status !== 'ended' || advancedFor === id || settledRequest !== playRequest) return;
    advancedFor = id;
    void playNext(true);
  }

  function onPlayback(state: PlaybackState) {
    playback = state;
    if (state.trackId === null) return;
    advanceQueue(state);
    // Playing tells for sure what the DRM badge only guesses from the stream formats.
    if (state.status === 'error' && state.drmOnly) {
      setPlayability(state.trackId, 'drm');
    } else if (state.status === 'playing') {
      setPlayability(state.trackId, state.previewOnly ? 'preview' : 'full', 'drm');
    }
  }

  /** Updates a track's playability in every list (only where it is `only`, if given). */
  function setPlayability(trackId: number, playability: Playability, only?: Playability) {
    const update = <T extends TrackRow | null>(rows: T[]): T[] => {
      if (
        !rows.some(
          (t) => t?.id === trackId && t.playability !== playability && (!only || t.playability === only),
        )
      ) {
        return rows;
      }
      return rows.map((t) =>
        t?.id === trackId && (!only || t.playability === only) ? { ...t, playability } : t,
      );
    };
    if (likes) likes = update(likes);
    if (feed) feed = update(feed);
    for (const [id, rows] of Object.entries(playlistTracks)) {
      const updated = update(rows);
      if (updated !== rows) playlistTracks[Number(id)] = updated;
    }
    library.rows = update(library.rows);
    notHeard.rows = update(notHeard.rows);
    untagged.rows = update(untagged.rows);
    tagged.rows = update(tagged.rows);
    if (scSearch) {
      const tracks = update(scSearch.tracks);
      if (tracks !== scSearch.tracks) scSearch = { ...scSearch, tracks };
    }
    for (const [id, rows] of Object.entries(remoteTracks)) {
      const updated = update(rows);
      if (updated !== rows) remoteTracks[Number(id)] = updated;
    }
    if (nowPlaying?.id === trackId && (!only || nowPlaying.playability === only)) {
      nowPlaying = { ...nowPlaying, playability };
    }
  }

  /** Refreshes the sidebar counts a new track (or play) can change. */
  async function refreshNotHeardCount() {
    try {
      notHeardTotal = await backend.libraryCount(undefined, { kind: 'notHeard', asOf: null });
      untaggedTotal = await backend.libraryCount(undefined, UNTAGGED_NOW);
    } catch {
      // The count is refreshed again with the next reload.
    }
  }

  /**
   * Changes rows in place wherever they are listed (a play count, tags): lists are never
   * reloaded, as rows would shift under the queue while previewing.
   */
  function patchRows(changes: Map<number, Partial<TrackRow>>) {
    const patch = <T extends TrackRow | null>(rows: T[]): T[] =>
      rows.some((t) => t && changes.has(t.id))
        ? rows.map((t) => {
            const change = t && changes.get(t.id);
            return change ? { ...t, ...change } : t;
          })
        : rows;
    if (likes) likes = patch(likes);
    if (feed) feed = patch(feed);
    for (const [key, rows] of Object.entries(playlistTracks)) {
      const updated = patch(rows);
      if (updated !== rows) playlistTracks[Number(key)] = updated;
    }
    library.patchMany(changes);
    notHeard.patchMany(changes);
    untagged.patchMany(changes);
    tagged.patchMany(changes);
    queue.patchMany(changes);
    if (scSearch) {
      const tracks = patch(scSearch.tracks);
      if (tracks !== scSearch.tracks) scSearch = { ...scSearch, tracks };
    }
    for (const [key, rows] of Object.entries(remoteTracks)) {
      const updated = patch(rows);
      if (updated !== rows) remoteTracks[Number(key)] = updated;
    }
    const change = nowPlaying && changes.get(nowPlaying.id);
    if (nowPlaying && change) nowPlaying = { ...nowPlaying, ...change };
  }

  /** Shows a new play count wherever the track is listed. */
  function onPlayRecorded(recorded: PlayRecorded) {
    patchRows(
      new Map([[recorded.trackId, { playCount: recorded.playCount, lastPlayedAt: recorded.lastPlayedAt }]]),
    );
    void refreshNotHeardCount();
  }

  // ---- The user's own fields ----

  /** The cell being edited in the table. */
  let editing = $state<EditTarget | null>(null);
  // Another view: nothing is being edited.
  $effect(() => {
    void viewKey;
    untrack(() => (editing = null));
  });

  /** Edits run one after the other, like tag changes. */
  let editChain: Promise<void> = Promise.resolve();

  /** Sorts the list (`null`: its own order); the paged library lists load again in the new order. */
  function setSort(sort: TrackSortDto | null) {
    trackTable.setSort(sort);
  }
  // A changed sort (a click, the saved layout arriving, a hidden sorted column) loads the
  // shown paged list again in the new order; other lists sort in the UI.
  let appliedSort = trackTable.sortId;
  $effect(() => {
    const id = trackTable.sortId;
    untrack(() => {
      if (id === appliedSort) return;
      appliedSort = id;
      if (isPaged) void paged.reset(paged.query, trackTable.sort);
    });
  });

  /**
   * Sets a field of a track. Rating and colour of a row in a multi-selection go to the
   * whole selection; the others (energy too, which is typed) to that row only.
   */
  function editField(track: TrackRow, field: TrackFieldDto) {
    const wide = field.field === 'rating' || field.field === 'color';
    const rows =
      wide && selectedIds.size > 1 && selectedIds.has(track.id)
        ? filtered.filter((t): t is TrackRow => !!t && selectedIds.has(t.id))
        : [track];
    const ids = rows.filter((t) => !t.unavailable).map((t) => t.id);
    if (ids.length === 0) return;
    editChain = editChain.then(() => applyEdit(ids, field));
  }

  async function applyEdit(ids: number[], field: TrackFieldDto) {
    // Whether tracks outside the library are among them (editing adds those to it).
    const listed = new Map<number, TrackRow>();
    for (const t of filtered) if (t) listed.set(t.id, t);
    if (nowPlaying) listed.set(nowPlaying.id, listed.get(nowPlaying.id) ?? nowPlaying);
    const adds = ids.some((id) => listed.get(id)?.inLibrary === false);
    let result: TrackFieldsDto[];
    try {
      result = await backend.setTrackField(ids, field);
    } catch (e) {
      notify('error', `Couldn't save: ${errorMessage(e)}`, [], 'edit');
      await loadLibraryCounts(); // part of it may have been done
      return;
    }
    patchRows(new Map(result.map(({ id, ...fields }) => [id, fields])));
    if (adds) {
      detailsVersion++;
      await loadLibraryCounts();
    } else if (ids.includes(detailTrack?.id ?? -1)) {
      detailsVersion++; // the panel shows the BPM
    }
  }

  // ---- Tags ----

  // A tag view whose tag or category was deleted (in the tag manager) falls back to All tracks.
  $effect(() => {
    const current = view;
    const gone =
      (current.kind === 'tag' && !tags.tagById(current.id)) ||
      (current.kind === 'tagCategory' && !tags.categories.some((c) => c.id === current.id));
    if (gone) untrack(() => void selectView({ kind: 'library' }));
  });

  /** Tag changes run one after the other: each one reads the tracks' state the last one left. */
  let tagChain: Promise<void> = Promise.resolve();

  /** Tags the tracks with the tag, or removes it when they all have it. */
  function toggleTag(tag: TagDto, rows: TrackRow[] = tagTargets): Promise<void> {
    const ids = rows.filter((t) => !t.unavailable).map((t) => t.id);
    if (ids.length === 0) return Promise.resolve();
    tagChain = tagChain.then(() => applyTagToggle(tag, ids, rows));
    return tagChain;
  }

  async function applyTagToggle(tag: TagDto, ids: number[], asked: TrackRow[]) {
    // The state now, after earlier toggles: the rows asked for may be stale.
    const wanted = new Set(ids);
    const current = new Map<number, TrackRow>();
    for (const t of filtered) if (t && wanted.has(t.id)) current.set(t.id, t);
    if (nowPlaying && wanted.has(nowPlaying.id) && !current.has(nowPlaying.id)) {
      current.set(nowPlaying.id, nowPlaying);
    }
    const targets = ids.map((id) => current.get(id) ?? asked.find((t) => t.id === id)!);
    const on = !targets.every((t) => t.tagIds.includes(tag.id));
    let result: TrackTagsDto[];
    try {
      result = await backend.setTrackTag(tag.id, ids, on);
    } catch (e) {
      notify('error', `Couldn't ${on ? 'tag' : 'untag'}: ${errorMessage(e)}`, [], 'tag');
      // Part of it may have been done (tracks added to the library): show what is stored.
      await Promise.all([tags.load(backend), loadLibraryCounts()]);
      return;
    }
    // Exclusive categories change other tags too, so rows take the full answer.
    patchRows(new Map(result.map((r) => [r.id, { tagIds: r.tagIds, inLibrary: r.inLibrary }])));
    if (on && targets.some((t) => !t.inLibrary)) detailsVersion++;
    const what = targets.length === 1 ? `“${targets[0].title}”` : `${targets.length} tracks`;
    notify('info', `${tag.name}: ${on ? 'tagged' : 'untagged'} ${what}`, [], 'tag');
    // The counts moved (tag sizes, the library's size, untagged tracks).
    await Promise.all([tags.load(backend), loadLibraryCounts()]);
  }

  /** Tags were managed: lists drop or rename the tags that went away, and the counts move. */
  function onTagsChanged(remap?: Map<string, string | null>) {
    if (remap?.size) {
      const changes = new Map<number, Partial<TrackRow>>();
      const visit = (rows: (TrackRow | null)[]) => {
        for (const t of rows) {
          if (!t || changes.has(t.id) || !t.tagIds.some((id) => remap.has(id))) continue;
          const mapped = new Set<string>();
          for (const id of t.tagIds) {
            const to = remap.has(id) ? remap.get(id) : id;
            if (to) mapped.add(to);
          }
          changes.set(t.id, { tagIds: tags.sortIds([...mapped]) });
        }
      };
      visit(library.rows);
      visit(notHeard.rows);
      visit(untagged.rows);
      visit(tagged.rows);
      visit(likes ?? []);
      visit(feed ?? []);
      for (const rows of Object.values(playlistTracks)) visit(rows);
      for (const rows of Object.values(remoteTracks)) visit(rows);
      visit(scSearch?.tracks ?? []);
      visit([nowPlaying]);
      if (changes.size) patchRows(changes);
    }
    void loadLibraryCounts();
  }

  function tagSlot(digit: number): boolean {
    const tag = tags.slotTag(digit);
    if (!tag) return false;
    void toggleTag(tag, tagTargets);
    return true;
  }

  function switchTagCategory(delta: 1 | -1) {
    const category = tags.step(delta);
    if (category) notify('info', `Category: ${category.name}`);
  }

  /** Moves the focus to a row and selects only it. */
  function focusRow(track: TrackRow | null | undefined) {
    if (!track) return;
    selectedId = track.id;
    selectedIds = new Set([track.id]);
    anchorId = track.id;
  }

  /** Moves the focus one row and stretches the selection from the anchor to it. */
  function extendSelection(delta: number) {
    const index = filtered.findIndex((t) => t?.id === selectedId);
    const track = filtered[Math.min(filtered.length - 1, Math.max(0, index + delta))];
    if (!track) return;
    const anchor = index < 0 ? track.id : (anchorId ?? selectedId ?? track.id);
    selectedIds = new Set(rangeIds(filtered, anchor, track.id));
    selectedId = track.id;
    anchorId = anchor;
  }

  function selectAll() {
    const rows = filtered.filter((t): t is TrackRow => t !== null);
    if (rows.length === 0) return;
    selectedIds = new Set(rows.map((t) => t.id));
    if (selectedId === null || !selectedIds.has(selectedId)) selectedId = rows[0].id;
    anchorId = rows[0].id;
  }

  onMount(() => {
    const subscriptions: Promise<Unsubscribe>[] = [
      backend.onPlayback(onPlayback),
      backend.onPlayRecorded(onPlayRecorded),
      backend.onMediaCommand((command) => void (command === 'next' ? playNext() : playPrevious())),
      backend.onLoginProgress((progress) => (loginMessage = describeLogin(progress))),
      backend.onJob(applyJobEvent),
      backend.onLibrarySynced((r) => {
        notify('info', `Synced from SoundCloud: ${r.changes}.`);
        void refreshAfterImport();
      }),
    ];
    backend
      .jobs()
      .then(setJobs)
      .catch((e: unknown) => notify('error', `Couldn't list the jobs: ${errorMessage(e)}`));

    void (async () => {
      try {
        settings = await backend.settings();
        setOverrides(settings.keybindings);
        if (!sidebarTouched) sidebarCollapsed = settings.sidebarCollapsed;
        trackTable.load(settings.trackTable);
        if (!volumeTouched) volume = settings.volume;
        if (!mutedTouched) muted = settings.muted;
      } catch (e) {
        notify('error', `Couldn't load the settings: ${errorMessage(e)}`);
      }
      // Checking the login needs SoundCloud; the library doesn't. Show the remembered
      // account at once, start the check, but don't wait for it when the sidebar lists
      // come from the library (e.g. offline).
      try {
        account = await backend.rememberedAccount();
      } catch {
        // The check below reports problems.
      }
      const session = checkSession();
      void tags.load(backend);
      await loadLibraryCounts();
      await loadLinkedAccount();
      if (!linkedAccount) await session;
      sessionChecked = true;
      try {
        playback = await backend.playbackState();
      } catch (e) {
        notify('error', `Couldn't get the player state: ${errorMessage(e)}`);
      }
      await loadLibrary();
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
      savedAccount={fromLibrary ? (linkedAccount?.username ?? null) : null}
      {playlists}
      {view}
      likesCount={likes?.length ?? null}
      feedUnseen={fromLibrary ? feedUnseen : null}
      libraryCount={libraryTotal}
      notHeardCount={notHeardTotal}
      untaggedCount={untaggedTotal}
      onmanagetags={() => openSettings('tags')}
      {loggingIn}
      onselect={selectView}
      onlogin={() => (showWelcome = true)}
      onlogout={logout}
      onbrowse={browse}
      onsearch={(q) => void runSearch(q)}
      {lastSearch}
      collapsed={sidebarCollapsed}
      oncollapse={(next) => {
        sidebarTouched = true;
        sidebarCollapsed = next;
        sidebarSave = sidebarSave
          .then(() => backend.setSidebarCollapsed(next))
          .catch((e: unknown) => notify('error', `Couldn't save the sidebar state: ${errorMessage(e)}`));
      }}
      onsettings={() => openSettings(null)}
      {activeJobs}
      jobsOpen={showJobs}
      onjobs={() => (showJobs = !showJobs)}
    />

    <main>
      {#if loggingIn && loginMessage && hasLibrary && !showWelcome}
        <div class="banner">{loginMessage}</div>
      {/if}
      {#if importMessage}
        <div class="banner">{importMessage}</div>
      {/if}

      {#if !sessionChecked}
        <div class="center"><span class="spinner"></span></div>
      {:else if !hasLibrary || showWelcome}
        <Welcome
          {loggingIn}
          {loginMessage}
          onlogin={login}
          onbrowse={(p) => browse(p)}
          onback={hasLibrary ? () => (showWelcome = false) : undefined}
        />
      {:else}
        <header>
          <div class="titles">
            <h1>{heading}</h1>
            <span class="sub">{subheading}</span>
          </div>
          <label class="search">
            <Icon name="search" size={14} />
            <input
              bind:this={searchInput}
              bind:value={search}
              placeholder="Filter (Ctrl+F)"
              spellcheck="false"
            />
            {#if search}
              <button class="clear" aria-label="Clear filter" onclick={() => (search = '')}>
                <Icon name="x" size={13} />
              </button>
            {/if}
          </label>
          {#if view.kind === 'feed'}
            <div class="segmented" role="group" aria-label="Which feed tracks to list">
              <button class:active={!feedAll} onclick={() => showAllFeed(false)}>New</button>
              <button class:active={feedAll} onclick={() => showAllFeed(true)}>All</button>
            </div>
            <button
              class="button"
              title="Mark the tracks listed as seen"
              disabled={unseenListed.length === 0}
              onclick={() => markSeen(unseenListed, true)}
            >
              Mark all as seen
            </button>
          {/if}
          {#if importTarget && (isPaged || (fromLibrary && !liveView))}
            <button
              class="button"
              title={`Save ${importTarget}'s likes and playlists into the library`}
              disabled={importing}
              onclick={importLibrary}
            >
              {importing ? 'Importing…' : linkedAccount ? 'Update from SoundCloud' : 'Import from SoundCloud'}
            </button>
          {/if}
          <button
            class="icon"
            class:on={detailsOpen}
            title={`${detailsOpen ? 'Hide' : 'Show'} details${bindingFor('toggleDetails') ? ` (${formatBinding(bindingFor('toggleDetails'))})` : ''}`}
            aria-label="Details"
            aria-pressed={detailsOpen}
            onclick={() => (detailsOpen = !detailsOpen)}
          >
            <Icon name="panel" size={16} />
          </button>
          <button
            class="icon"
            title={isPaged || fromLibrary ? 'Reload from the library' : 'Reload from SoundCloud'}
            aria-label="Reload"
            onclick={refresh}
          >
            <Icon name="refresh" size={16} />
          </button>
        </header>

        {#if view.kind === 'search' && scSearch && !scSearch.resolved}
          <div class="tabs" role="tablist">
            {#each [['tracks', 'Tracks', scSearch.tracks.length, scSearch.moreTracks], ['people', 'People', scSearch.users.length, false], ['playlists', 'Playlists', scSearch.playlists.length, false]] as const as [tab, label, count, more] (tab)}
              <button
                class="tab"
                class:active={searchTab === tab}
                role="tab"
                aria-selected={searchTab === tab}
                onclick={() => (searchTab = tab)}
              >
                {label} <span class="count">{count}{more ? '+' : ''}</span>
              </button>
            {/each}
          </div>
        {/if}

        <section class="content">
          {#if view.kind === 'search' && scSearch && searchTab !== 'tracks'}
            <SearchLists
              tab={searchTab}
              users={scSearch.users}
              playlists={scSearch.playlists}
              onuser={(u) => void openUser(u)}
              onplaylist={(p) => void openPlaylist(p)}
            />
          {:else if viewError && !currentTracks}
            <div class="center message">
              <p>{viewError}</p>
              <button class="button" onclick={refresh}>Try again</button>
            </div>
          {:else if currentTracks === null || loadingView}
            <div class="center">
              <span class="spinner"></span>
              <span class="loading">{liveView ? 'Loading from SoundCloud…' : 'Loading…'}</span>
            </div>
          {:else if filtered.length === 0 && search}
            <div class="center message"><p>No tracks match “{search}”.</p></div>
          {:else if filtered.length === 0}
            <div class="center message">
              {#if view.kind === 'search'}
                <p>
                  {viewError ?? `No tracks found for “${view.query}”.`}
                  {#if scSearch && (scSearch.users.length || scSearch.playlists.length)}
                    See the People and Playlists tabs.
                  {/if}
                </p>
              {:else if view.kind === 'feed'}
                <p>
                  {feedAll ? 'Your feed is empty.' : 'Nothing new.'} New tracks from the accounts you follow show
                  up here after each update from SoundCloud.
                </p>
              {:else if view.kind === 'notHeard'}
                <p>{search ? 'No unheard tracks match.' : "You've heard everything in your library."}</p>
              {:else if view.kind === 'untagged'}
                <p>{search ? 'No untagged tracks match.' : 'Every track in your library has a tag.'}</p>
              {:else if view.kind === 'tag' || view.kind === 'tagCategory'}
                <p>
                  {search
                    ? 'No tracks match.'
                    : view.kind === 'tag'
                      ? `No tracks tagged ${tagViewTag?.name ?? 'this tag'} yet`
                      : `No tracks in ${tagViewCategory?.name ?? 'this category'} yet`}
                </p>
              {:else if view.kind !== 'library'}
                <p>Nothing here yet.</p>
              {:else if importTarget}
                <p>Your ScDJ library is empty. Import your SoundCloud likes and playlists to fill it.</p>
                <button class="button" disabled={importing} onclick={importLibrary}>
                  {importing ? 'Importing…' : 'Import from SoundCloud'}
                </button>
              {:else}
                <p>Your ScDJ library is empty. Log in to import your SoundCloud likes and playlists.</p>
              {/if}
            </div>
          {:else}
            <TrackTable
              tracks={filtered}
              resetKey={`${viewKey}|${search}|${trackTable.sortId}`}
              onrange={isPaged ? (start, end) => void paged.ensure(start, end) : undefined}
              forcedColumns={view.kind === 'likes' ? ['liked'] : []}
              bind:selectedId
              bind:selectedIds
              bind:anchorId
              bind:editing
              currentId={playback.trackId}
              status={playback.status}
              canDownload={!!desktop}
              {downloads}
              onplay={(track) => void play(track)}
              ondownload={download}
              onopen={desktop ? openUrl : undefined}
              onadd={view.kind === 'feed' || liveView ? addToLibrary : undefined}
              onseen={view.kind === 'feed' ? (track, seen) => void markSeen([track], seen) : undefined}
              onsort={setSort}
              onedit={editField}
              footer={view.kind === 'search' && scSearch?.moreTracks ? showMoreTracks : undefined}
            />
          {/if}
        </section>
      {/if}
    </main>

    {#if detailsOpen && detailTrack && sessionChecked && hasLibrary && !showWelcome}
      <DetailPanel
        track={detailTrack}
        {details}
        playing={playback.trackId === detailTrack.id && playback.status === 'playing'}
        canDownload={!!desktop}
        download={downloads[detailTrack.id]}
        onplay={(t) =>
          void (playback.trackId === t.id && (playback.status === 'playing' || playback.status === 'paused')
            ? toggle()
            : play(t))}
        onopen={desktop ? openUrl : undefined}
        ondownload={download}
        onplaylist={(id) => void selectView({ kind: 'playlist', id })}
        onclose={() => (detailsOpen = false)}
        {backend}
        {tagTargets}
        ontag={(tag) => void toggleTag(tag)}
        onmanagetags={() => openSettings('tags')}
      />
    {/if}
  </div>

  {#snippet showMoreTracks()}
    <div class="more">
      <button class="button" disabled={loadingMoreTracks} onclick={moreSearchTracks}>
        {loadingMoreTracks ? 'Loading…' : 'Show more'}
      </button>
    </div>
  {/snippet}

  <PlayerBar
    {playback}
    track={nowPlaying}
    {waveform}
    ontoggle={toggle}
    onstop={stop}
    onprevious={() => void playPrevious()}
    onnext={() => void playNext()}
    hasPrevious={queue.hasPrevious || playback.positionMs > RESTART_AFTER_MS}
    hasNext={queue.hasNext}
    onseek={seek}
    onopen={desktop ? openUrl : undefined}
    {volume}
    {muted}
    onvolume={setVolume}
    onmute={setMuted}
  />
  {#if showJobs}
    <JobsDrawer
      items={jobs.items}
      oncancel={cancelJob}
      onclear={clearFinishedJobs}
      onclose={() => (showJobs = false)}
    />
  {/if}
  <Toasts />
  {#if showSettings && settings}
    <SettingsDialog
      {backend}
      section={settingsSection}
      {settings}
      {desktop}
      {account}
      {storageWarning}
      {sessionFromEnv}
      onchange={(next) => (settings = next)}
      onfeedadds={setFeedAddsToLibrary}
      onkeybindings={setKeybindings}
      ontagschanged={onTagsChanged}
      onclose={() => (showSettings = false)}
    />
  {/if}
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
  .more {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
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
