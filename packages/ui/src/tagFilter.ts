// The tag filter of the track table: which tags a row needs to be listed.

/** The tags filtered by (none = no filter) and whether a row needs all of them or any. */
export type TagFilterState = { tagIds: string[]; matchAll: boolean };

/** Whether the filter limits the list at all. */
export function isActive(filter: TagFilterState): boolean {
  return filter.tagIds.length > 0;
}

/**
 * Whether a row with these tags passes the filter (an inactive filter passes everything). A
 * filter tag stands for itself and every tag below it (`subtreeOf` gives that set), like the
 * backend's listings.
 */
export function matchesTagFilter(
  trackTagIds: string[],
  filter: TagFilterState,
  subtreeOf: (id: string) => Set<string>,
): boolean {
  if (!isActive(filter)) return true;
  const hit = (id: string) => trackTagIds.some((t) => subtreeOf(id).has(t));
  return filter.matchAll ? filter.tagIds.every(hit) : filter.tagIds.some(hit);
}

/**
 * Keeps the rows that passed a filter listed while they are edited (untagging a row must not
 * make it vanish under the cursor), like the paged lists do: the passing rows are
 * remembered until `key` changes (another filter, list, or reload).
 */
export class TagFilterSnapshot {
  #key: string | null = null;
  #passed = new Set<number>();

  apply<T extends { id: number; tagIds: string[] }>(
    rows: T[],
    filter: TagFilterState,
    key: string,
    subtreeOf: (id: string) => Set<string>,
  ): T[] {
    if (!isActive(filter)) {
      this.#key = null;
      return rows;
    }
    if (key !== this.#key) {
      this.#key = key;
      this.#passed = new Set(
        rows.filter((t) => matchesTagFilter(t.tagIds, filter, subtreeOf)).map((t) => t.id),
      );
    }
    return rows.filter((t) => this.#passed.has(t.id) || matchesTagFilter(t.tagIds, filter, subtreeOf));
  }
}
