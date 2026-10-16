// The user's crates and folders of crates (local playlists, PLAN.md P4.7), shared by the
// sidebar, the track context menu, the detail panel, and the add-to-crate hotkey.
import { errorMessage, type ScdjBackend } from '@scdj/backend';
import type { CrateDto } from '@scdj/types';
import { notify } from './toasts.svelte';

const byName = (a: CrateDto, b: CrateDto) =>
  a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true });

class CrateStore {
  items = $state.raw<CrateDto[]>([]);
  /** Whether the crates were read at least once. */
  loaded = $state(false);
  /** The crate tracks were added to last (the target of "add to last-used crate"). */
  lastCrateId = $state<string | null>(null);
  /** The item whose name is being edited in the sidebar. */
  renamingId = $state<string | null>(null);
  byId = $derived(new Map(this.items.map((c) => [c.id, c])));
  /** The last-used crate, if it still exists. */
  lastCrate = $derived.by(() => {
    const crate = this.lastCrateId ? this.byId.get(this.lastCrateId) : undefined;
    return crate?.kind === 'crate' ? crate : undefined;
  });
  #request = 0;

  /** The items inside a folder (`null`: the top level): folders first, then crates, each by name. */
  children(parentId: string | null): CrateDto[] {
    const inside = this.items.filter((c) => c.parentId === parentId);
    return [
      ...inside.filter((c) => c.kind === 'folder').sort(byName),
      ...inside.filter((c) => c.kind === 'crate').sort(byName),
    ];
  }

  /** The item and the folders above it, outermost first. */
  ancestry(id: string): CrateDto[] {
    const chain: CrateDto[] = [];
    let at = this.byId.get(id);
    while (at && chain.length < 64) {
      chain.unshift(at);
      at = at.parentId ? this.byId.get(at.parentId) : undefined;
    }
    return chain;
  }

  /** "Folder › Sub › Crate". */
  path(id: string): string {
    return this.ancestry(id)
      .map((c) => c.name)
      .join(' › ');
  }

  /** Whether `id` is `ancestorId` or inside it. */
  isInside(id: string, ancestorId: string): boolean {
    return this.ancestry(id).some((c) => c.id === ancestorId);
  }

  /** All folders an item could move into: every folder except itself and the ones inside it. */
  moveTargets(id: string): CrateDto[] {
    return this.items.filter((c) => c.kind === 'folder' && !this.isInside(c.id, id));
  }

  /** A name no sibling in the folder has: "New crate", "New crate 2", … */
  freeName(parentId: string | null, base: string): string {
    const taken = new Set(this.children(parentId).map((c) => c.name.toLowerCase()));
    if (!taken.has(base.toLowerCase())) return base;
    for (let n = 2; ; n++) if (!taken.has(`${base} ${n}`.toLowerCase())) return `${base} ${n}`;
  }

  /** Crates inside a folder, all levels (the count a delete would take with it). */
  countInside(id: string): number {
    return this.items.filter((c) => c.kind === 'crate' && c.id !== id && this.isInside(c.id, id)).length;
  }

  /** Reads the crates again (after any change, since the track counts move too). */
  async load(backend: ScdjBackend): Promise<void> {
    const request = ++this.#request;
    try {
      const items = await backend.crates();
      if (request !== this.#request) return;
      this.items = items;
      this.loaded = true;
    } catch (e) {
      if (request === this.#request) notify('error', `Couldn't load the crates: ${errorMessage(e)}`);
    }
  }
}

export const crates = new CrateStore();
