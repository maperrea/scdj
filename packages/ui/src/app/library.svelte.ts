// The local library (SQLite via scdj-core), loaded page by page: the paged lists of its
// views, the counts for the sidebar and the account it belongs to.
import { untrack } from 'svelte';
import { errorMessage, type ScdjBackend } from '@scdj/backend';
import type { LibraryScope, LinkedAccount, TagFilterDto, ValueFilterDto } from '@scdj/types';
import { PagedTracks, type PagedSource } from '../pagedTracks.svelte';
import { isActive } from '../tagFilter';
import { isActive as isValueActive } from '../valueFilter';
import { valueFilter } from '../valueFilter.svelte';
import { tags } from '../tags.svelte';
import { notify } from '../toasts.svelte';
import { trackTable } from '../trackTable.svelte';
import type { View } from '../types';
import type { AppState } from './appState.svelte';

/** The tag filter for a request (none while no tag is selected). */
export const activeTagFilter = (): TagFilterDto | undefined =>
  isActive(tags.filter) ? { ...tags.filter } : undefined;

/** The value filter for a request (none while no limit is set); a copy, so it stays as it was. */
export const activeValueFilter = (): ValueFilterDto | undefined =>
  isValueActive(valueFilter.filter)
    ? { ...valueFilter.filter, keys: [...valueFilter.filter.keys] }
    : undefined;

/** Where a paged library list gets its rows (the scope and filters are read when a request starts). */
export const pagedSource = (
  backend: ScdjBackend,
  scope: () => LibraryScope | undefined,
  tagFilter: () => TagFilterDto | undefined = activeTagFilter,
  valuesFilter: () => ValueFilterDto | undefined = activeValueFilter,
): PagedSource => ({
  page: (query, offset, limit) =>
    backend.libraryPage(offset, limit, query, scope(), undefined, tagFilter(), valuesFilter()),
  count: (query) => backend.libraryCount(query, scope(), tagFilter(), valuesFilter()),
  order: (query, sort) => backend.libraryOrder(query, scope(), sort, tagFilter(), valuesFilter()),
  rows: (ids) => backend.libraryRows(ids),
});

const scopeOfView = (v: View): LibraryScope =>
  v.kind === 'tag' ? { kind: 'tag', tagId: v.id } : { kind: 'all' };

/** Untagged right now (for the sidebar count). */
const UNTAGGED_NOW: LibraryScope = { kind: 'untagged', asOf: null };

