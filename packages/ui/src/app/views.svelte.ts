// What the main area shows: the current view, its lists (the library's paged ones live in
// `LibraryState`, SoundCloud search in `ScSearch`, the feed in `Feed`) and everything derived
// from them (the list shown, its heading, the filter), plus loading a view.
import { errorMessage } from '@scdj/backend';
import type { LibraryScope, Playlists, TrackRow } from '@scdj/types';
import { FilterSnapshot } from '../filterSnapshot';
import { matchesTagFilter } from '../tagFilter';
import { filterByText } from '../textSearch';
import { matchesValueFilter } from '../valueFilter';
import { valueFilter } from '../valueFilter.svelte';
import { crates } from '../crates.svelte';
import { tags } from '../tags.svelte';
import { notify } from '../toasts.svelte';
import { StableSorter } from '../trackColumns';
import { trackTable } from '../trackTable.svelte';
import type { View } from '../types';
import type { AppState } from './appState.svelte';

/** `library`, `notHeard`, `likes`, `feed`, `playlist:<id>`, `tag:<id>`, or `crate:<id>`: how the last view is remembered. */
function viewName(v: View): string {
  return v.kind === 'playlist' || v.kind === 'tag' || v.kind === 'crate' ? `${v.kind}:${v.id}` : v.kind;
}

export class Views {
  readonly #app!: AppState;
  /** Counts the reads of each crate, so a slow one can't overwrite a newer one. */
  readonly #crateRequests: Record<string, number> = {};
  view = $state<View>({ kind: 'likes' });
  likes = $state<TrackRow[] | null>(null);
  playlists = $state<Playlists | null>(null);
  playlistTracks = $state<Record<number, TrackRow[]>>({});
  /** The tracks of the crates opened so far, in the crate's own order. */
  crateTracks = $state<Record<string, TrackRow[]>>({});
  loadingView = $state(false);
  loadError = $state<string | null>(null);
  /** The filter text of the list shown. */
  search = $state('');
  /** Counts reloads of the shown list, which sort its rows anew. */
  reloads = $state(0);

