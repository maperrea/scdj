// Helpers for selecting several rows of a track table.
import type { TrackRow } from '@scdj/types';

/** The ids of the loaded rows from `fromId` to `toId` (either order); just `toId` if `fromId` isn't listed. */
export function rangeIds(rows: (TrackRow | null)[], fromId: number, toId: number): number[] {
  const from = rows.findIndex((t) => t?.id === fromId);
  const to = rows.findIndex((t) => t?.id === toId);
  if (to < 0) return [];
  if (from < 0) return [toId];
  const ids: number[] = [];
  for (let i = Math.min(from, to); i <= Math.max(from, to); i++) {
    const row = rows[i];
    if (row) ids.push(row.id);
  }
  return ids;
}
