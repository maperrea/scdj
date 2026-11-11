// "Download all": which tracks of a list can be saved as files, and what the batch would do.
import type { TrackRow } from '@scdj/types';

/** A saved stream copy of a track whose uploader allows downloads since: the original can replace it. */
export function canGetOriginal(track: TrackRow): boolean {
  return track.localFile?.source === 'soundcloud-stream' && track.downloadable;
}

/** A track can be saved as a file (the original, or SoundCloud's stream) if it has none yet
 * and its audio is available in full, or if its stream copy can be upgraded to the original. */
export function canSaveFile(track: TrackRow): boolean {
  if (track.unavailable) return false;
  if (!track.localFile) {
    return (
      track.downloadable ||
      (track.playability !== 'drm' && track.playability !== 'blocked' && track.playability !== 'preview')
    );
  }
  return canGetOriginal(track);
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
}

/** Sorts a list's tracks into what to download and what to skip; `busy` tracks (downloading or waiting already) are left out silently. */
export function planDownloads(
  list: readonly (TrackRow | null)[],
  busy: (trackId: number) => boolean,
): DownloadPlan {
  const plan: DownloadPlan = { ids: [], originals: 0, streams: 0, alreadySaved: 0, unsaveable: 0 };
  const seen = new Set<number>();
  for (const track of list) {
    if (!track || seen.has(track.id)) continue;
    seen.add(track.id);
    if (busy(track.id)) continue;
    if (canSaveFile(track)) {
      plan.ids.push(track.id);
      if (track.downloadable) plan.originals++;
      else plan.streams++;
    } else if (track.localFile) plan.alreadySaved++;
    else plan.unsaveable++;
  }
  return plan;
}

/** "3 already saved, 2 can't be saved (DRM, preview or blocked)" (empty if nothing was skipped). */
export function skippedText(plan: DownloadPlan): string {
  const parts: string[] = [];
  if (plan.alreadySaved) parts.push(`${plan.alreadySaved.toLocaleString()} already saved`);
  if (plan.unsaveable) {
    parts.push(`${plan.unsaveable.toLocaleString()} can't be saved (DRM, preview or blocked)`);
  }
  return parts.join(', ');
}

/** "1 track", "1,240 tracks". */
export function tracksText(count: number): string {
  return `${count.toLocaleString()} ${count === 1 ? 'track' : 'tracks'}`;
}

/** "1 original", "1,240 originals". */
export function originalsText(count: number): string {
  return `${count.toLocaleString()} ${count === 1 ? 'original' : 'originals'}`;
}

/** "1 stream copy", "12 stream copies". */
export function streamCopiesText(count: number): string {
  return `${count.toLocaleString()} ${count === 1 ? 'stream copy' : 'stream copies'}`;
}

/** What gets saved: "3 originals · 1 stream copy (lossy)" (a part with none is left out). */
export function plannedText(plan: Pick<DownloadPlan, 'originals' | 'streams'>): string {
  const parts: string[] = [];
  if (plan.originals) parts.push(originalsText(plan.originals));
  if (plan.streams) parts.push(`${streamCopiesText(plan.streams)} (lossy)`);
  return parts.join(' · ');
}

/** The confirmation's title: "Download 1,240 tracks from Likes?". */
export function confirmTitle(count: number, viewName: string): string {
  return `Download ${tracksText(count)} from ${viewName}?`;
}
