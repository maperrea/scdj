// A long track list that is loaded page by page as it scrolls (the local library can
// hold 50k+ tracks). Rows not loaded yet are `null`; the table shows placeholders.
import { errorMessage, type LibraryQuery, type ScdjBackend } from '@scdj/backend';
import type { TrackRow, TrackSortDto } from '@scdj/types';
import { patchRows, type RowChange } from './patchRows';

const PAGE_SIZE = 200;

/**
 * A listing of the library. The natural order pages by offset. A sorted list takes a
 * snapshot of the order when it starts and loads rows by id, so rows don't skip or repeat
 * when their sort values change while it is shown.
 */
export class PagedTracks {
  /** One entry per track; `null` until its page has loaded. */
  rows = $state.raw<(TrackRow | null)[]>([]);
  /** Number of tracks in the listing; `null` while counting. */
  count = $state<number | null>(null);
  error = $state<string | null>(null);

  readonly backend: ScdjBackend;
  #query: LibraryQuery | null = null;
  #sort: TrackSortDto | null = null;
  /** The snapshot's ids when sorted; pages load by slices of it. */
  #order: number[] | null = null;
  #generation = 0;
  /** Pages loading or loaded: the promise settles when the load does. */
  #requested = new Map<number, Promise<void>>();

  constructor(backend: ScdjBackend) {
    this.backend = backend;
  }

  /** What the rows were (or are being) loaded for; `null` before the first `reset` and after `clear`. */
  get query(): LibraryQuery | null {
    return this.#query;
  }

  /** The sort the rows were (or are being) loaded in. */
  get sort(): TrackSortDto | null {
    return this.#sort;
  }

  /** The snapshot of the order, when sorted (once loaded). */
  get order(): number[] | null {
    return this.#order;
  }

  /** Empties the list and drops the loads in flight. */
  clear(): void {
    this.#generation++;
    this.#query = null;
    this.#sort = null;
    this.#order = null;
    this.#requested = new Map();
    this.count = null;
    this.error = null;
    this.rows = [];
  }

  /**
   * Starts over with another query or sort. `order` hands over a snapshot that was taken
   * already (e.g. by the list shown).
   */
  async reset(query: LibraryQuery, sort: TrackSortDto | null, order?: number[] | null): Promise<void> {
    this.clear();
    const generation = this.#generation;
    this.#query = query;
    this.#sort = sort;
    try {
      const ids = sort && (order ?? (await this.backend.libraryOrder(query, sort)));
      const count = ids ? ids.length : await this.backend.libraryCount(query);
      if (generation !== this.#generation) return;
      this.#order = ids;
      this.count = count;
      this.rows = new Array(count).fill(null);
      await this.ensure(0, PAGE_SIZE);
    } catch (e) {
      if (generation === this.#generation) this.error = errorMessage(e);
    }
  }

  /** Changes loaded rows in place (no reload, so the list doesn't shift). */
  update(change: RowChange): void {
    this.rows = patchRows(this.rows, change);
  }

  /** Makes sure rows `start..end` are loaded; waits for pages that are already loading. */
  async ensure(start: number, end: number): Promise<void> {
    const { count } = this;
    if (count === null || Math.min(end, count) <= start) return;
    const first = Math.floor(start / PAGE_SIZE);
    const last = Math.floor((Math.min(end, count) - 1) / PAGE_SIZE);
    const loads: Promise<void>[] = [];
    for (let page = first; page <= last; page++) {
      let load = this.#requested.get(page);
      if (!load) {
        load = this.#load(page);
        this.#requested.set(page, load);
      }
      loads.push(load);
    }
    await Promise.all(loads);
  }

  async #load(page: number): Promise<void> {
    const generation = this.#generation;
    const offset = page * PAGE_SIZE;
    try {
      const tracks = this.#order
        ? await this.backend.libraryRows(this.#order.slice(offset, offset + PAGE_SIZE))
        : await this.backend.libraryPage(this.#query ?? {}, offset, PAGE_SIZE);
      if (generation !== this.#generation) return; // a newer reset happened
      const rows = this.rows.slice();
      tracks.forEach((track, i) => (rows[offset + i] = track));
      this.rows = rows;
    } catch (e) {
      if (generation !== this.#generation) return;
      this.#requested.delete(page); // try again next time it's visible
      this.error = errorMessage(e);
    }
  }
}
