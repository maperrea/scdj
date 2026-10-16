// How the library table looks: which optional columns show, their widths, and the sort
// order. One layout for every view; it is saved on this device (as the differences from
// the defaults, so columns added later show up on their own).
import { errorMessage, type ScdjBackend } from '@scdj/backend';
import type { TrackSortDto, TrackTableDto } from '@scdj/types';
import { COLUMN_BY_ID, COLUMNS, sortKey, type ColumnDef, type ColumnId } from './trackColumns';
import { notify } from './toasts.svelte';

class TrackTableStore {
  /** Columns shown by default that the user hid. */
  hidden = $state.raw<string[]>([]);
  /** Columns hidden by default that the user turned on. */
  shown = $state.raw<string[]>([]);
  widths = $state.raw<Record<string, number>>({});
  sort = $state.raw<TrackSortDto | null>(null);
  /** The sort as a string, for list keys. */
  sortId = $derived(sortKey(this.sort));
  #backend: ScdjBackend | null = null;
  // Set once the user changed the layout, so the saved one arriving late doesn't overwrite that.
  #touched = false;
  // Saves go one after the other, so a fast series of changes can't write an older layout last.
  #saving: Promise<void> = Promise.resolve();

  /** The layout that was saved (ignored when the user changed it meanwhile). */
  load(layout: TrackTableDto): void {
    if (this.#touched) return;
    this.hidden = layout.hidden;
    this.shown = layout.shown;
    this.widths = layout.widths;
    this.sort = layout.sort;
  }

  attach(backend: ScdjBackend): void {
    this.#backend = backend;
  }

  isVisible(id: ColumnId): boolean {
    const def = COLUMN_BY_ID.get(id);
    if (!def) return false;
    return def.defaultVisible ? !this.hidden.includes(id) : this.shown.includes(id);
  }

  /** The visible optional columns in their fixed order; `forced` ones show whatever the user chose. */
  visible(forced: readonly ColumnId[] = []): ColumnDef[] {
    return COLUMNS.filter((c) => forced.includes(c.id) || this.isVisible(c.id));
  }

  width(def: ColumnDef): number {
    return Math.max(def.min, this.widths[def.id] ?? def.width);
  }

  setVisible(id: ColumnId, visible: boolean): void {
    const def = COLUMN_BY_ID.get(id);
    if (!def || this.isVisible(id) === visible) return;
    const without = (list: string[]) => list.filter((c) => c !== id);
    // Only the difference from the default is kept.
    if (def.defaultVisible) this.hidden = visible ? without(this.hidden) : [...this.hidden, id];
    else this.shown = visible ? [...this.shown, id] : without(this.shown);
    // Hiding the sorted column goes back to the natural order.
    if (!visible && def.sort && this.sort?.column === def.sort) this.sort = null;
    this.#save();
  }

  /** Changes a width while dragging (not saved yet: call `commit` when the drag ends). */
  setWidth(def: ColumnDef, width: number): void {
    this.#touched = true;
    this.widths = { ...this.widths, [def.id]: Math.max(def.min, Math.round(width)) };
  }

  /** Back to the default width. */
  resetWidth(id: ColumnId): void {
    const rest = { ...this.widths };
    delete rest[id];
    this.widths = rest;
    this.#save();
  }

  /** Back to the default columns and widths (the sort stays). */
  resetColumns(): void {
    this.hidden = [];
    this.shown = [];
    this.widths = {};
    this.#save();
  }

  setSort(sort: TrackSortDto | null): void {
    this.sort = sort;
    this.#save();
  }

  /** Saves after a drag. */
  commit(): void {
    this.#save();
  }

  #save(): void {
    this.#touched = true;
    const backend = this.#backend;
    if (!backend) return;
    const layout: TrackTableDto = {
      hidden: this.hidden,
      shown: this.shown,
      widths: this.widths,
      sort: this.sort,
    };
    this.#saving = this.#saving
      .then(() => backend.setTrackTable(layout))
      .catch((e: unknown) => notify('error', `Couldn't save the table layout: ${errorMessage(e)}`));
  }
}

export const trackTable = new TrackTableStore();
