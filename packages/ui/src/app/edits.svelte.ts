// Changing the table: sorting, and editing a track's own fields (rating, colour, BPM...).
import { untrack } from 'svelte';
import { errorMessage } from '@scdj/backend';
import type { TrackFieldDto, TrackFieldsDto, TrackRow, TrackSortDto } from '@scdj/types';
import { notify } from '../toasts.svelte';
import { trackTable } from '../trackTable.svelte';
import type { EditTarget } from '../types';
import type { AppState } from './appState.svelte';

export class Edits {
  /** The cell being edited in the table. */
  editing = $state<EditTarget | null>(null);
  /** Edits run one after the other, like tag changes. */
  #editChain: Promise<void> = Promise.resolve();
  #appliedSort = trackTable.sortId;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
    // Another view: nothing is being edited.
    $effect(() => {
      void app.views.viewKey;
      untrack(() => (this.editing = null));
    });
    // A changed sort (a click, the saved layout arriving, a hidden sorted column) loads the
    // shown paged list again in the new order; other lists sort in the UI.
    $effect(() => {
      const id = trackTable.sortId;
      untrack(() => {
        if (id === this.#appliedSort) return;
        this.#appliedSort = id;
        if (app.views.isPaged) void app.views.paged.reset(app.views.paged.query, trackTable.sort);
      });
    });
  }

  /** Sorts the list (`null`: its own order); the paged library lists load again in the new order. */
  setSort(sort: TrackSortDto | null) {
    trackTable.setSort(sort);
  }

  /**
   * Sets a field of a track. Rating and colour of a row in a multi-selection go to the
   * whole selection; the others (energy too, which is typed) to that row only. Resolves
   * to whether it was saved (never rejects).
   */
  editField(track: TrackRow, field: TrackFieldDto): Promise<boolean> {
    const { views, selection } = this.#app;
    const selectedIds = selection.selectedIds;
    const wide = field.field === 'rating' || field.field === 'color';
    const rows =
      wide && selectedIds.size > 1 && selectedIds.has(track.id)
        ? views.filtered.filter((t): t is TrackRow => !!t && selectedIds.has(t.id))
        : [track];
    const ids = rows.filter((t) => !t.unavailable).map((t) => t.id);
    if (ids.length === 0) return Promise.resolve(false);
    const done = this.#editChain.then(() => this.#applyEdit(ids, field));
    this.#editChain = done.then(
      () => undefined,
      () => undefined,
    );
    return done.catch(() => false);
  }

  async #applyEdit(ids: number[], field: TrackFieldDto): Promise<boolean> {
    const { backend, views, library, rows, details, player } = this.#app;
    // Whether tracks outside the library are among them (editing adds those to it).
    const listed = new Map<number, TrackRow>();
    for (const t of views.filtered) if (t) listed.set(t.id, t);
    const nowPlaying = player.nowPlaying;
    if (nowPlaying) listed.set(nowPlaying.id, listed.get(nowPlaying.id) ?? nowPlaying);
    const adds = ids.some((id) => listed.get(id)?.inLibrary === false);
    let result: TrackFieldsDto[];
    try {
      result = await backend.setTrackField(ids, field);
    } catch (e) {
      notify('error', `Couldn't save: ${errorMessage(e)}`, [], 'edit');
      await library.loadLibraryCounts(); // part of it may have been done
      return false;
    }
    rows.patchRows(new Map(result.map(({ id, ...fields }) => [id, fields])));
    if (adds) {
      details.detailsVersion++;
      await library.loadLibraryCounts();
    } else if (ids.includes(details.detailTrack?.id ?? -1)) {
      details.detailsVersion++; // the panel shows the BPM
    }
    return true;
  }
}
