import type { TrackRow } from '@scdj/types';

/** What to change on a row, if anything. */
export type RowChange = (row: TrackRow) => Partial<TrackRow> | undefined;

/** The rows with the changes made; the same array when nothing changes. */
export function patchRows<T extends TrackRow | null>(rows: T[], change: RowChange): T[] {
  let changed = false;
  const next = rows.map((row) => {
    const patch = row && change(row);
    if (!patch) return row;
    changed = true;
    return { ...row, ...patch };
  });
  return changed ? next : rows;
}
