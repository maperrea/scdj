// Changing rows in place wherever a track is listed: the likes, the feed, the playlists, the
// library's paged lists, the search results, the play queue and the playing track.
import { errorMessage } from '@scdj/backend';
import type { Playability, TrackRow } from '@scdj/types';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

export class Rows {
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** Updates a track's playability in every list (only where it is `only`, if given). */
  setPlayability(trackId: number, playability: Playability, only?: Playability) {
    const { views, feed, library, sc, player } = this.#app;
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
    if (views.likes) views.likes = update(views.likes);
    if (feed.feed) feed.feed = update(feed.feed);
    for (const [id, rows] of Object.entries(views.playlistTracks)) {
      const updated = update(rows);
      if (updated !== rows) views.playlistTracks[Number(id)] = updated;
    }
    for (const [id, rows] of Object.entries(views.crateTracks)) {
      const updated = update(rows);
      if (updated !== rows) views.crateTracks[id] = updated;
    }
    library.library.rows = update(library.library.rows);
    library.notHeard.rows = update(library.notHeard.rows);
    library.untagged.rows = update(library.untagged.rows);
    library.tagged.rows = update(library.tagged.rows);
    if (sc.scSearch) {
      const tracks = update(sc.scSearch.tracks);
      if (tracks !== sc.scSearch.tracks) sc.scSearch = { ...sc.scSearch, tracks };
    }
    for (const [id, rows] of Object.entries(sc.remoteTracks)) {
      const updated = update(rows);
      if (updated !== rows) sc.remoteTracks[Number(id)] = updated;
    }
    const nowPlaying = player.nowPlaying;
    if (nowPlaying?.id === trackId && (!only || nowPlaying.playability === only)) {
      player.nowPlaying = { ...nowPlaying, playability };
    }
  }

  /**
   * Changes rows in place wherever they are listed (a play count, tags): lists are never
   * reloaded, as rows would shift under the queue while previewing.
   */
  patchRows(changes: Map<number, Partial<TrackRow>>) {
    const { views, feed, library, sc, player } = this.#app;
    const patch = <T extends TrackRow | null>(rows: T[]): T[] =>
      rows.some((t) => t && changes.has(t.id))
        ? rows.map((t) => {
            const change = t && changes.get(t.id);
            return change ? { ...t, ...change } : t;
          })
        : rows;
    if (views.likes) views.likes = patch(views.likes);
    if (feed.feed) feed.feed = patch(feed.feed);
    for (const [key, rows] of Object.entries(views.playlistTracks)) {
      const updated = patch(rows);
      if (updated !== rows) views.playlistTracks[Number(key)] = updated;
    }
    for (const [key, rows] of Object.entries(views.crateTracks)) {
      const updated = patch(rows);
      if (updated !== rows) views.crateTracks[key] = updated;
    }
    library.library.patchMany(changes);
    library.notHeard.patchMany(changes);
    library.untagged.patchMany(changes);
    library.tagged.patchMany(changes);
    player.queue.patchMany(changes);
    if (sc.scSearch) {
      const tracks = patch(sc.scSearch.tracks);
      if (tracks !== sc.scSearch.tracks) sc.scSearch = { ...sc.scSearch, tracks };
    }
    for (const [key, rows] of Object.entries(sc.remoteTracks)) {
      const updated = patch(rows);
      if (updated !== rows) sc.remoteTracks[Number(key)] = updated;
    }
    const nowPlaying = player.nowPlaying;
    const change = nowPlaying && changes.get(nowPlaying.id);
    if (nowPlaying && change) player.nowPlaying = { ...nowPlaying, ...change };
  }

  /** Puts a track that's only in the feed into the library. */
  async addToLibrary(track: TrackRow) {
    const { backend, library, feed, sc, player } = this.#app;
    try {
      library.libraryTotal = await backend.addToLibrary([track.id]);
      void library.refreshNotHeardCount();
      const added = (t: TrackRow) => (t.id === track.id ? { ...t, inLibrary: true } : t);
      if (feed.feed) feed.feed = feed.feed.map(added);
      if (sc.scSearch) sc.scSearch = { ...sc.scSearch, tracks: sc.scSearch.tracks.map(added) };
      for (const [id, rows] of Object.entries(sc.remoteTracks)) sc.remoteTracks[Number(id)] = rows.map(added);
      if (player.nowPlaying) player.nowPlaying = added(player.nowPlaying);
      notify('success', `Added “${track.title}” to the library.`);
    } catch (e) {
      notify('error', `Couldn't add “${track.title}” to the library: ${errorMessage(e)}`);
    }
  }
}
