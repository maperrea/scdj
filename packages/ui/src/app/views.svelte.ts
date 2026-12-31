// What the main area shows: the current view, its lists (the library's paged one lives in
// `LibraryState`, SoundCloud search in `ScSearch`, the feed in `Feed`) and everything derived
// from them (the list shown, its heading, the filter), plus loading a view.
import { untrack } from 'svelte';
import { errorMessage } from '@scdj/backend';
import type { Playlists, TrackRow } from '@scdj/types';
import { FilterSnapshot } from '../filterSnapshot';
import { matchesTagFilter } from '../tagFilter';
import { textMatcher } from '../textSearch';
import { matchesValueFilter } from '../valueFilter';
import { valueFilter } from '../valueFilter.svelte';
import { crates } from '../crates.svelte';
import { tags } from '../tags.svelte';
import { notify } from '../toasts.svelte';
import { StableSorter, type ColumnId } from '../trackColumns';
import { trackTable } from '../trackTable.svelte';
import type { View } from '../types';
import type { AppState } from './appState.svelte';

/** The library views, whose list is paged from the database. */
const PAGED: ReadonlySet<View['kind']> = new Set(['library', 'notHeard', 'untagged', 'tag']);

/** `likes`, `feed`, `playlist:<id>`, `tag:<id>`, …: identifies a view, also as the last one remembered. */
function keyOf(view: View): string {
  switch (view.kind) {
    case 'playlist':
    case 'remotePlaylist':
    case 'tag':
    case 'crate':
      return `${view.kind}:${view.id}`;
    case 'search':
      return `search:${view.query}`;
    default:
      return view.kind;
  }
}

export class Views {
  readonly #app!: AppState;
  /** Counts the reads of each crate, so a slow one can't overwrite a newer one. */
  readonly #crateRequests: Record<string, number> = {};
  #listsRequest = 0;
  /** The newest load of the lists, which an overtaken one waits for. */
  #newestLists!: Promise<boolean>;
  /** The latest read of each playlist, by its number: an older one is dropped. */
  #playlistReads: Record<number, number> = {};
  #readCount = 0;
  #likesFailed = false;
  /** The last view of your own library shown since the start, as `keyOf` gives it. */
  #lastView: string | null = null;
  view = $state<View>({ kind: 'likes' });
  likes = $state<TrackRow[] | null>(null);
  playlists = $state<Playlists | null>(null);
  playlistTracks = $state<Record<string, TrackRow[]>>({});
  /** The tracks of the crates opened so far, in the crate's own order. */
  crateTracks = $state<Record<string, TrackRow[]>>({});
  loadError = $state<string | null>(null);
  /** The filter text of the list shown. */
  search = $state('');
  /** Counts reloads of the shown list, which sort its rows anew. */
  reloads = $state(0);