export class LibraryState {
  readonly #app!: AppState;
  readonly library: PagedTracks;
  /**
   * The library's tracks never played ("Not heard yet"), as the play history was at
   * `notHeardMark`: tracks heard since stay listed, so paging doesn't shift under the queue.
   */
  readonly notHeard: PagedTracks;
  /**
   * Library tracks without any tag, as tags were at `untaggedMark`: tracks tagged while it
   * is shown stay listed until it reloads, so paging doesn't shift.
   */
  readonly untagged: PagedTracks;
  /**
   * Library tracks with one tag or any tag below it (the tag views). Like the
   * untagged view, rows stay listed when untagged until the list reloads.
   */
  readonly tagged: PagedTracks;
  /** The scope `tagged` lists: set when the tag view opens, so pages in flight keep their own. */
  taggedScope: LibraryScope = { kind: 'all' };
  untaggedMark = 0;
  notHeardMark = 0;
  /** Tracks never played as of `notHeardMark` (unfiltered): what the view's count is out of. */
  notHeardViewTotal = $state<number | null>(null);
  /** All tracks in the local library (unfiltered). */
  libraryTotal = $state<number | null>(null);
  /** All never-played tracks in the library (unfiltered). */
  notHeardTotal = $state<number | null>(null);
  /** All untagged tracks in the library (unfiltered). */
  untaggedTotal = $state<number | null>(null);
  /** The SoundCloud account the library belongs to (after the first import). */
  linkedAccount = $state<LinkedAccount | null>(null);
  /** Likes and playlists come from the library (works offline), except while browsing a profile. */
  fromLibrary = $derived(this.#app.session.profile === null && this.linkedAccount !== null);
  #libraryFilterTimer: ReturnType<typeof setTimeout> | undefined;
  #lastLibraryQuery = '';
  #lastFilterKey = '';

  constructor(app: AppState) {
    this.#app = app;
    const { backend } = app;
    this.library = new PagedTracks(pagedSource(backend, () => undefined));
    this.notHeard = new PagedTracks(pagedSource(backend, () => this.notHeardScope()));
    this.untagged = new PagedTracks(pagedSource(backend, () => this.untaggedScope()));
    this.tagged = new PagedTracks(pagedSource(backend, () => this.taggedScope));
    // Filtering the library runs in the database; wait until typing pauses.
    $effect(() => {
      const query = app.views.search;
      if (!app.views.isPaged || query === this.#lastLibraryQuery) return;
      clearTimeout(this.#libraryFilterTimer);
      this.#libraryFilterTimer = setTimeout(() => {
        this.#lastLibraryQuery = query;
        void this.resetPaged(query);
      }, 200);
    });
    // A tag or value filter change reloads the list at once (the popovers debounce typing themselves).
    $effect(() => {
      const key = app.views.filterKey;
      const paged = app.views.isPaged;
      if (key === this.#lastFilterKey) return;
      this.#lastFilterKey = key;
      if (paged) void this.resetPaged(untrack(() => app.views.search));
    });
  }

  notHeardScope = (): LibraryScope => ({ kind: 'notHeard', asOf: this.notHeardMark });
  untaggedScope = (): LibraryScope => ({ kind: 'untagged', asOf: this.untaggedMark });

  /** Reloads the library's list (the "Not heard yet" or "Untagged" one when that is shown) and the counts. */
  async reloadLibrary() {
    // The list resets first (its synchronous part clears the rows), so a switch between
    // tag views never shows the old rows under the new header while the counts load.
    const reset = this.resetPaged(this.#app.views.search);
    await Promise.all([this.loadLibraryCounts(), reset]);
  }

  /** Reloads the "Not heard yet" list as of now. */
  async resetNotHeard(query: string) {
    const backend = this.#app.backend;
    try {
      this.notHeardMark = await backend.playHistoryMark();
      this.notHeardViewTotal = await backend.libraryCount(undefined, this.notHeardScope());
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
    await this.notHeard.reset(query, trackTable.sort);
  }

  /** Reloads the "Untagged" list as of now. */
  async resetUntagged(query: string) {
    try {
      this.untaggedMark = await this.#app.backend.tagMark();
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
    await this.untagged.reset(query, trackTable.sort);
  }

  async resetPaged(query: string) {
    const view = this.#app.views.view;
    if (view.kind === 'notHeard') await this.resetNotHeard(query);
    else if (view.kind === 'untagged') await this.resetUntagged(query);
    else if (view.kind === 'tag') {
      this.taggedScope = scopeOfView(view);
      await this.tagged.reset(query, trackTable.sort);
    } else await this.library.reset(query, trackTable.sort);
  }

  async loadLibraryCounts() {
    const backend = this.#app.backend;
    try {
      this.libraryTotal = await backend.libraryCount();
      this.notHeardTotal = await backend.libraryCount(undefined, { kind: 'notHeard', asOf: null });
      this.untaggedTotal = await backend.libraryCount(undefined, UNTAGGED_NOW);
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
  }

  async loadLinkedAccount() {
    try {
      const info = await this.#app.backend.libraryInfo();
      this.linkedAccount = info.account;
      this.#app.feed.feedUnseen = info.feedUnseen;
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
    }
  }

  /** Refreshes the sidebar counts a new track (or play) can change. */
  async refreshNotHeardCount() {
    const backend = this.#app.backend;
    try {
      this.notHeardTotal = await backend.libraryCount(undefined, { kind: 'notHeard', asOf: null });
      this.untaggedTotal = await backend.libraryCount(undefined, UNTAGGED_NOW);
    } catch {
      // The count is refreshed again with the next reload.
    }
  }
}
