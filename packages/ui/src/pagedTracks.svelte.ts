// A long track list that is loaded page by page as it scrolls (the local library can
// hold 50k+ tracks). Rows not loaded yet are `null`; the table shows placeholders.
import { errorMessage } from '@scdj/backend';
import type { TrackRow } from '@scdj/types';

export type LoadPage = (query: string, offset: number, limit: number) => Promise<TrackRow[]>;
export type LoadCount = (query: string) => Promise<number>;

export class PagedTracks {
  /** One entry per track; `null` until its page has loaded. */
  rows = $state.raw<(TrackRow | null)[]>([]);
  /** Number of tracks matching the current query; `null` while counting. */
  count = $state<number | null>(null);
  error = $state<string | null>(null);

  #query = '';
  #generation = 0;
  #requested = new Set<number>();
  #loadPage: LoadPage;
  #loadCount: LoadCount;
  #pageSize: number;

  constructor(loadPage: LoadPage, loadCount: LoadCount, pageSize = 200) {
    this.#loadPage = loadPage;
    this.#loadCount = loadCount;
    this.#pageSize = pageSize;
  }

  /** Starts over, e.g. for a new filter. */
  async reset(query = ''): Promise<void> {
    const generation = ++this.#generation;
    this.#query = query;
    this.#requested = new Set();
    this.count = null;
    this.error = null;
    this.rows = [];
    try {
      const count = await this.#loadCount(query);
      if (generation !== this.#generation) return;
      this.count = count;
      this.rows = new Array(count).fill(null);
      await this.ensure(0, Math.min(count, this.#pageSize));
    } catch (e) {
      if (generation === this.#generation) this.error = errorMessage(e);
    }
  }

  /** Makes sure rows `start..end` are loaded (or loading). */
  async ensure(start: number, end: number): Promise<void> {
    if (this.count === null || end <= start) return;
    const first = Math.floor(start / this.#pageSize);
    const last = Math.floor((Math.min(end, this.count) - 1) / this.#pageSize);
    const loads: Promise<void>[] = [];
    for (let page = first; page <= last; page++) {
      if (!this.#requested.has(page)) {
        this.#requested.add(page);
        loads.push(this.#load(page));
      }
    }
    await Promise.all(loads);
  }

  async #load(page: number): Promise<void> {
    const generation = this.#generation;
    const offset = page * this.#pageSize;
    try {
      const tracks = await this.#loadPage(this.#query, offset, this.#pageSize);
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
