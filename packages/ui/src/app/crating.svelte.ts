// Crates (P4.7): adding tracks to them (menu, hotkey, drag and drop), arranging a crate's
// tracks, and making, renaming, moving and deleting crates and folders. The crate list
// itself lives in `crates.svelte.ts`.
import { untrack } from 'svelte';
import { errorMessage } from '@scdj/backend';
import type { TrackRow } from '@scdj/types';
import { bindingFor, formatBinding } from '../keybindings.svelte';
import { crates } from '../crates.svelte';
import { syncedIndex } from '../queueSync';
import { notify } from '../toasts.svelte';
import { trackTable } from '../trackTable.svelte';
import type { AppState } from './appState.svelte';

const GROUP = 'crate';

function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? '' : 's'}`;
}

export class Crating {
  /** Changes run one after the other: each one reads the state the last one left. */
  #chain: Promise<void> = Promise.resolve();
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
    // A crate view whose crate was deleted falls back to All tracks.
    $effect(() => {
      const current = app.views.view;
      if (current.kind === 'crate' && crates.loaded && crates.byId.get(current.id)?.kind !== 'crate') {
        untrack(() => void app.views.selectView({ kind: 'library' }));
      }
    });
  }

  /** Jobs queued or running (a reorder reloads the list only when it was the last). */
  #pending = 0;

  /** Runs a job after the earlier ones; a failing job can't stop the later ones. */
  #queue(job: () => Promise<void>): Promise<void> {
    this.#pending++;
    this.#chain = this.#chain
      .then(job)
      .catch((e: unknown) => notify('error', errorMessage(e), [], GROUP))
      .finally(() => this.#pending--);
    return this.#chain;
  }

  /** The play queue follows the order of the crate shown, if it was made from it. */
  #syncQueue(crateId: string) {
    const { views, player } = this.#app;
    const view = views.view;
    if (view.kind !== 'crate' || view.id !== crateId) return;
    const key = player.listKey();
    if (!player.queue.matches(key)) return;
    const rows = views.filtered.filter((t): t is TrackRow => !!t);
    const queue = player.queue;
    const oldIds: number[] = [];
    for (let i = 0; i < queue.length; i++) oldIds.push(queue.loadedRow(i)?.id ?? -1);
    const current = player.nowPlaying?.id ?? oldIds[queue.index] ?? null;
    const index = syncedIndex(
      oldIds,
      queue.index,
      current,
      rows.map((t) => t.id),
    );
    queue.setRows(key, rows, index);
  }

  // ---- Tracks ----

  /** Adds tracks (the selection, else the detail panel's track) to a crate, and to the library. */
  addToCrate(crateId: string, rows: TrackRow[] = this.#app.details.tagTargets): Promise<void> {
    const ids = [...new Set(rows.filter((t) => !t.unavailable).map((t) => t.id))];
    if (ids.length === 0) return Promise.resolve();
    return this.#queue(() => this.#add(crateId, ids, rows));
  }

  async #add(crateId: string, ids: number[], asked: TrackRow[]) {
    const { backend, views, library, rows, details } = this.#app;
    const name = crates.byId.get(crateId)?.name ?? 'the crate';
    let result;
    try {
      result = await backend.addToCrate(crateId, ids);
    } catch (e) {
      notify('error', `Couldn't add to “${name}”: ${errorMessage(e)}`, [], GROUP);
      // Part of it may have been done (tracks added to the library): show what is stored.
      await Promise.all([crates.load(backend), library.loadLibraryCounts()]);
      return;
    }
    crates.lastCrateId = crateId;
    rows.patchRows(new Map(result.inLibrary.map((id) => [id, { inLibrary: true }])));
    const what =
      ids.length === 1 && result.added === 1
        ? `“${asked.find((t) => t.id === ids[0])?.title ?? 'track'}”`
        : plural(result.added, 'track');
    if (result.added === 0) {
      notify('info', ids.length === 1 ? `Already in “${name}”` : `All already in “${name}”`, [], GROUP);
    } else if (result.added < ids.length) {
      notify('info', `Added ${what} to “${name}” (${ids.length - result.added} already in it)`, [], GROUP);
    } else {
      notify('info', `Added ${what} to “${name}”`, [], GROUP);
    }
    details.detailsVersion++;
    await Promise.all([crates.load(backend), library.loadLibraryCounts()]);
    const view = views.view;
    if (view.kind === 'crate' && view.id === crateId) await views.reloadCrate(crateId);
  }

  /** The "add to last-used crate" hotkey. */
  addToLastCrate(): Promise<void> {
    const last = crates.lastCrate;
    if (!last) {
      notify(
        'info',
        'No crate picked yet: right-click a track and choose “Add to crate”, or drag it onto a crate in the sidebar.',
        [],
        GROUP,
      );
      return Promise.resolve();
    }
    return this.addToCrate(last.id);
  }

  /** Makes a crate at the top level, puts the tracks in it, and starts renaming it in the sidebar. */
  async addToNewCrate(rows: TrackRow[] = this.#app.details.tagTargets): Promise<void> {
    const id = await this.#create(null, 'crate', false);
    if (!id) return;
    await this.addToCrate(id, rows);
    crates.renamingId = id;
  }

  /**
   * Takes tracks out of the crate shown: the selected rows that are in its list, else the
   * focused row if it is. Never anything outside the list (e.g. the playing track).
   */
  removeFromCrate(): Promise<void> {
    const { views, selection } = this.#app;
    const view = views.view;
    if (view.kind !== 'crate') return Promise.resolve();
    const listed = views.filtered.filter((t): t is TrackRow => !!t);
    let rows = listed.filter((t) => selection.selectedIds.has(t.id));
    if (rows.length === 0) rows = listed.filter((t) => t.id === selection.selectedId);
    if (rows.length === 0) return Promise.resolve();
    const ids = rows.map((t) => t.id);
    return this.#queue(() => this.#remove(view.id, ids));
  }

  async #remove(crateId: string, ids: number[]) {
    const { backend, views, selection, details, library } = this.#app;
    const name = crates.byId.get(crateId)?.name ?? 'the crate';
    const gone = new Set(ids);
    const firstIndex = views.filtered.findIndex((t) => t && gone.has(t.id));
    let removed: number;
    try {
      removed = await backend.removeFromCrate(crateId, ids);
    } catch (e) {
      notify('error', `Couldn't remove from “${name}”: ${errorMessage(e)}`, [], GROUP);
      return;
    }
    if (removed === 0) {
      notify('info', `Not in “${name}”`, [], GROUP);
      return;
    }
    const list = views.crateTracks[crateId];
    if (list) {
      views.invalidateCrateReads(crateId);
      views.crateTracks[crateId] = list.filter((t) => !gone.has(t.id));
    }
    // Keep the keyboard flow: the focus moves to the row that took the place of the first one removed.
    if (views.view.kind === 'crate' && views.view.id === crateId) {
      const after = views.filtered;
      if (after.length && firstIndex >= 0) selection.focusRow(after[Math.min(firstIndex, after.length - 1)]);
      else if (!after.length) selection.selectedId = null;
    }
    this.#syncQueue(crateId);
    notify('info', `Removed ${plural(removed, 'track')} from “${name}”`, [], GROUP);
    details.detailsVersion++;
    await Promise.all([crates.load(backend), library.loadLibraryCounts()]);
  }

  /** Removes one track from a given crate (the detail panel's ×). */
  async removeTrackFrom(crateId: string, track: TrackRow): Promise<void> {
    const { backend, views, details } = this.#app;
    const name = crates.byId.get(crateId)?.name ?? 'the crate';
    await this.#queue(async () => {
      let removed: number;
      try {
        removed = await backend.removeFromCrate(crateId, [track.id]);
      } catch (e) {
        notify('error', `Couldn't remove from “${name}”: ${errorMessage(e)}`, [], GROUP);
        return;
      }
      notify(
        'info',
        removed === 0 ? `Not in “${name}”` : `Removed “${track.title}” from “${name}”`,
        [],
        GROUP,
      );
      details.detailsVersion++;
      await crates.load(backend);
      const view = views.view;
      if (view.kind === 'crate' && view.id === crateId) {
        await views.reloadCrate(crateId);
        this.#syncQueue(crateId);
      }
    });
  }

  /**
   * The track a drop right after `afterId` goes before: its successor in the whole crate
   * (not just the rows a filter shows), skipping the tracks being moved; `null` at the end.
   */
  successorInCrate(afterId: number, skip: ReadonlySet<number>): number | null {
    const view = this.#app.views.view;
    const full = view.kind === 'crate' ? this.#app.views.crateTracks[view.id] : undefined;
    if (!full) return null;
    for (let i = full.findIndex((t) => t.id === afterId) + 1; i > 0 && i < full.length; i++) {
      if (!skip.has(full[i].id)) return full[i].id;
    }
    return null;
  }

  /** Whether the crate shown can be reordered right now; says why not when it can't. */
  canReorder(): boolean {
    if (this.#app.views.view.kind !== 'crate') return false;
    if (trackTable.sort) {
      notify('info', 'Clear the sort to reorder the crate', [], GROUP);
      return false;
    }
    return true;
  }

  /**
   * Moves tracks of the crate shown, keeping their order, to just before `before` (`null`:
   * the end). The list changes at once (so the next key press sees the new order); the
   * library follows, and the list is read again when nothing else is waiting.
   */
  moveInCrate(ids: number[], before: number | null): Promise<void> {
    const { views, backend } = this.#app;
    const view = views.view;
    const list = view.kind === 'crate' ? views.crateTracks[view.id] : undefined;
    if (view.kind !== 'crate' || !list || ids.length === 0) return Promise.resolve();
    const crateId = view.id;
    const byId = new Map(list.map((t) => [t.id, t]));
    const moved = [...new Set(ids)].map((id) => byId.get(id)).filter((t): t is TrackRow => !!t);
    const movedIds = new Set(moved.map((t) => t.id));
    const rest = list.filter((t) => !movedIds.has(t.id));
    const at = before === null ? rest.length : rest.findIndex((t) => t.id === before);
    if (moved.length === 0 || at < 0) return Promise.resolve();
    views.invalidateCrateReads(crateId);
    views.crateTracks[crateId] = [...rest.slice(0, at), ...moved, ...rest.slice(at)];
    this.#syncQueue(crateId);
    return this.#queue(async () => {
      let failed = false;
      try {
        await backend.moveInCrate(
          crateId,
          moved.map((t) => t.id),
          before,
        );
      } catch (e) {
        failed = true;
        notify('error', `Couldn't move: ${errorMessage(e)}`, [], GROUP);
      }
      if (failed || this.#pending <= 1) {
        await views.reloadCrate(crateId);
        this.#syncQueue(crateId);
      }
    });
  }

  /** Moves the selected tracks one row up or down in the crate shown. */
  moveSelection(delta: -1 | 1): Promise<void> {
    const { views, selection } = this.#app;
    if (!this.canReorder()) return Promise.resolve();
    const list = views.filtered.filter((t): t is TrackRow => !!t);
    const ids = selection.selectedIds;
    const picked = list.filter((t) => ids.has(t.id));
    if (picked.length === 0) return Promise.resolve();
    if (delta < 0) {
      const above = list[list.indexOf(picked[0]) - 1];
      return above
        ? this.moveInCrate(
            picked.map((t) => t.id),
            above.id,
          )
        : Promise.resolve();
    }
    const lastRow = picked[picked.length - 1];
    const moved = picked.map((t) => t.id);
    const skip = new Set(moved);
    // The row to go below: the next visible one, or (a filter hides the rest) the next in the crate.
    const nextId = list[list.indexOf(lastRow) + 1]?.id ?? this.successorInCrate(lastRow.id, skip);
    if (nextId === null) return Promise.resolve();
    // Right after it, in the whole crate (a filter may hide rows in between).
    return this.moveInCrate(moved, this.successorInCrate(nextId, skip));
  }

  // ---- Crates and folders ----

  /** Opens a sidebar section or folder (removes its key from the collapsed list). */
  #expand(...keys: string[]) {
    const { ui } = this.#app;
    if (keys.some((k) => ui.sidebarCollapsed.includes(k))) {
      ui.collapseSidebar(ui.sidebarCollapsed.filter((k) => !keys.includes(k)));
    }
  }

  async #create(parentId: string | null, kind: 'folder' | 'crate', rename: boolean): Promise<string | null> {
    const { backend } = this.#app;
    const name = crates.freeName(parentId, kind === 'folder' ? 'New folder' : 'New crate');
    let id: string;
    try {
      id = await backend.createCrate(parentId, name, kind);
    } catch (e) {
      notify('error', `Couldn't create the ${kind}: ${errorMessage(e)}`);
      return null;
    }
    await crates.load(backend);
    this.#expand('crates', ...(parentId ? crates.ancestry(parentId).map((c) => `crate:${c.id}`) : []));
    if (rename) crates.renamingId = id;
    return id;
  }

  /** Makes a crate or folder with a free default name and starts renaming it. */
  createItem(parentId: string | null, kind: 'folder' | 'crate'): Promise<string | null> {
    return this.#create(parentId, kind, true);
  }

  /** Saves a new name; `false` (refused, with a toast) puts the old one back. */
  async renameItem(id: string, name: string): Promise<boolean> {
    const { backend } = this.#app;
    try {
      await backend.renameCrate(id, name);
    } catch (e) {
      notify('error', `Couldn't rename: ${errorMessage(e)}`);
      return false;
    } finally {
      await crates.load(backend);
    }
    this.#app.details.detailsVersion++;
    return true;
  }

  async moveItem(id: string, parentId: string | null): Promise<void> {
    const { backend } = this.#app;
    const item = crates.byId.get(id);
    if (!item || item.parentId === parentId) return;
    try {
      await backend.moveCrate(id, parentId);
    } catch (e) {
      notify('error', `Couldn't move “${item.name}”: ${errorMessage(e)}`);
      return;
    }
    await crates.load(backend);
    if (parentId) this.#expand(...crates.ancestry(parentId).map((c) => `crate:${c.id}`));
    this.#app.details.detailsVersion++;
  }

  async deleteItem(id: string): Promise<void> {
    const { backend, views, details } = this.#app;
    const item = crates.byId.get(id);
    try {
      await backend.deleteCrate(id);
    } catch (e) {
      notify('error', `Couldn't delete: ${errorMessage(e)}`);
      return;
    }
    await crates.load(backend);
    for (const key of Object.keys(views.crateTracks))
      if (!crates.byId.has(key)) delete views.crateTracks[key];
    details.detailsVersion++;
    if (item) notify('info', `Deleted ${item.kind} “${item.name}”`, [], GROUP);
  }

  /** The key hint for menus: " (A)" style text, or `undefined` when unbound. */
  hint(action: 'addToLastCrate' | 'removeFromCrate'): string | undefined {
    const binding = bindingFor(action);
    return binding ? formatBinding(binding) : undefined;
  }
}
