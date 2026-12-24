// The selection in the list shown: the focused row and the rows selected with it.
import type { TrackRow } from '@scdj/types';
import type { AppState } from './appState.svelte';

export class SelectedRows {
  #selectedId = $state<number | null>(null);
  #selectedIds = $state.raw<ReadonlySet<number>>(new Set());
  /** Where a Shift-selection starts. */
  #anchorId: number | null = null;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** The focused row (the detail panel's track). */
  get selectedId(): number | null {
    return this.#selectedId;
  }

  /** The whole selection, the focused row included. */
  get selectedIds(): ReadonlySet<number> {
    return this.#selectedIds;
  }

  /** Moves the focus; a row outside the selection becomes the whole selection. */
  focus(id: number | null) {
    this.#selectedId = id;
    if (id === null || !this.#selectedIds.has(id)) this.collapse();
  }

  /** Makes the focused row the whole selection. */
  collapse() {
    const id = this.#selectedId;
    this.#selectedIds = new Set(id === null ? [] : [id]);
    this.#anchorId = id;
  }

  /** Moves the focus to a row and selects only it. */
  focusRow(track: TrackRow | null | undefined) {
    if (!track) return;
    this.#selectedId = track.id;
    this.collapse();
  }

  /** A plain click selects the row; Ctrl/Cmd toggles it; Shift extends from the anchor. */
  click(track: TrackRow, e: { shiftKey: boolean; ctrlKey: boolean; metaKey: boolean }) {
    if (e.shiftKey && this.#anchorId !== null) {
      this.#extendTo(track);
    } else if (e.ctrlKey || e.metaKey) {
      const ids = new Set(this.#selectedIds);
      this.#anchorId = track.id;
      if (!ids.delete(track.id)) {
        ids.add(track.id);
        this.#selectedId = track.id;
      } else if (this.#selectedId === track.id) {
        // The focus can't stay on a row that isn't selected.
        this.#selectedId = [...ids].pop() ?? null;
        this.#anchorId = this.#selectedId;
      }
      this.#selectedIds = ids;
    } else {
      this.focusRow(track);
    }
  }

  /** Moves the focus one row and stretches the selection from the anchor to it. */
  extendSelection(delta: number) {
    const { filtered } = this.#app.views;
    const index = filtered.findIndex((t) => t?.id === this.#selectedId);
    const track = filtered[Math.min(filtered.length - 1, Math.max(0, index + delta))];
    if (!track) return;
    if (index < 0) this.#anchorId = track.id;
    this.#extendTo(track);
  }

  /** Selects the loaded rows from the anchor to a row (just that row if the anchor isn't listed). */
  #extendTo(track: TrackRow) {
    const { filtered } = this.#app.views;
    const to = filtered.findIndex((t) => t?.id === track.id);
    const anchor = filtered.findIndex((t) => t?.id === this.#anchorId);
    const from = anchor < 0 ? to : anchor;
    const range = filtered.slice(Math.min(from, to), Math.max(from, to) + 1);
    this.#selectedIds = new Set(range.flatMap((t) => t?.id ?? []));
    this.#selectedId = track.id;
    if (anchor < 0) this.#anchorId = track.id;
  }

  selectAll() {
    const ids = this.#app.views.filtered.flatMap((t) => t?.id ?? []);
    if (ids.length === 0) return;
    this.#selectedIds = new Set(ids);
    if (this.#selectedId === null || !this.#selectedIds.has(this.#selectedId)) this.#selectedId = ids[0];
    this.#anchorId = ids[0];
  }
}
