// The selection in the list shown: the focused row and the rows selected with it.
import { untrack } from 'svelte';
import type { TrackRow } from '@scdj/types';
import { rangeIds } from '../selection';
import type { AppState } from './appState.svelte';

export class SelectedRows {
  /** The focused row (the detail panel's track); `selectedIds` holds the whole selection. */
  selectedId = $state<number | null>(null);
  selectedIds = $state.raw<ReadonlySet<number>>(new Set());
  /** Where a Shift-selection starts. */
  anchorId = $state<number | null>(null);
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
    // The focused row is always part of the selection.
    $effect(() => {
      const id = this.selectedId;
      untrack(() => {
        if (id === null) this.selectedIds = new Set();
        else if (!this.selectedIds.has(id)) this.selectedIds = new Set([id]);
        if (id !== null && !this.selectedIds.has(this.anchorId ?? -1)) this.anchorId = id;
      });
    });
    // Another view keeps the focused row (it stays the detail panel's track) as the whole selection.
    $effect(() => {
      void app.views.viewKey;
      untrack(() => this.collapse());
    });
  }

  /** Makes the focused row the whole selection. */
  collapse() {
    this.selectedIds = this.selectedId === null ? new Set() : new Set([this.selectedId]);
    this.anchorId = this.selectedId;
  }

  /** Moves the focus to a row and selects only it. */
  focusRow(track: TrackRow | null | undefined) {
    if (!track) return;
    this.selectedId = track.id;
    this.selectedIds = new Set([track.id]);
    this.anchorId = track.id;
  }

  /** Moves the focus one row and stretches the selection from the anchor to it. */
  extendSelection(delta: number) {
    const filtered = this.#app.views.filtered;
    const index = filtered.findIndex((t) => t?.id === this.selectedId);
    const track = filtered[Math.min(filtered.length - 1, Math.max(0, index + delta))];
    if (!track) return;
    const anchor = index < 0 ? track.id : (this.anchorId ?? this.selectedId ?? track.id);
    this.selectedIds = new Set(rangeIds(filtered, anchor, track.id));
    this.selectedId = track.id;
    this.anchorId = anchor;
  }

  selectAll() {
    const rows = this.#app.views.filtered.filter((t): t is TrackRow => t !== null);
    if (rows.length === 0) return;
    this.selectedIds = new Set(rows.map((t) => t.id));
    if (this.selectedId === null || !this.selectedIds.has(this.selectedId)) this.selectedId = rows[0].id;
    this.anchorId = rows[0].id;
  }
}
