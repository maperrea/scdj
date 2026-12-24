// Changing rows in place wherever a track is listed: the likes, the feed, the playlists, the
// crates, the library's paged list, the search results, the play queue and the playing track.
import { errorMessage } from '@scdj/backend';
import type { Playability, TrackRow } from '@scdj/types';
import { patchRows, type RowChange } from '../patchRows';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

export class Rows {
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /**
   * Changes rows wherever they are listed. Lists are never reloaded for that, as rows would
   * shift under the queue while previewing.
   */
  update(change: RowChange) {
    const { views, feed, library, sc, player } = this.#app;
    if (views.likes) views.likes = patchRows(views.likes, change);
    if (feed.feed) feed.feed = patchRows(feed.feed, change);
    for (const lists of [views.playlistTracks, views.crateTracks, sc.remoteTracks]) {
      for (const [id, rows] of Object.entries(lists)) lists[id] = patchRows(rows, change);
    }
    if (sc.scSearch) sc.scSearch.tracks = patchRows(sc.scSearch.tracks, change);
    library.paged.update(change);
    player.queue.update(change);
    [player.nowPlaying] = patchRows([player.nowPlaying], change);
  }

  /** `update` with the changes by track id. */
  patchRows(changes: Map<number, Partial<TrackRow>>) {
    this.update((t) => changes.get(t.id));
  }

  /** Updates a track's playability (only where it is `only`, if given). */
  setPlayability(trackId: number, playability: Playability, only?: Playability) {
    this.update((t) =>
      t.id === trackId && t.playability !== playability && (!only || t.playability === only)
        ? { playability }
        : undefined,
    );
  }

  /** Puts a track that isn't in the library into it. */
  async addToLibrary(track: TrackRow) {
    const { backend, library, details } = this.#app;
    try {
      library.libraryTotal = await backend.addToLibrary([track.id]);
      this.patchRows(new Map([[track.id, { inLibrary: true }]]));
      details.detailsVersion++;
      void library.loadLibraryCounts();
      notify('success', `Added “${track.title}” to the library.`);
    } catch (e) {
      notify('error', `Couldn't add “${track.title}” to the library: ${errorMessage(e)}`);
    }
  }
}
