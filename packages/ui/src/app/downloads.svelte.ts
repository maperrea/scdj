// Saving tracks as files (the uploader's original, or SoundCloud's own stream) and their progress.
import { errorMessage } from '@scdj/backend';
import type { TrackRow } from '@scdj/types';
import { SvelteSet } from 'svelte/reactivity';
import { megabytes } from '../format';
import { isActive, jobs } from '../jobs.svelte';
import { notify } from '../toasts.svelte';
import type { DownloadState } from '../types';
import type { AppState } from './appState.svelte';

export class Downloads {
  /** Downloads asked for, until their job ends (so a double click starts only one). */
  #requested = new SvelteSet<number>();
  /** Download progress by track id, from the download jobs. */
  progress = $derived.by(() => {
    const progress: Record<number, DownloadState> = {};
    for (const id of this.#requested) progress[id] = { done: 0, total: null };
    for (const job of jobs.items) {
      if (job.kind === 'download' && job.trackId !== null && isActive(job)) {
        progress[job.trackId] = { done: job.done ?? 0, total: job.total };
      }
    }
    return progress;
  });
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  async download(track: TrackRow) {
    const desktop = this.#app.desktop;
    if (!desktop || this.progress[track.id]) return;
    this.#requested.add(track.id);
    try {
      const result = await desktop.download(track.id);
      if (!result) return; // cancelled
      const { rows, details, library } = this.#app;
      const showInFolder = [{ label: 'Show in folder', run: () => void desktop.showInFolder(result.path) }];
      if (result.alreadySaved) {
        notify('info', `Already saved: “${track.title}”.`, showInFolder);
        return;
      }
      if (!result.linked) {
        notify(
          'warning',
          `Saved “${track.title}” as a file, but couldn't add it to your library (see the jobs list).`,
          showInFolder,
        );
        return;
      }
      // The file is linked to the track, which is in the library now.
      rows.patchRows(
        new Map([
          [
            track.id,
            {
              localFile: {
                format: result.format,
                lossless: result.lossless,
                source: result.source === 'original' ? 'soundcloud-download' : 'soundcloud-stream',
              },
              inLibrary: true,
            },
          ],
        ]),
      );
      if (!track.inLibrary) {
        details.detailsVersion++;
        await library.loadLibraryCounts();
      }
      const quality = result.lossless === true ? ', lossless' : result.lossless === false ? ', lossy' : '';
      const bitrate = result.bitrateKbps ? ` ${result.bitrateKbps} kbps` : '';
      const what = result.source === 'original' ? 'original' : 'stream';
      notify(
        'success',
        `Saved the ${what} of “${track.title}” (${result.format.toUpperCase()}${bitrate}${quality}, ${megabytes(result.size)}).`,
        showInFolder,
      );
    } catch (e) {
      const link = track.purchaseUrl;
      notify(
        'error',
        errorMessage(e),
        link ? [{ label: 'Open link', run: () => this.#app.ui.openUrl(link) }] : [],
      );
    } finally {
      this.#requested.delete(track.id);
    }
  }
}
