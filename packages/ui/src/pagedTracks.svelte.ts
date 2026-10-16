// A long track list that is loaded page by page as it scrolls (the local library can
// hold 50k+ tracks). Rows not loaded yet are `null`; the table shows placeholders.
import { errorMessage } from '@scdj/backend';
import type { TrackRow, TrackSortDto } from '@scdj/types';

export type LoadPage = (query: string, offset: number, limit: number) => Promise<TrackRow[]>;
export type LoadCount = (query: string) => Promise<number>;
/** A snapshot of a sorted listing: the ids of all its tracks in order. */
export type LoadOrder = (query: string, sort: TrackSortDto) => Promise<number[]>;
/** The rows for a slice of a snapshot, in the order given. */
export type LoadRows = (ids: number[]) => Promise<TrackRow[]>;

/**
 * Where a paged list gets its rows. The natural order pages by offset. A sorted list
 * takes a snapshot of the order when it starts (`order`) and loads rows by id (`rows`), so
 * rows don't skip or repeat when their sort values change while it is shown.
 */
export interface PagedSource {
  page: LoadPage;
  count: LoadCount;
  order: LoadOrder;
  rows: LoadRows;
}

export class PagedTracks {
  /** One entry per track; `null` until its page has loaded. */
  rows = $state.raw<(TrackRow | null)[]>([]);
  /** Number of tracks matching the current query; `null` while counting. */
  count = $state<number | null>(null);
  error = $state<string | null>(null);

  #query = '';
  #sort: TrackSortDto | null = null;
  /** The snapshot's ids when sorted; pages load by slices of it. */
  #order: number[] | null = null;
  #generation = 0;
  /** Pages loading or loaded: the promise settles when the load does. */
  #requested = new Map<number, Promise<void>>();
  #source: PagedSource;
  #pageSize: number;

  constructor(source: PagedSource, pageSize = 200) {
    this.#source = source;
    this.#pageSize = pageSize;
  }

  /** The sort the rows were (or are being) loaded in. */
  get sort(): TrackSortDto | null {
    return this.#sort;
  }

  /** The snapshot of the order, when sorted (once loaded). */
  get order(): number[] | null {
    return this.#order;
  }

  /** The query the rows were (or are being) loaded for. */
  get query(): string {
    return this.#query;
  }

  /**
   * Starts over, e.g. for a new filter or sort. The sort is kept for this round; `order`
   * hands over a snapshot that was taken already (e.g. by the list shown).
   */
  async reset(query = '', sort: TrackSortDto | null = null, order?: number[]): Promise<void> {
    const generation = ++this.#generation;
    this.#query = query;
    this.#sort = sort;
    this.#order = null;
    this.#requested = new Map();
    this.count = null;
    this.error = null;
    this.rows = [];
    try {
      let count: number;
      if (sort) {
        const ids = order ?? (await this.#source.order(query, sort));
        if (generation !== this.#generation) return;
        this.#order = ids;
        count = ids.length;
      } else {
        count = await this.#source.count(query);
        if (generation !== this.#generation) return;
      }
      this.count = count;
      this.rows = new Array(count).fill(null);
      await this.ensure(0, Math.min(count, this.#pageSize));
    } catch (e) {
      if (generation === this.#generation) this.error = errorMessage(e);
    }
  }

  /** Changes the loaded row of a track in place (no reload, so the list doesn't shift). */
  patch(trackId: number, change: Partial<TrackRow>): void {
    if (!this.rows.some((t) => t?.id === trackId)) return;
    this.rows = this.rows.map((t) => (t?.id === trackId ? { ...t, ...change } : t));
  }

  /** Like `patch`, for many tracks at once (one pass over the rows). */
  patchMany(changes: Map<number, Partial<TrackRow>>): void {
    if (!this.rows.some((t) => t && changes.has(t.id))) return;
    this.rows = this.rows.map((t) => {
      const change = t && changes.get(t.id);
      return change ? { ...t, ...change } : t;
    });
  }

  /** Makes sure rows `start..end` are loaded; waits for pages that are already loading. */
  async ensure(start: number, end: number): Promise<void> {
    if (this.count === null || end <= start) return;
    const first = Math.floor(start / this.#pageSize);
    const last = Math.floor((Math.min(end, this.count) - 1) / this.#pageSize);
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
    const offset = page * this.#pageSize;
    try {
      const order = this.#order;
      const tracks = order
        ? await this.#source.rows(order.slice(offset, offset + this.#pageSize))
        : await this.#source.page(this.#query, offset, this.#pageSize);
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
