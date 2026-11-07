// Small helpers for what a track table row shows.
import type { DownloadState } from './types';
import { tags } from './tags.svelte';

/** The tag ids of a row that the store knows (others were deleted or merged away), in tree order. */
export function knownTags(ids: string[]): string[] {
  return tags.sortIds(ids.filter((id) => tags.tagById(id)));
}
/**
 * A row's tags grouped under their direct parent, so a parent shows once: `Techno › hardtech, minimal`.
 * `parentTagged`: the parent itself is on the track too. A tag with no tagged children and no parent is a
 * group of its own (`parentId` null). Groups keep tree order.
 */
export interface TagGroup {
  key: string;
  parentId: string | null;
  parentTagged: boolean;
  ids: string[];
}
export function tagGroups(ids: string[]): TagGroup[] {
  const known = knownTags(ids);
  const on = new Set(known);
  const parentsOn = new Set(known.map((id) => tags.tagById(id)?.parentId).filter((id) => id && on.has(id)));
  const groups = new Map<string, TagGroup>();
  const group = (parentId: string) => {
    let g = groups.get(parentId);
    if (!g) {
      g = { key: parentId, parentId, parentTagged: on.has(parentId), ids: [] };
      groups.set(parentId, g);
    }
    return g;
  };
  for (const id of known) {
    const parentId = tags.tagById(id)?.parentId ?? null;
    if (parentId && tags.tagById(parentId)) group(parentId).ids.push(id);
    else if (parentsOn.has(id)) group(id);
    else groups.set(id, { key: id, parentId: null, parentTagged: false, ids: [id] });
  }
  return [...groups.values()];
}

export function tagLabel(ids: string[]): string {
  return knownTags(ids)
    .map((id) => tags.path(id))
    .join(', ');
}

export function percent(state: DownloadState): string {
  return state.total ? `${Math.floor((state.done / state.total) * 100)}%` : '…';
}