  /** Columns that show in this view whatever the user chose. */
  forcedColumns = $derived<ColumnId[]>(
    this.view.kind === 'likes' ? ['liked'] : this.view.kind === 'feed' ? ['posted'] : [],
  );
  isPaged = $derived(PAGED.has(this.view.kind));
  /** The tag a tag view shows, from the store (so renames show live). */
  tagViewTag = $derived(this.view.kind === 'tag' ? tags.tagById(this.view.id) : undefined);
  /** The list shown; `null` while it loads. Library rows may be `null` until their page loads. */
  currentTracks = $derived.by((): (TrackRow | null)[] | null => {
    const { library, feed, sc } = this.#app;
    const view = this.view;
    switch (view.kind) {
      case 'likes':
        return this.likes;
      case 'feed':
        return feed.feed;
      case 'exports':
        return [];
      case 'playlist':
        return this.playlistTracks[view.id] ?? null;
      case 'crate':
        return this.crateTracks[view.id] ?? null;
      case 'search':
        return sc.scSearch?.tracks ?? null;
      case 'remotePlaylist':
        return sc.remoteTracks[view.id] ?? null;
      default:
        return library.paged.count === null ? null : library.paged.rows;
    }
  });
  // The library filters in the database; SoundCloud lists filter here.
  readonly #sorter = new StableSorter();
  readonly #filterSnapshot = new FilterSnapshot();
  /** Changes with the tag or value filter (empty: neither is set). */
  filterKey = $derived(
    tags.filterKey || valueFilter.filterKey ? `${tags.filterKey}|${valueFilter.filterKey}` : '',
  );
  #matchesText = $derived(textMatcher(this.search, (id) => tags.tagById(id)?.name));
  filtered = $derived.by((): (TrackRow | null)[] => {
    const tracks = this.currentTracks;
    if (!tracks || this.isPaged) return tracks ?? [];
    const version = `${this.viewKey}|${this.reloads}`;
    const passing = this.#filterSnapshot.apply(
      tracks as TrackRow[],
      this.search !== '' || this.filterKey !== '',
      `${this.search}|${this.filterKey}|${version}`,
      (t) =>
        this.#matchesText(t) &&
        matchesTagFilter(t.tagIds, tags.filter, tags.subtree) &&
        matchesValueFilter(t, valueFilter.filter),
    );
    return this.#sorter.apply(passing, trackTable.sort, version);
  });
  viewError = $derived(this.isPaged ? this.#app.library.paged.error : this.loadError);
  viewKey = $derived(keyOf(this.view));
  /** Identifies the list shown: the view, and for Likes whose they are. */
  listKey = $derived.by(() => {
    const { profile } = this.#app.session;
    return this.view.kind === 'likes' && profile !== null ? `likes:${profile}` : this.viewKey;
  });
  /** The list comes live from SoundCloud (not from the library). */
  liveView = $derived(
    this.view.kind === 'search' ||
      this.view.kind === 'remotePlaylist' ||
      (!this.isPaged &&
        this.view.kind !== 'crate' &&
        this.view.kind !== 'exports' &&
        !this.#app.library.fromLibrary),
  );
  currentPlaylist = $derived.by(() => {
    const view = this.view;
    if (view.kind !== 'playlist') return undefined;
    const id = view.id;
    return [...(this.playlists?.own ?? []), ...(this.playlists?.liked ?? [])].find((p) => p.id === id);
  });
  heading = $derived.by(() => {
    const view = this.view;
    switch (view.kind) {
      case 'library':
        return 'All tracks';
      case 'notHeard':
        return 'Not heard yet';
      case 'untagged':
        return 'Untagged';
      case 'tag':
        return tags.path(view.id) || 'Tag';
      case 'likes':
        return 'Likes';
      case 'feed':
        return 'Feed';
      case 'exports':
        return 'Exports';
      case 'search':
        return `Search: “${view.query}”`;
      case 'remotePlaylist':
        return view.title;
      case 'crate':
        return crates.path(view.id) || 'Crate';
      case 'playlist':
        return this.currentPlaylist?.title ?? 'Playlist';
    }
  });
  /** Listed feed tracks not seen yet (what "Mark all as seen" marks). */
  unseenListed = $derived(
    this.view.kind === 'feed' ? (this.filtered as TrackRow[]).filter((t) => t.feed && !t.feed.seen) : [],
  );
  subheading = $derived.by(() => {
    const view = this.view;
    const { library, feed, sc } = this.#app;
    if (this.isPaged) {
      const { count } = library.paged;
      if (count === null) return '';
      const total =
        view.kind === 'notHeard'
          ? library.notHeardViewTotal
          : view.kind === 'untagged'
            ? library.untaggedTotal
            : view.kind === 'tag'
              ? (this.tagViewTag?.trackCount ?? null)
              : library.libraryTotal;
      return (this.search || this.filterKey) && total !== null
        ? `${count} of ${total} tracks`
        : `${count} tracks`;
    }
    if (!this.currentTracks || view.kind === 'exports') return '';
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
    // The view of a tag or crate that was deleted falls back to All tracks.
    $effect(() => {
      const { view } = this;
      const gone =
        (view.kind === 'tag' && !tags.tagById(view.id)) ||
        (view.kind === 'crate' && crates.loaded && crates.byId.get(view.id)?.kind !== 'crate');
      if (gone) untrack(() => void this.selectView({ kind: 'library' }));
    });
  }

  async loadLibrary() {
    const { session, library, feed } = this.#app;
    this.likes = null;
    this.#likesFailed = false;
    this.playlists = null;
    this.#forgetPlaylistTracks();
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
    this.show({ kind: 'likes' });
    const shown = this.view;
    if (!(await this.loadSoundCloudLists())) return; // another profile meanwhile
    // Unless you went somewhere else while the lists loaded.
    if (!session.profile && this.view === shown) await this.restoreLastView();
  }

  /** Loads the likes and playlists shown in the sidebar: from the library or live.
   *  `false` if the profile changed meanwhile (the result was dropped). */
  loadSoundCloudLists(): Promise<boolean> {
    this.#newestLists = this.#readLists(++this.#listsRequest);
    return this.#newestLists;
  }

  async #readLists(request: number): Promise<boolean> {
    const { backend, session, library } = this.#app;
    const who = session.profile ?? undefined;
    const mirror = library.fromLibrary;
    const likesPromise = mirror ? backend.libraryLikes() : backend.loadLikes(who);
    const playlistsPromise = mirror ? backend.libraryPlaylists() : backend.loadPlaylists(who);
    const [likesResult, playlistsResult] = await Promise.allSettled([likesPromise, playlistsPromise]);
    if (who !== (session.profile ?? undefined)) return false;
    if (request !== this.#listsRequest) return this.#newestLists; // a newer load shows its own
    this.#likesFailed = likesResult.status === 'rejected';
    if (likesResult.status === 'fulfilled') {
      this.likes = likesResult.value;
    } else if (this.view.kind === 'likes') {
      this.loadError = errorMessage(likesResult.reason);
    }
    if (playlistsResult.status === 'fulfilled') {
      this.playlists = playlistsResult.value;
    } else {
      notify('error', `Couldn't load playlists: ${errorMessage(playlistsResult.reason)}`);
    }
    return true;
  }

  /** Goes back to your own view shown last (in the last session at the start), if it still exists. */
  async restoreLastView() {
    const last = this.#lastView ?? this.#app.ui.settings?.lastView;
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

  /** Puts a view on screen; its list shows as loading until there is one. */
  show(view: View) {
    this.#app.session.showWelcome = false;
    // The focused row stays the detail panel's track, but no other row stays selected.
    if (keyOf(view) !== this.viewKey) this.#app.selection.collapse();
    this.view = { ...view }; // a new object also for the same view, so loads can tell
    this.search = '';
    this.loadError = null;
  }

  /** Runs a load for the view shown; an error shows only while you're still there. */
  async load(run: () => Promise<void>) {
    const shown = this.view;
    try {
      await run();
    } catch (e) {
      if (this.view === shown) this.loadError = errorMessage(e);
    }
  }

  /** Remembers your own lists only, not those of a profile being browsed, a search or the exports page. */
  #remember(view: View) {
    if (this.#app.session.profile) return;
    if (view.kind === 'search' || view.kind === 'remotePlaylist' || view.kind === 'exports') return;
    this.#lastView = keyOf(view);
    void this.#app.backend.setLastView(this.#lastView).catch(() => {});
  }

  async selectView(next: View) {
    const { backend, library, feed, sc } = this.#app;
    this.show(next);
    this.#remember(next);
    switch (next.kind) {
      case 'likes':
        if (this.#likesFailed) await this.loadSoundCloudLists();
        break;
      case 'feed':
        await feed.loadFeed();
        break;
      case 'exports': // the page reads its list itself
        break;
      case 'search':
        if (sc.scSearch === null || sc.lastSearch !== next.query) await sc.runSearch(next.query);
        break;
      case 'remotePlaylist':
        if (sc.remoteTracks[next.id]) break;
        await this.load(async () => {
          const tracks = await backend.loadPlaylistTracks(next.id);
          sc.remoteTracks[next.id] = tracks;
        });
        break;
      case 'playlist':
        if (this.playlistTracks[next.id]) break;
        await this.load(() => this.#readPlaylist(next.id));
        break;
      case 'crate':
        // Always read again: crates change without this view open (tracks added elsewhere).
        await this.load(() => this.#readCrate(next.id));
        break;
      default:
        await library.reloadLibrary();
    }
  }

  async refresh() {
    const { library, feed, sc } = this.#app;
    this.reloads++;
    const view = this.view;
    switch (view.kind) {
      case 'likes':
        this.#remember(view); // it may be on screen because the last view is gone
        await this.loadLibrary();
        break;
      case 'feed':
        await feed.loadFeed();
        break;
      case 'exports':
        await this.#app.savedExports.refresh();
        break;
      case 'search':
        await sc.runSearch(view.query);
        break;
      case 'remotePlaylist':
        delete sc.remoteTracks[view.id];
        await this.selectView(view);
        break;
      case 'playlist':
        delete this.playlistTracks[view.id];
        await this.selectView(view);
        break;
      case 'crate':
        await this.reloadCrate(view.id);
        break;
      default:
        await library.reloadLibrary();
    }
  }

  async #readPlaylist(id: number) {
    const { backend, library } = this.#app;
    const request = (this.#playlistReads[id] = ++this.#readCount);
    const tracks = await (library.fromLibrary
      ? backend.libraryPlaylistTracks(id)
      : backend.loadPlaylistTracks(id));
    if (request === this.#playlistReads[id]) this.playlistTracks[id] = tracks;
  }

  /** Forgets the playlists read so far, and the reads in flight. */
  #forgetPlaylistTracks() {
    this.playlistTracks = {};
    this.#playlistReads = {};
  }

  /** Forgets the playlists read so far; the one shown stays up while it is read again. */
  async reloadPlaylists() {
    const view = this.view;
    const shown = view.kind === 'playlist' ? this.playlistTracks[view.id] : undefined;
    this.#forgetPlaylistTracks();
    if (view.kind !== 'playlist') return;
    if (!shown) {
      // Still loading: that read was just forgotten.
      await this.load(() => this.#readPlaylist(view.id));
      return;
    }
    this.playlistTracks[view.id] = shown;
    try {
      await this.#readPlaylist(view.id);
    } catch (e) {
      notify('error', `Couldn't reload the playlist: ${errorMessage(e)}`);
    }
  }

  /** Makes the reads of a crate in flight stale: its list was changed here, and they would undo that. */
  invalidateCrateReads(id: string) {
    this.#crateRequests[id] = (this.#crateRequests[id] ?? 0) + 1;
  }

  async #readCrate(id: string) {
    const request = (this.#crateRequests[id] = (this.#crateRequests[id] ?? 0) + 1);
    const tracks = await this.#app.backend.libraryCrateTracks(id);
    // Gone meanwhile (deleted), or a newer read started: nothing to show.
    if (request === this.#crateRequests[id] && (crates.byId.has(id) || !crates.loaded)) {
      this.crateTracks[id] = tracks;
    }
  }

  /** Reads a crate's tracks again without a loading state (the list stays up meanwhile). */
  async reloadCrate(id: string) {
    try {
      await this.#readCrate(id);
    } catch (e) {
      notify('error', `Couldn't reload the crate: ${errorMessage(e)}`);
    }
  }
}
