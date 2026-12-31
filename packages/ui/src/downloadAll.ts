// "Download all" and "Export to folder": which tracks of a list can be saved or copied as
// files, and what that would do.
import type { TrackRow } from '@scdj/types';
import { plural } from './format';

/** A saved stream copy of a track whose uploader allows downloads since: the original can replace it. */
export function canGetOriginal(track: TrackRow): boolean {
  return track.localFile?.source === 'soundcloud-stream' && track.downloadable;
}

/** A track can be saved as a file (the original, or SoundCloud's stream) if it has none yet
 * and its audio is available in full, or if its stream copy can be upgraded to the original.
 * Syncing a saved export uses the same rule: `Track::is_exportable` in scdj-core's view.rs. */
export function canSaveFile(track: TrackRow): boolean {
  if (track.source === 'youTube') return !track.localFile;
  if (track.unavailable) return false;
  if (!track.localFile) {
    return (
      track.downloadable ||
      (track.playability !== 'drm' && track.playability !== 'blocked' && track.playability !== 'preview')
    );
  }
  return canGetOriginal(track);
}

/** What saving the track gets, as a tooltip. */
export function saveHint(track: TrackRow): string {
  if (canGetOriginal(track)) {
    return 'Get the original file (replaces the stream copy; the old file stays on disk)';
  }
  return track.downloadable
    ? 'Download the original file'
    : `Save the stream as a file (lossy, as ${track.source === 'youTube' ? 'YouTube' : 'SoundCloud'} plays it)`;
}

/** The uploader's buy or download link, unless the app (`desktop`: it saves files) can get the original itself. */
export function purchaseLink(track: TrackRow, desktop: boolean): string | null {
  return desktop && !(track.downloadable && canSaveFile(track)) ? track.purchaseUrl : null;
}

/** What "Download all" would do with a list of tracks. */
export interface DownloadPlan {
  /** The ids of the tracks to download, in list order. */
  ids: number[];
  /** Of those, saved as the uploader's original file (also replacing a stream copy). */
  originals: number;
  /** Of those, saved as a lossy stream copy. */
  streams: number;
  /** Skipped: already saved as a file (and no original to replace it with). */
  alreadySaved: number;
  /** Skipped: DRM, preview, blocked or deleted tracks. */
  unsaveable: number;
  /** Skipped: downloading or waiting already. */
  queued: number;
}

/** Sorts a list's tracks into what to download and what to skip; `busy` tracks are downloading or waiting already. */
export function planDownloads(
  list: readonly (TrackRow | null)[],
  busy: (trackId: number) => boolean,
): DownloadPlan {
  const plan: DownloadPlan = {
    ids: [],
    originals: 0,
    streams: 0,
    alreadySaved: 0,
    unsaveable: 0,
    queued: 0,
  };
  const seen = new Set<number>();
  for (const track of list) {
    if (!track || seen.has(track.id)) continue;
    seen.add(track.id);
    if (busy(track.id)) plan.queued++;
    else if (canSaveFile(track)) {
      plan.ids.push(track.id);
      if (track.downloadable) plan.originals++;
      else plan.streams++;
    } else if (track.localFile) plan.alreadySaved++;
    else plan.unsaveable++;
  }
  return plan;
}

/** "12 already queued, 3 already saved, 2 can't be saved (DRM, preview or blocked)" (empty if nothing was skipped). */
export function skippedText(plan: DownloadPlan): string {
  const parts: string[] = [];
  if (plan.queued) parts.push(`${plan.queued.toLocaleString()} already queued`);
  if (plan.alreadySaved) parts.push(`${plan.alreadySaved.toLocaleString()} already saved`);
  if (plan.unsaveable) {
    parts.push(`${plan.unsaveable.toLocaleString()} can't be saved (DRM, preview or blocked)`);
  }
  return parts.join(', ');
}

/** "1 track", "1,240 tracks". */
export const tracksText = (count: number) => plural(count, 'track');

/** What gets saved: "3 originals · 1 stream copy (lossy)" (a part with none is left out). */
export function plannedText(plan: Pick<DownloadPlan, 'originals' | 'streams'>): string {
  const parts: string[] = [];
  if (plan.originals) parts.push(plural(plan.originals, 'original'));
  if (plan.streams) parts.push(`${plural(plan.streams, 'stream copy', 'stream copies')} (lossy)`);
  return parts.join(' · ');
}

/** The confirmation's title: "Download 1,240 tracks from Likes?". */
export function confirmTitle(count: number, viewName: string): string {
  return `Download ${tracksText(count)} from ${viewName}?`;
}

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
export function planExport(list: readonly (TrackRow | null)[]): ExportPlan {
  const plan: ExportPlan = { ids: [], local: 0, toDownload: 0, unsaveable: 0 };
  const seen = new Set<number>();
  for (const track of list) {
    if (!track || seen.has(track.id)) continue;
    seen.add(track.id);
    if (track.localFile) {
      plan.ids.push(track.id);
      plan.local++;
    } else if (canSaveFile(track)) {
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
