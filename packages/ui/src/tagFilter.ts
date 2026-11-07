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
