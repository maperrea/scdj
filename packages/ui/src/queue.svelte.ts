// The play queue: the list of the view a track was started from. Navigating elsewhere
// doesn't change it; playing a track from another view replaces it. Next and previous
// skip tracks that can't be played, and stop at the ends (no wrap-around).
import type { TrackRow, TrackSortDto } from '@scdj/types';
import { PagedTracks, type PagedSource } from './pagedTracks.svelte';

/** A row that is known not to play (deleted, private, blocked, DRM-only). */
export function isPlayable(track: TrackRow): boolean {
  return !track.unavailable && track.playability !== 'blocked' && track.playability !== 'drm';
}

export class PlayQueue {
  /** Position of the current track; -1 when there is no queue. */
  index = $state(-1);
  length = $state(0);
  /** Identifies the list the queue came from (see `matches`). */
  #key: string | null = null;
  /** Rows of a snapshot of a SoundCloud view. */
  #rows: TrackRow[] | null = null;
  /** The library, which is too long to copy: it is loaded page by page. */
  #paged: PagedTracks | null = null;
  #ready: Promise<void> = Promise.resolve();
  /** Tracks that turned out not to play, skipped from now on. */
  #unplayable = new Set<number>();
  /** Changes with every new list, so a slow lookup knows it was overtaken. */
  #epoch = 0;

  get hasPrevious(): boolean {
    return this.index > 0;
  }

  get hasNext(): boolean {
    return this.index < this.length - 1;
  }

  /** The queue holds the list shown under `key`. */
  matches(key: string): boolean {
    return this.#key === key;
  }

  /** Queues a snapshot of a list, starting at `index`. */
  setRows(key: string, rows: TrackRow[], index: number): void {
    this.#reset(key, index);
    this.#rows = rows;
    this.length = rows.length;
  }

  /**
   * Queues the library as filtered by `query` and sorted by `sort`, starting at `index`.
   * It gets its own paged list, so changing the library's filter afterwards doesn't touch
   * the queue; `order` is the snapshot of the list shown, so both follow the same order.
   */
  setLibrary(
    key: string,
    source: PagedSource,
    query: string,
    sort: TrackSortDto | null,
    order: number[] | null,
    index: number,
  ): void {
    this.#reset(key, index);
    const paged = new PagedTracks(source);
    this.#paged = paged;
    this.#ready = paged.reset(query, sort, order ?? undefined).then(() => {
      if (this.#paged === paged) this.length = paged.count ?? 0;
    });
  }

  clear(): void {
    this.#reset(null, -1);
    this.length = 0;
  }

  /** The current track was the one at `index` (it was played by hand, e.g. by clicking). */
  moveTo(index: number): void {
    this.#epoch++; // a step that is still looking was relative to the old position
    this.index = index;
  }

  /** The queued row at `index`, if it is loaded. */
  loadedRow(index: number): TrackRow | null {
    return (this.#rows ? this.#rows[index] : this.#paged?.rows[index]) ?? null;
  }

  /** Changes the queued row of a track in place (e.g. its play count). */
  patchRow(trackId: number, change: Partial<TrackRow>): void {
    if (this.#rows) {
      this.#rows = this.#rows.map((t) => (t.id === trackId ? { ...t, ...change } : t));
    }
    this.#paged?.patch(trackId, change);
  }

  /** Changes several queued rows in place, in one pass. */
  patchMany(changes: Map<number, Partial<TrackRow>>): void {
    if (this.#rows) {
      this.#rows = this.#rows.map((t) => {
        const change = changes.get(t.id);
        return change ? { ...t, ...change } : t;
      });
    }
    this.#paged?.patchMany(changes);
  }

  /** Skip this track from now on. */
  markUnplayable(id: number): void {
    this.#unplayable.add(id);
  }

  /** Moves to the next playable track and returns it; `null` at the end. */
  next(): Promise<TrackRow | null> {
    return this.#step(1, true);
  }

  /** Moves to the previous playable track and returns it; `null` at the start. */
  previous(): Promise<TrackRow | null> {
    return this.#step(-1, true);
  }

  /** The next playable track, without moving. */
  peekNext(): Promise<TrackRow | null> {
    return this.#step(1, false);
  }

  #reset(key: string | null, index: number) {
    this.#epoch++;
    this.#key = key;
    this.index = index;
    this.#rows = null;
    this.#paged = null;
    this.#ready = Promise.resolve();
    this.#unplayable = new Set();
  }

  async #step(direction: 1 | -1, move: boolean): Promise<TrackRow | null> {
    const epoch = this.#epoch;
    await this.#ready;
    if (epoch !== this.#epoch) return null;
    for (let i = this.index + direction; i >= 0 && i < this.length; i += direction) {
      const row = await this.#at(i);
      if (epoch !== this.#epoch) return null;
      if (!row) return null; // not loadable (offline, error): don't go through all the rest
      if (isPlayable(row) && !this.#unplayable.has(row.id)) {
        if (move) this.index = i;
        return row;
      }
    }
    return null;
  }

  async #at(i: number): Promise<TrackRow | null> {
    if (this.#rows) return this.#rows[i] ?? null;
    const paged = this.#paged;
    if (!paged) return null;
    if (!paged.rows[i]) await paged.ensure(i, i + 1);
    return paged.rows[i] ?? null;
  }
}
