// Changing the table: sorting, and editing a track's own fields (rating, colour, BPM...).
import { untrack } from 'svelte';
import { errorMessage } from '@scdj/backend';
import type { TrackFieldDto, TrackFieldsDto, TrackRow } from '@scdj/types';
import { SerialQueue } from '../serialQueue';
import { notify } from '../toasts.svelte';
import { trackTable } from '../trackTable.svelte';
import { EDIT_CELLS, parseEdit } from '../trackColumns';
import type { EditCell, EditTarget } from '../types';
import type { AppState } from './appState.svelte';

export class Edits {
  /** The cell being edited in the table. */
  editing = $state<EditTarget | null>(null);
  readonly #changes = new SerialQueue();
  #appliedSort = trackTable.sortId;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
    // A changed sort (a click, the saved layout arriving, a hidden sorted column) loads the
    // shown paged list again in the new order; other lists sort in the UI.
    $effect(() => {
      const id = trackTable.sortId;
      untrack(() => {
        if (id === this.#appliedSort) return;
        this.#appliedSort = id;
        const { paged } = app.library;
        if (app.views.isPaged && paged.query) void paged.reset(paged.query, trackTable.sort);
      });
    });
  }

  /**
   * A click on a cell of the only selected row starts editing it right away. If it turns
   * into a double click, the editor closes and the track plays (`CellEditor`).
   */
  click(track: TrackRow, cell: EditCell, e: MouseEvent) {
    const { selectedId, selectedIds } = this.#app.selection;
    if (e.ctrlKey || e.metaKey || e.shiftKey || e.detail > 1) return;
    if (track.unavailable || track.id !== selectedId || selectedIds.size !== 1) return;
    this.editing = { id: track.id, cell };
  }

  /** Saves what was typed into a cell, if it changes anything. */
  commit(track: TrackRow, cell: EditCell, text: string) {
    const change = parseEdit(track, cell, text);
    if (!change) return;
    if ('error' in change) notify('error', change.error, [], 'edit');
    else void this.editField(track, change.field);
  }

  /** Tab and Shift+Tab: edits the next or previous cell of the columns shown. */
  move(track: TrackRow, cell: EditCell, delta: 1 | -1) {
    const cells = trackTable.visible(this.#app.views.forcedColumns).flatMap((c) => EDIT_CELLS[c.id] ?? []);
    const next = cells[cells.indexOf(cell) + delta];
    if (next) this.editing = { id: track.id, cell: next };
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
    return this.#changes.run(() => this.#applyEdit(ids, field)).catch(() => false);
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
    }
    return true;
  }
}
