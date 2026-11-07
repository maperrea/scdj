// The user's tags, a tree (the ones made up in ScDJ, not SoundCloud's own),
// shared by the tag panel, the tag manager, the track table, and the tag hotkeys.
import { errorMessage, type ScdjBackend } from '@scdj/backend';
import type { TagDto } from '@scdj/types';
import { isActive, type TagFilterState } from './tagFilter';
import { notify } from './toasts.svelte';

/** The colours to pick from for tags. */
export const TAG_COLORS = [
  '#e5484d',
  '#f76b15',
  '#e8b13e',
  '#46a758',
  '#12a594',
  '#3e9bd9',
  '#5b6ee1',
  '#8e4ec6',
  '#d6409f',
  '#8b8d98',
];

/** Inline style that gives a chip its colour (`--chip`); none for a tag without one. */
export function chipStyle(...colors: (string | null | undefined)[]): string {
  const color = colors.find((c) => !!c);
  return color ? `--chip: ${color}` : '';
}

class TagStore {
  /** The live tags, flat, in the order the backend gives them (creation order). */
  list = $state.raw<TagDto[]>([]);
  /** Whether the tags were read at least once. */
  loaded = $state(false);
  /** The parent tag the number keys act on (in memory only). */
  activeParentId = $state<string | null>(null);
  /**
   * The tags the track table is filtered by. Kept across views until cleared; ids of tags
   * that are gone are dropped when the tags reload.
   */
  filter = $state<TagFilterState>({ tagIds: [], matchAll: false });
  /** Where the tag filter popover is open (`null`: closed); it outlives the table that opens it. */
  filterPopover = $state<{ x: number; y: number } | null>(null);
  /** A string that changes when the filter does (empty: no filter). */
  filterKey = $derived(
    isActive(this.filter)
      ? `${this.filter.matchAll ? 'all' : 'any'}:${[...this.filter.tagIds].sort().join(',')}`
      : '',
  );
  #index = $derived(new Map(this.list.map((t) => [t.id, t])));
  #children = $derived.by(() => {
    const map = new Map<string | null, TagDto[]>();
    for (const tag of this.list) {
      // A parent that isn't known counts as top level, so no tag is ever lost.
      const parent = tag.parentId && this.#index.has(tag.parentId) ? tag.parentId : null;
      const siblings = map.get(parent);
      if (siblings) siblings.push(tag);
      else map.set(parent, [tag]);
    }
    return map;
  });
  /** Every tag in tree order: a tag, then everything below it. */
  preorder = $derived.by(() => {
    const out: TagDto[] = [];
    const visit = (parent: string | null) => {
      for (const tag of this.#children.get(parent) ?? []) {
        out.push(tag);
        visit(tag.id);
      }
    };
    visit(null);
    return out;
  });
  #rank = $derived(new Map(this.preorder.map((t, i) => [t.id, i])));
  /** The tags with at least one child, in tree order: what the `c` key cycles through. */
  parents = $derived(this.preorder.filter((t) => this.#children.has(t.id)));
  #subtrees = $derived.by(() => {
    const map = new Map<string, Set<string>>();
    const visit = (id: string): Set<string> => {
      const set = new Set([id]);
      for (const child of this.#children.get(id) ?? []) for (const d of visit(child.id)) set.add(d);
      map.set(id, set);
      return set;
    };
    for (const tag of this.#children.get(null) ?? []) visit(tag.id);
    return map;
  });
  #request = 0;

  /** The active parent (the first one when none was picked). */
  get active(): TagDto | null {
    return this.parents.find((t) => t.id === this.activeParentId) ?? this.parents[0] ?? null;
  }

  tagById(id: string): TagDto | undefined {
    return this.#index.get(id);
  }

  /** The tags directly under `parentId` (`null`: top level), in the backend's order. */
  children(parentId: string | null): TagDto[] {
    return this.#children.get(parentId) ?? [];
  }

  parentOf(id: string): TagDto | undefined {
    const parentId = this.#index.get(id)?.parentId;
    return parentId ? this.#index.get(parentId) : undefined;
  }

  /** The tag's ancestors, top level first, then the tag itself. */
  ancestry(id: string): TagDto[] {
    const chain: TagDto[] = [];
    for (let tag = this.#index.get(id); tag && !chain.includes(tag); tag = this.parentOf(tag.id))
      chain.unshift(tag);
    return chain;
  }

  /** "Techno › Hard Techno › Industrial". */
  path(id: string): string {
    return this.ancestry(id)
      .map((t) => t.name)
      .join(' › ');
  }

  /** Whether `id` is `ancestorId` or somewhere below it. */
  isInside(id: string, ancestorId: string): boolean {
    return this.#subtrees.get(ancestorId)?.has(id) ?? false;
  }

  /** The tag and every tag below it (just the id for an unknown tag). */
  subtree = (id: string): Set<string> => this.#subtrees.get(id) ?? new Set([id]);

  /** The tag's own colour, else the nearest ancestor's. */
  colorOf(id: string): string | null {
    const chain = this.ancestry(id);
    for (let i = chain.length - 1; i >= 0; i--) if (chain[i].color) return chain[i].color;
    return null;
  }

  /** Tag ids in tree order; ids the store doesn't know go last. */
  sortIds(ids: string[]): string[] {
    return [...ids].sort((a, b) => (this.#rank.get(a) ?? Infinity) - (this.#rank.get(b) ?? Infinity));
  }

  /** Adds the tag to the filter, or takes it out when it is in. */
  toggleFilterTag(id: string) {
    const ids = this.filter.tagIds;
    this.filter.tagIds = ids.includes(id) ? ids.filter((t) => t !== id) : [...ids, id];
  }

  setFilterMatchAll(matchAll: boolean) {
    this.filter.matchAll = matchAll;
  }

  clearFilter() {
    this.filter.tagIds = [];
  }

  /** Reads the tags again (after any change, since the track counts move too). */
  async load(backend: ScdjBackend): Promise<void> {
    const request = ++this.#request;
    try {
      const list = await backend.tags();
      if (request !== this.#request) return;
      this.list = list;
      this.loaded = true;
      const known = this.filter.tagIds.filter((id) => this.#index.has(id));
      if (known.length !== this.filter.tagIds.length) this.filter.tagIds = known;
      if (!this.parents.some((t) => t.id === this.activeParentId)) {
        this.activeParentId = this.parents[0]?.id ?? null;
      }
    } catch (e) {
      if (request === this.#request) notify('error', `Couldn't load the tags: ${errorMessage(e)}`);
    }
  }

  /** Makes the next (or with `-1` the previous) parent tag the active one, wrapping around. */
  step(delta: 1 | -1): TagDto | null {
    const count = this.parents.length;
    if (count === 0) return null;
    const current = this.parents.findIndex((t) => t.id === this.active?.id);
    const next = this.parents[(current + delta + count) % count];
    this.activeParentId = next.id;
    return next;
  }

  /** The active parent's child with this number key (1-9). */
  slotTag(digit: number): TagDto | undefined {
    const parent = this.active;
    return parent ? this.children(parent.id).find((t) => t.hotkey === String(digit)) : undefined;
  }
}

export const tags = new TagStore();
