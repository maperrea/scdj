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

/** Which rows are selected: the focused one, all of them, and where a Shift-click range starts. */
export interface Selection {
  selectedId: number | null;
  selectedIds: ReadonlySet<number>;
  anchorId: number | null;
}

/** Plain click selects the row; Ctrl/Cmd toggles it; Shift extends from the anchor. */
export function selectRow(
  rows: (TrackRow | null)[],
  current: Selection,
  id: number,
  e: { shiftKey: boolean; ctrlKey: boolean; metaKey: boolean },
): Selection {
  const anchor = current.anchorId ?? current.selectedId;
  if (e.shiftKey && anchor !== null) {
    return { ...current, selectedIds: new Set(rangeIds(rows, anchor, id)), selectedId: id };
  }
  if (e.ctrlKey || e.metaKey) {
    const next = new Set(current.selectedIds);
    let selectedId = current.selectedId;
    if (next.delete(id)) {
      // Focus can't stay on a row that isn't selected.
      if (selectedId === id) selectedId = [...next].pop() ?? null;
    } else {
      next.add(id);
      selectedId = id;
    }
    return { selectedId, selectedIds: next, anchorId: id };
  }
  return { selectedId: id, selectedIds: new Set([id]), anchorId: id };
}
