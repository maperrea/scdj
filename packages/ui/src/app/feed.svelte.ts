// The feed (new tracks from the accounts you follow, kept in the library).
import { errorMessage } from '@scdj/backend';
import type { TrackRow } from '@scdj/types';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

export class Feed {
  /** The feed as loaded (seen tracks stay listed until it's loaded again). */
  feed = $state<TrackRow[] | null>(null);
  /** List seen feed tracks too, not only new ones. */
  feedAll = $state(false);
  /** Feed tracks not seen yet (for the sidebar). */
  feedUnseen = $state(0);
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  async loadFeed() {
    const { backend, views } = this.#app;
    const all = this.feedAll;
    views.loadingView = true;
    try {
      const rows = await backend.libraryFeed(all);
      if (all === this.feedAll) this.feed = rows;
    } catch (e) {
      views.loadError = errorMessage(e);
    } finally {
      views.loadingView = false;
    }
  }

  async showAllFeed(all: boolean) {
    if (this.feedAll === all) return;
    this.feedAll = all;
    this.feed = null;
    await this.loadFeed();
  }

  /** Marks feed tracks seen (or new again); they stay listed until the feed reloads. */
  async markSeen(tracks: TrackRow[], seen: boolean) {
    const ids = new Set(tracks.filter((t) => t.feed && t.feed.seen !== seen).map((t) => t.id));
    if (ids.size === 0) return;
    const mark = (t: TrackRow) => (ids.has(t.id) && t.feed ? { ...t, feed: { ...t.feed, seen } } : t);
    if (this.feed) this.feed = this.feed.map(mark);
    const player = this.#app.player;
    if (player.nowPlaying) player.nowPlaying = mark(player.nowPlaying);
    try {
      this.feedUnseen = await this.#app.backend.setFeedSeen([...ids], seen);
    } catch (e) {
      notify('error', `Couldn't update the feed: ${errorMessage(e)}`);
    }
  }
}
