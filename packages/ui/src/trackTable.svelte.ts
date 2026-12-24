// How the library table looks: which optional columns show, their order and widths, and the sort
// order. One layout for every view; it is saved on this device (as the differences from
// the defaults, so columns added later show up on their own).
import { errorMessage, type ScdjBackend } from '@scdj/backend';
import type { TrackSort, TrackTableLayout } from '@scdj/types';
import { COLUMN_BY_ID, DEFAULT_ORDER, sortKey, type ColumnDef, type ColumnId } from './trackColumns';
import { SerialQueue } from './serialQueue';
import { mergeOrder, moveInOrder } from './trackOrder';
import { notify } from './toasts.svelte';

class TrackTableStore {
  /** Columns shown by default that the user hid. */
  hidden = $state.raw<string[]>([]);
  /** Columns hidden by default that the user turned on. */
  shown = $state.raw<string[]>([]);
  widths = $state.raw<Record<string, number>>({});
  /** The order the user chose, empty while it is the default. */
  order = $state.raw<string[]>([]);
  /** All movable columns, hidden ones too, in their current order. */
  orderedIds = $derived(mergeOrder(this.order, DEFAULT_ORDER) as ColumnId[]);
  sort = $state.raw<TrackSort | null>(null);
  /** The sort as a string, for list keys. */
  sortId = $derived(sortKey(this.sort));
  #backend: ScdjBackend | null = null;
  // Set once the user changed the layout, so the saved one arriving late doesn't overwrite that.
  #touched = false;
  // Saves go one after the other, so a fast series of changes can't write an older layout last.
  readonly #saves = new SerialQueue();

  /** The layout that was saved (ignored when the user changed it meanwhile). */
  load(layout: TrackTableLayout): void {
    if (this.#touched) return;
    this.hidden = layout.hidden;
    this.shown = layout.shown;
    this.widths = layout.widths;
    this.order = layout.order;
    this.sort = layout.sort;
  }

  attach(backend: ScdjBackend): void {
    this.#backend = backend;
  }

  isVisible(id: ColumnId): boolean {
    const def = COLUMN_BY_ID.get(id);
    if (!def) return false;
    if (id === 'title') return true;
    return def.defaultVisible ? !this.hidden.includes(id) : this.shown.includes(id);
  }

  /** The columns shown in their order; the title and `forced` ones show whatever the user chose. */
  visible(forced: readonly ColumnId[] = []): ColumnDef[] {
    return this.orderedIds
      .filter((id) => id === 'title' || forced.includes(id) || this.isVisible(id))
      .map((id) => COLUMN_BY_ID.get(id)!);
  }

  /**
   * Moves a column before `beforeId` (`null`: after the last of `among`, the columns the
   * user sees). Saved right away.
   */
  move(id: ColumnId, beforeId: ColumnId | null, among: readonly ColumnId[]): void {
    const next = moveInOrder(this.orderedIds, id, beforeId, among);
    if (next.every((c, i) => c === this.orderedIds[i])) return;
    // Only a difference from the default is kept.
    this.order = next.every((c, i) => c === DEFAULT_ORDER[i]) ? [] : next;
    this.#save();
  }

  width(def: ColumnDef): number {
    return Math.max(def.min, this.widths[def.id] ?? def.width);
  }

  setVisible(id: ColumnId, visible: boolean): void {
    const def = COLUMN_BY_ID.get(id);
    if (!def || id === 'title' || this.isVisible(id) === visible) return;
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

  /** Back to the default columns, order and widths (the sort stays). */
  resetColumns(): void {
    this.hidden = [];
    this.shown = [];
    this.widths = {};
    this.order = [];
    this.#save();
  }

  setSort(sort: TrackSort | null): void {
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
    const layout: TrackTableLayout = {
      hidden: this.hidden,
      shown: this.shown,
      widths: this.widths,
      order: this.order,
      sort: this.sort,
    };
    void this.#saves
      .run(() => backend.setTrackTable(layout))
      .catch((e: unknown) => notify('error', `Couldn't save the table layout: ${errorMessage(e)}`));
  }
}

export const trackTable = new TrackTableStore();
