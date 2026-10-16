// Downloading tracks (uploader-enabled originals) and their progress.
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
      const quality = result.lossless === true ? ', lossless' : result.lossless === false ? ', lossy' : '';
      notify(
        'success',
        `Saved “${track.title}” (${result.format.toUpperCase()}${quality}, ${megabytes(result.size)}).`,
        [{ label: 'Show in folder', run: () => void desktop.showInFolder(result.path) }],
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
