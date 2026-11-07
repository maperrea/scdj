// Small helpers for what a track table row shows.
import type { DownloadState } from './types';
import { tags } from './tags.svelte';

/** The tags shown in a row: the first two, then how many more. */
export const CHIPS_SHOWN = 2;
/** The tag ids of a row that the store knows (others were deleted or merged away), in tree order. */
export function knownTags(ids: string[]): string[] {
  return tags.sortIds(ids.filter((id) => tags.tagById(id)));
}
export function tagLabel(ids: string[]): string {
  return knownTags(ids)
    .map((id) => tags.path(id))
    .join(', ');
}

export function percent(state: DownloadState): string {
  return state.total ? `${Math.floor((state.done / state.total) * 100)}%` : '…';
}
