// The local library (SQLite via scdj-core): the paged list of its views, the counts for the
// sidebar and the account it belongs to.
import { untrack } from 'svelte';
import { errorMessage } from '@scdj/backend';
import type { LibraryScope, LinkedAccount } from '@scdj/types';
import { PagedTracks } from '../pagedTracks.svelte';
import { valueFilter } from '../valueFilter.svelte';
import { tags } from '../tags.svelte';
import { notify } from '../toasts.svelte';
import { trackTable } from '../trackTable.svelte';
import type { AppState } from './appState.svelte';

export class LibraryState {
  readonly #app!: AppState;
  /** The list of the library view shown (`Views.isPaged`); each of them loads it anew. */
  readonly paged: PagedTracks;
  /** Tracks never played when the "Not heard yet" list was loaded (unfiltered): what its count is out of. */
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
  /** The filter text the list was last asked for. */
  #askedText = '';
  #lastFilterKey = '';
  #request = 0;
  /** The latest `resetPaged` run. */
  #resetting: Promise<void> = Promise.resolve();

  constructor(app: AppState) {
    this.#app = app;
    this.paged = new PagedTracks(app.backend);
    // Filtering the library runs in the database; wait until typing pauses.
    $effect(() => {
      const text = app.views.search;
      if (!app.views.isPaged || text === this.#askedText) return;
      const timer = setTimeout(() => {
        if (text !== this.#askedText) void this.resetPaged(text);
      }, 200);
      return () => clearTimeout(timer);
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

  /** Reloads the library's list (if one is shown) and the counts. */
  async reloadLibrary() {
    await Promise.all([this.resetPaged(this.#app.views.search), this.loadLibraryCounts()]);
  }

  /** Loads the list of the library view shown from the start; nothing in another view. */
  resetPaged(text: string): Promise<void> {
    if (!this.#app.views.isPaged) return Promise.resolve();
    this.#resetting = this.#loadPaged(text);
    return this.#resetting;
  }

  /** Waits until no newer `resetPaged` run than the one waited for is going on. */
  async pagedSettled() {
    let awaited;
    do {
      awaited = this.#resetting;
      await awaited;
    } while (awaited !== this.#resetting);
  }

  async #loadPaged(text: string) {
    const request = ++this.#request;
    this.#askedText = text;
    // At once, so the rows of the view before never show under the new header.
    this.paged.clear();
    const scope = await this.#scope();
    if (request !== this.#request) return;
    await this.paged.reset(
      {
        text,
        scope,
        // Copies: the queue keeps the filters it was made with.
        tagFilter: tags.filterKey ? { ...tags.filter } : undefined,
        valueFilter: valueFilter.filterKey
          ? { ...valueFilter.filter, keys: [...valueFilter.filter.keys] }
          : undefined,
      },
      trackTable.sort,
    );
  }

  /**
   * What the library view shown lists. "Not heard yet" and "Untagged" list what they
   * matched when they were loaded: a track heard or tagged since stays, so paging doesn't
   * shift (also not under the queue).
   */
  async #scope(): Promise<LibraryScope> {
    const { backend, views } = this.#app;
    const { view } = views;
    try {
      if (view.kind === 'notHeard') {
        const scope: LibraryScope = { kind: 'notHeard', asOf: await backend.playHistoryMark() };
        this.notHeardViewTotal = await backend.libraryCount({ scope });
        return scope;
      }
      if (view.kind === 'untagged') return { kind: 'untagged', asOf: await backend.tagMark() };
    } catch (e) {
      notify('error', `Couldn't open the library: ${errorMessage(e)}`);
      if (view.kind === 'notHeard' || view.kind === 'untagged') return { kind: view.kind, asOf: null };
    }
    return view.kind === 'tag' ? { kind: 'tag', tagId: view.id } : { kind: 'all' };
  }

  /** Reads the sidebar's counts again. */
  async loadLibraryCounts() {
    const backend = this.#app.backend;
    try {
      this.libraryTotal = await backend.libraryCount();
      this.notHeardTotal = await backend.libraryCount({ scope: { kind: 'notHeard', asOf: null } });
      this.untaggedTotal = await backend.libraryCount({ scope: { kind: 'untagged', asOf: null } });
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
}