  /** The paged list of a library view (the library or its never-played tracks). */
  paged = $derived(
    this.view.kind === 'notHeard'
      ? this.#app.library.notHeard
      : this.view.kind === 'untagged'
        ? this.#app.library.untagged
        : this.view.kind === 'tag'
          ? this.#app.library.tagged
          : this.#app.library.library,
  );
  isPaged = $derived(
    this.view.kind === 'library' ||
      this.view.kind === 'notHeard' ||
      this.view.kind === 'untagged' ||
      this.view.kind === 'tag',
  );
  /** The library scope of the paged list shown (none: all tracks), at the play history and tag marks it was loaded with. */
  pagedScope(): LibraryScope | undefined {
    const { library } = this.#app;
    switch (this.view.kind) {
      case 'notHeard':
        return library.notHeardScope();
      case 'untagged':
        return library.untaggedScope();
      case 'tag':
        return library.taggedScope;
      default:
        return undefined;
    }
  }
  /** The tag a tag view shows, from the store (so renames show live). */
  tagViewTag = $derived(this.view.kind === 'tag' ? tags.tagById(this.view.id) : undefined);
  /** The list shown; `null` while it loads. Library rows may be `null` until their page loads. */
  currentTracks = $derived.by((): (TrackRow | null)[] | null => {
    const view = this.view;
    switch (view.kind) {
      case 'library':
      case 'notHeard':
      case 'untagged':
      case 'tag':
        return this.paged.count === null ? null : this.paged.rows;
      case 'likes':
        return this.likes;
      case 'feed':
        return this.#app.feed.feed;
      case 'playlist':
        return this.playlistTracks[view.id] ?? null;
      case 'crate':
        return this.crateTracks[view.id] ?? null;
      case 'search':
        return this.#app.sc.scSearch?.tracks ?? null;
      case 'remotePlaylist':
        return this.#app.sc.remoteTracks[view.id] ?? null;
    }
  });
  // The library filters in the database; SoundCloud lists filter here.
  readonly #sorter = new StableSorter();
  readonly #filterSnapshot = new FilterSnapshot();
  /** Changes with the tag or value filter (empty: neither is set). */
  filterKey = $derived(
    tags.filterKey || valueFilter.filterKey ? `${tags.filterKey}|${valueFilter.filterKey}` : '',
  );
  readonly #sortVersion = () => `${this.viewKey}|${this.reloads}`;
  filtered = $derived(
    this.isPaged
      ? (this.currentTracks ?? [])
      : this.#sorter.apply(
          this.#filterSnapshot.apply(
            (this.currentTracks ?? []) as TrackRow[],
            this.search !== '' || this.filterKey !== '',
            `${this.search}|${this.filterKey}|${this.#sortVersion()}`,
            (t) =>
              filterByText([t], this.search, (id) => tags.tagById(id)?.name).length > 0 &&
              matchesTagFilter(t.tagIds, tags.filter, tags.subtree) &&
              matchesValueFilter(t, valueFilter.filter),
          ),
          trackTable.sort,
          this.#sortVersion(),
        ),
  );
  viewError = $derived(this.isPaged ? this.paged.error : this.loadError);
  viewKey: string = $derived(
    this.view.kind === 'playlist'
      ? `playlist-${this.view.id}`
      : this.view.kind === 'crate'
        ? `crate-${this.view.id}`
        : this.view.kind === 'remotePlaylist'
          ? `remote-${this.view.id}`
          : this.view.kind === 'search'
            ? `search-${this.view.query}`
            : this.view.kind === 'tag'
              ? `tag-${this.view.id}`
              : this.view.kind,
  );
  /** The list comes live from SoundCloud (not from the library). */
  liveView = $derived(
    this.view.kind === 'search' ||
      this.view.kind === 'remotePlaylist' ||
      (!this.isPaged && this.view.kind !== 'crate' && !this.#app.library.fromLibrary),
  );
  currentPlaylist = $derived.by(() => {
    const view = this.view;
    if (view.kind !== 'playlist') return undefined;
    const id = view.id;
    return [...(this.playlists?.own ?? []), ...(this.playlists?.liked ?? [])].find((p) => p.id === id);
  });
  heading = $derived(
    this.view.kind === 'library'
      ? 'All tracks'
      : this.view.kind === 'notHeard'
        ? 'Not heard yet'
        : this.view.kind === 'untagged'
          ? 'Untagged'
          : this.view.kind === 'tag'
            ? this.tagViewTag
              ? tags.path(this.tagViewTag.id)
              : 'Tag'
            : this.view.kind === 'likes'
              ? 'Likes'
              : this.view.kind === 'feed'
                ? 'Feed'
                : this.view.kind === 'search'
                  ? `Search: “${this.view.query}”`
                  : this.view.kind === 'remotePlaylist'
                    ? this.view.title
                    : this.view.kind === 'crate'
                      ? crates.path(this.view.id) || 'Crate'
                      : (this.currentPlaylist?.title ?? 'Playlist'),
  );
  /** Listed feed tracks not seen yet (what "Mark all as seen" marks). */
  unseenListed = $derived(
    this.view.kind === 'feed' ? (this.filtered as TrackRow[]).filter((t) => t.feed && !t.feed.seen) : [],
  );
  subheading = $derived.by(() => {
    const view = this.view;
    const { library, feed, sc } = this.#app;
    if (this.isPaged) {
      if (this.paged.count === null) return '';
      const total =
        view.kind === 'notHeard'
          ? library.notHeardViewTotal
          : view.kind === 'untagged'
            ? library.untaggedTotal
            : view.kind === 'tag'
              ? (this.tagViewTag?.trackCount ?? null)
              : library.libraryTotal;
      return (this.search || this.filterKey) && total !== null
        ? `${this.paged.count} of ${total} tracks`
        : `${this.paged.count} tracks`;
    }
    if (!this.currentTracks) return '';
    const count =
      this.search || this.filterKey
        ? `${this.filtered.length} of ${this.currentTracks.length}`
        : `${this.currentTracks.length}`;
    if (view.kind === 'feed') {
      return `${count} tracks · ${feed.feedUnseen} not seen yet`;
    }
    if (view.kind === 'search' && sc.scSearch) {
      const more = sc.scSearch.moreTracks ? '+' : '';
      return `${count}${more} tracks · ${sc.scSearch.users.length} people · ${sc.scSearch.playlists.length} playlists`;
    }
    const playlistOwner = view.kind === 'remotePlaylist' ? view.owner : this.currentPlaylist?.owner;
    const owner = playlistOwner ? ` · by ${playlistOwner}` : '';
    return `${count} tracks${owner}`;
  });

  constructor(app: AppState) {
    this.#app = app;
  }

  async loadLibrary() {
    const { session, library, feed } = this.#app;
    this.likes = null;
    this.playlists = null;
    this.playlistTracks = {};
    this.crateTracks = {};
    feed.feed = null;
    this.loadError = null;
    this.search = '';
    if (!session.hasSoundCloud || (session.offline && !library.fromLibrary && session.profile === null)) {
      // Nothing to show from SoundCloud (or it can't be reached and nothing was
      // imported yet): the local library, if it has tracks.
      if ((library.libraryTotal ?? 0) > 0) await this.selectView({ kind: 'library' });
      return;
    }
    this.view = { kind: 'likes' };
    if (!(await this.loadSoundCloudLists())) return; // switched meanwhile
    if (!session.profile) await this.restoreLastView();
  }

  /** Loads the likes and playlists shown in the sidebar: from the library or live.
   *  `false` if the profile changed meanwhile (the result was dropped). */
  async loadSoundCloudLists(): Promise<boolean> {
    const { backend, session, library } = this.#app;
    const who = session.profile ?? undefined;
    const mirror = library.fromLibrary;
    const likesPromise = mirror ? backend.libraryLikes() : backend.loadLikes(who);
    const playlistsPromise = mirror ? backend.libraryPlaylists() : backend.loadPlaylists(who);
    const [likesResult, playlistsResult] = await Promise.allSettled([likesPromise, playlistsPromise]);
    if (who !== (session.profile ?? undefined)) return false;
    if (likesResult.status === 'fulfilled') {
      this.likes = likesResult.value;
    } else {
      this.loadError = errorMessage(likesResult.reason);
    }
    if (playlistsResult.status === 'fulfilled') {
      this.playlists = playlistsResult.value;
    } else {
      notify('error', `Couldn't load playlists: ${errorMessage(playlistsResult.reason)}`);
    }
    return true;
  }

  /** Goes back to the view of the last session, if it still exists. */
  async restoreLastView() {
    const last = this.#app.ui.settings?.lastView;
    if (!last || last === 'likes') return;
    if (last === 'library' || last === 'notHeard' || last === 'untagged') {
      await this.selectView({ kind: last });
      return;
    }
    // `tagCategory:<id>`: the view of tag categories, whose ids became top-level tags.
    if (last.startsWith('tag:') || last.startsWith('tagCategory:')) {
      if (!tags.loaded) {
        const before = this.view;
        await tags.load(this.#app.backend);
        // You went somewhere else while the tags loaded.
        if (this.view !== before) return;
      }
      const id = last.slice(last.indexOf(':') + 1);
      if (tags.tagById(id)) await this.selectView({ kind: 'tag', id });
      return;
    }
    if (last.startsWith('crate:')) {
      if (!crates.loaded) {
        const before = this.view;
        await crates.load(this.#app.backend);
        if (this.view !== before) return;
      }
      const id = last.slice('crate:'.length);
      if (crates.byId.get(id)?.kind === 'crate') await this.selectView({ kind: 'crate', id });
      return;
    }
    // `inbox`: the feed's earlier name.
    if (last === 'feed' || last === 'inbox') {
      if (this.#app.library.fromLibrary) await this.selectView({ kind: 'feed' });
      return;
    }
    const id = Number(last.replace(/^playlist:/, ''));
    const known = [...(this.playlists?.own ?? []), ...(this.playlists?.liked ?? [])].some((p) => p.id === id);
    if (last.startsWith('playlist:') && known) await this.selectView({ kind: 'playlist', id });
  }

  async selectView(next: View) {
    const { backend, session, library, feed, sc } = this.#app;
    session.showWelcome = false;
    this.view = next;
    // Still on this view when a slow load ends (`this.view` is a proxy, so not `===`).
    const here = () => viewName(this.view) === viewName(next);
    this.loadingView = false; // a load of the view left behind no longer counts
    this.search = '';
    this.loadError = null;
    // Remember your own views only, not those of a profile being browsed or a search.
    if (!session.profile && next.kind !== 'search' && next.kind !== 'remotePlaylist') {
      void backend.setLastView(viewName(next)).catch(() => {});
    }
    if (
      next.kind === 'library' ||
      next.kind === 'notHeard' ||
      next.kind === 'untagged' ||
      next.kind === 'tag'
    ) {
      await library.reloadLibrary();
    } else if (next.kind === 'feed') {
      await feed.loadFeed();
    } else if (next.kind === 'search') {
      if (sc.scSearch === null || sc.lastSearch !== next.query) await sc.runSearch(next.query);
    } else if (next.kind === 'remotePlaylist' && !sc.remoteTracks[next.id]) {
      this.loadingView = true;
      try {
        sc.remoteTracks[next.id] = await backend.loadPlaylistTracks(next.id);
      } catch (e) {
        if (here()) this.loadError = errorMessage(e);
      } finally {
        if (here()) this.loadingView = false;
      }
    } else if (next.kind === 'crate') {
      const id = next.id;
      const request = (this.#crateRequests[id] = (this.#crateRequests[id] ?? 0) + 1);
      if (!this.crateTracks[id]) this.loadingView = true;
      try {
        // Always read again: crates change without this view open (tracks added elsewhere).
        const tracks = await backend.libraryCrateTracks(id);
        if (request === this.#crateRequests[id]) this.crateTracks[id] = tracks;
      } catch (e) {
        if (request === this.#crateRequests[id] && here()) this.loadError = errorMessage(e);
      } finally {
        if (here()) this.loadingView = false;
      }
    } else if (next.kind === 'playlist' && !this.playlistTracks[next.id]) {
      this.loadingView = true;
      try {
        this.playlistTracks[next.id] = await (library.fromLibrary
          ? backend.libraryPlaylistTracks(next.id)
          : backend.loadPlaylistTracks(next.id));
      } catch (e) {
        if (here()) this.loadError = errorMessage(e);
      } finally {
        if (here()) this.loadingView = false;
      }
    }
  }

  async refresh() {
    const { library, feed, sc } = this.#app;
    this.reloads++;
    const view = this.view;
    if (this.isPaged) {
      await library.reloadLibrary();
    } else if (view.kind === 'likes') {
      await this.loadLibrary();
    } else if (view.kind === 'feed') {
      await feed.loadFeed();
    } else if (view.kind === 'search') {
      await sc.runSearch(view.query);
    } else if (view.kind === 'remotePlaylist') {
      delete sc.remoteTracks[view.id];
      await this.selectView(view);
    } else if (view.kind === 'playlist') {
      const id = view.id;
      delete this.playlistTracks[id];
      await this.selectView({ kind: 'playlist', id });
    } else if (view.kind === 'crate') {
      await this.reloadCrate(view.id);
    }
  }

  /** Makes the reads of a crate in flight stale: its list was changed here, and they would undo that. */
  invalidateCrateReads(id: string) {
    this.#crateRequests[id] = (this.#crateRequests[id] ?? 0) + 1;
  }

  /** Reads a crate's tracks again without a loading state (the list stays up meanwhile). */
  async reloadCrate(id: string) {
    const request = (this.#crateRequests[id] = (this.#crateRequests[id] ?? 0) + 1);
    try {
      const tracks = await this.#app.backend.libraryCrateTracks(id);
      // Gone meanwhile (deleted), or a newer read started: nothing to show.
      if (request === this.#crateRequests[id] && (crates.byId.has(id) || !crates.loaded)) {
        this.crateTracks[id] = tracks;
      }
    } catch (e) {
      notify('error', `Couldn't reload the crate: ${errorMessage(e)}`);
    }
  }
}
