// Search on SoundCloud and YouTube (the sidebar's search field) and the playlists opened from it.
import { errorMessage } from '@scdj/backend';
import type { PlaylistRow, SearchResults, TrackRow, UserRow } from '@scdj/types';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

export class ScSearch {
  scSearch = $state<SearchResults | null>(null);
  lastSearch = $state<string | null>(null);
  searchTab = $state<'tracks' | 'people' | 'playlists'>('tracks');
  loadingMoreTracks = $state(false);
  /** Tracks of the playlists opened from a search, by playlist id. */
  remoteTracks = $state<Record<string, TrackRow[]>>({});
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** Searches SoundCloud and YouTube, or opens what a pasted link points to. */
  async runSearch(query: string) {
    const { backend, views } = this.#app;
    views.show({ kind: 'search', query });
    const shown = views.view;
    // A link to a profile or playlist opens it instead; the previous search stays.
    const previous = { results: this.scSearch, query: this.lastSearch };
    this.scSearch = null;
    this.lastSearch = query;
    try {
      const results = await backend.searchSoundCloud(query);
      if (views.view !== shown) return; // searched again or left meanwhile
      if (
        (results.resolved === 'user' && results.users[0]) ||
        (results.resolved === 'playlist' && results.playlists[0])
      ) {
        this.scSearch = previous.results;
        this.lastSearch = previous.query;
        if (results.resolved === 'user') await this.openUser(results.users[0]);
        else await this.openPlaylist(results.playlists[0]);
        return;
      }
      this.scSearch = results;
      this.searchTab =
        results.tracks.length || results.resolved
          ? 'tracks'
          : results.users.length
            ? 'people'
            : results.playlists.length
              ? 'playlists'
              : 'tracks';
    } catch (e) {
      if (views.view === shown) {
        views.loadError = errorMessage(e);
        this.scSearch = { tracks: [], moreTracks: false, users: [], playlists: [], resolved: null };
      }
    }
  }

  async moreSearchTracks() {
    const { backend, views } = this.#app;
    if (!this.scSearch || views.view.kind !== 'search' || this.loadingMoreTracks) return;
    const query = views.view.query;
    this.loadingMoreTracks = true;
    try {
      const shown = this.scSearch.tracks.filter((t) => t.source === 'soundCloud');
      const page = await backend.searchMoreTracks(query, shown.length);
      if (this.scSearch && views.view.kind === 'search' && views.view.query === query) {
        const known = new Set(this.scSearch.tracks.map((t) => t.id));
        this.scSearch = {
          ...this.scSearch,
          tracks: [...this.scSearch.tracks, ...page.tracks.filter((t) => !known.has(t.id))],
          moreTracks: page.more,
        };
      }
    } catch (e) {
      notify('error', `Couldn't load more tracks: ${errorMessage(e)}`);
    } finally {
      this.loadingMoreTracks = false;
    }
  }

  /** Browses a profile found by a search (a YouTube channel: in the browser). */
  async openUser(user: UserRow) {
    if (user.source === 'youTube') return this.#app.ui.openUrl(user.permalinkUrl!);
    const url = user.permalinkUrl ?? user.username;
    await this.#app.session.browse(url.replace(/^https:\/\/soundcloud\.com\//, ''));
  }

  /** Shows a playlist found by a search (YouTube's: in the browser). */
  async openPlaylist(playlist: PlaylistRow) {
    if (playlist.source === 'youTube') return this.#app.ui.openUrl(playlist.permalinkUrl!);
    await this.#app.views.selectView({
      kind: 'remotePlaylist',
      id: playlist.id,
      title: playlist.title,
      owner: playlist.owner,
    });
  }
}
