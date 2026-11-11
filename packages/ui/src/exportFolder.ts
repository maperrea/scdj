// "Export to folder": which tracks of a list can be copied into a folder, and what that would do.
import type { TrackRow } from '@scdj/types';

/** What exporting a list of tracks would do. */
export interface ExportPlan {
  /** The ids of the tracks to export (the saved ones and those to download first), in list order. */
  ids: number[];
  /** Of those, saved as a file already: copied as they are. */
  local: number;
  /** Of those, not saved yet: downloaded first (into the download folder), then copied. */
  toDownload: number;
  /** Skipped: no file and none can be had (DRM, preview, blocked or deleted tracks). */
  unsaveable: number;
}

/** Sorts a list's tracks into what to copy, what to download first and what to skip. */
export function planExport(
  list: readonly (TrackRow | null)[],
  /** Whether a track without a file can be saved as one (`canSaveFile`). */
  canSave: (track: TrackRow) => boolean,
): ExportPlan {
  const plan: ExportPlan = { ids: [], local: 0, toDownload: 0, unsaveable: 0 };
  const seen = new Set<number>();
  for (const track of list) {
    if (!track || seen.has(track.id)) continue;
    seen.add(track.id);
    if (track.localFile) {
      plan.ids.push(track.id);
      plan.local++;
    } else if (canSave(track)) {
      plan.ids.push(track.id);
      plan.toDownload++;
    } else plan.unsaveable++;
  }
  return plan;
}

/** What the export does, one line per part: "120 already saved, copied" (a part with none is left out). */
export function exportLines(plan: Pick<ExportPlan, 'local' | 'toDownload' | 'unsaveable'>): string[] {
  const lines: string[] = [];
  if (plan.local) lines.push(`${plan.local.toLocaleString()} already saved, copied`);
  if (plan.toDownload) {
    lines.push(`${plan.toDownload.toLocaleString()} downloaded first (to the download folder)`);
  }
  if (plan.unsaveable) lines.push(`${plan.unsaveable.toLocaleString()} can't be saved (skipped)`);
  return lines;
}
