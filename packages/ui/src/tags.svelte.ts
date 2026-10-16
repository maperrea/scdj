// The user's tag categories and tags (the ones made up in ScDJ, not SoundCloud's own),
// shared by the tag panel, the tag manager, the track table, and the tag hotkeys.
import { errorMessage, type ScdjBackend } from '@scdj/backend';
import type { TagCategoryDto, TagDto } from '@scdj/types';
import { isActive, type TagFilterState } from './tagFilter';
import { notify } from './toasts.svelte';

/** The colours to pick from for tags and categories. */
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
  categories = $state.raw<TagCategoryDto[]>([]);
  /** Whether the categories were read at least once. */
  loaded = $state(false);
  /** The category the number keys act on (in memory only). */
  activeCategoryId = $state<string | null>(null);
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
  #index = $derived.by(() => {
    const map = new Map<string, { tag: TagDto; category: TagCategoryDto }>();
    for (const category of this.categories)
      for (const tag of category.tags) map.set(tag.id, { tag, category });
    return map;
  });
  #request = 0;

  /** The active category (the first one when none was picked). */
  get active(): TagCategoryDto | null {
    return this.categories.find((c) => c.id === this.activeCategoryId) ?? this.categories[0] ?? null;
  }

  tagById(id: string): TagDto | undefined {
    return this.#index.get(id)?.tag;
  }

  categoryOf(tagId: string): TagCategoryDto | undefined {
    return this.#index.get(tagId)?.category;
  }

  /** Tag ids in display order (category, then tag); ids the store doesn't know go last. */
  sortIds(ids: string[]): string[] {
    const rank = new Map<string, number>();
    for (const category of this.categories) for (const tag of category.tags) rank.set(tag.id, rank.size);
    return [...ids].sort((a, b) => (rank.get(a) ?? Infinity) - (rank.get(b) ?? Infinity));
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

  /** Reads the categories again (after any change, since the track counts move too). */
  async load(backend: ScdjBackend): Promise<void> {
    const request = ++this.#request;
    try {
      const categories = await backend.tagCategories();
      if (request !== this.#request) return;
      this.categories = categories;
      this.loaded = true;
      const known = this.filter.tagIds.filter((id) => this.#index.has(id));
      if (known.length !== this.filter.tagIds.length) this.filter.tagIds = known;
      if (!categories.some((c) => c.id === this.activeCategoryId)) {
        this.activeCategoryId = categories[0]?.id ?? null;
      }
    } catch (e) {
      if (request === this.#request) notify('error', `Couldn't load the tags: ${errorMessage(e)}`);
    }
  }

  /** Makes the next (or with `-1` the previous) category the active one, wrapping around. */
  step(delta: 1 | -1): TagCategoryDto | null {
    const count = this.categories.length;
    if (count === 0) return null;
    const current = this.categories.findIndex((c) => c.id === this.active?.id);
    const next = this.categories[(current + delta + count) % count];
    this.activeCategoryId = next.id;
    return next;
  }

  /** The active category's tag with this number key (1-9). */
  slotTag(digit: number): TagDto | undefined {
    return this.active?.tags.find((t) => t.hotkey === String(digit));
  }
}

export const tags = new TagStore();
