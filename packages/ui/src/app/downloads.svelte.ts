// Saving tracks as files (the uploader's original, or SoundCloud's own stream) and their progress.
import { errorMessage } from '@scdj/backend';
import type { DownloadItem, DownloadResult, JobInfo, TrackRow } from '@scdj/types';
import { SvelteSet } from 'svelte/reactivity';
import { planDownloads, skippedText, tracksText, type DownloadPlan } from '../downloadAll';
import { megabytes } from '../format';
import { isActive, jobs } from '../jobs.svelte';
import { notify } from '../toasts.svelte';
import type { DownloadState } from '../types';
import type { AppState } from './appState.svelte';
import { BatchRun } from './batchRun.svelte';
import { collectViewList } from './collectList';

/** How often a running batch reloads the library counts shown. */
const BATCH_REFRESH_MS = 3000;

/** What "Download all" would do, with the view it was counted in. */
export type PendingPlan = DownloadPlan & { viewName: string };

export class Downloads {
  /** Downloads asked for, until their job ends (so a double click starts only one). */
  #requested = new SvelteSet<number>();
  /** Download progress by track id, from the single downloads' jobs. */
  #singles = $derived.by(() => {
    const progress = new Map<number, DownloadState>();
    for (const job of jobs.items) {
      if (job.kind === 'download' && job.trackId !== null && isActive(job)) {
        progress.set(job.trackId, { done: job.done ?? 0, total: job.total, queued: job.status === 'queued' });
      }
    }
    return progress;
  });
  /** "Download all" is collecting the tracks of the list. */
  counting = $state(false);
  /** What "Download all" would do, shown for confirmation. */
  pendingPlan = $state<PendingPlan | null>(null);
  readonly #batch = new BatchRun<DownloadItem>(
    (job) => job.kind === 'download' && job.trackId === null,
    (item) => item.result && this.patchSaved(item.trackId, item.result),
    (job) => this.#onBatchEnd(job),
  );
  /** Patches of finished rows and a count reload wait for the next refresh. */
  #countsTimer: ReturnType<typeof setTimeout> | undefined;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** Counting for the confirmation, or showing it. */
  get confirming(): boolean {
    return this.counting || this.pendingPlan !== null;
  }

  /** "Download all" is running. */
  get batch(): boolean {
    return this.#batch.jobId !== null;
  }

  /** How many tracks of the batch are left; `null` while a restored batch's size isn't known. */
  get batchLeft(): number | null {
    return this.#batch.left;
  }

  /** Where a track's download stands (shown in its row): waiting, or its progress. */
  stateOf(trackId: number): DownloadState | undefined {
    // A single download's job reports its progress; the waiting states come after.
    const progress = this.#singles.get(trackId);
    if (progress) return progress;
    return this.#requested.has(trackId) || this.#batch.has(trackId)
      ? { done: 0, total: null, queued: true }
      : undefined;
  }

  async download(track: TrackRow) {
    const desktop = this.#app.desktop;
    if (!desktop || this.stateOf(track.id)) return;
    this.#requested.add(track.id);
    try {
      const result = await desktop.download(track.id);
      if (!result) return; // cancelled
      const { details, library } = this.#app;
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
      this.#showSaved(track.id, result);
      if (!track.inLibrary) {
        details.detailsVersion++;
        await library.loadLibraryCounts();
      }
      const quality = result.lossless === true ? ', lossless' : result.lossless === false ? ', lossy' : '';
      const bitrate = result.bitrateKbps ? ` ${result.bitrateKbps} kbps` : '';
      const what = result.source === 'soundcloud-stream' ? 'stream' : 'original';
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

  /** Counts what "Download all" would save from the list shown and asks to confirm it. */
  async requestAll() {
    const { desktop, exports } = this.#app;
    if (!desktop || this.batch || this.confirming) return;
    // Only one of the two confirmations at a time.
    if (exports.confirming) return;
    this.counting = true;
    try {
      const collected = await collectViewList(this.#app);
      if (!collected) return;
      const plan = planDownloads(collected.list, (id) => !!this.stateOf(id));
      if (plan.ids.length > 0) {
        this.pendingPlan = { ...plan, viewName: collected.viewName };
        return;
      }
      const skipped = skippedText(plan);
      notify('info', `Nothing to download${skipped ? `: ${skipped}` : ''}.`);
    } catch (e) {
      notify('error', `Couldn't list the tracks to download: ${errorMessage(e)}`);
    } finally {
      this.counting = false;
    }
  }

  /** The user confirmed the plan: the backend downloads the tracks in the background. */
  async confirmAll() {
    const plan = this.pendingPlan;
    this.pendingPlan = null;
    const desktop = this.#app.desktop;
    if (!plan || !desktop || this.batch) return;
    try {
      await this.#batch.start(plan.ids, async () => {
        const jobId = await desktop.downloadBatch(plan.ids, `Download all · ${plan.viewName}`);
        notify('info', `Downloading ${tracksText(plan.ids.length)} in the background.`);
        return jobId;
      });
    } catch (e) {
      notify('error', `Couldn't start the downloads: ${errorMessage(e)}`);
    }
  }

  /** Cancels the running batch (and any other download waiting or running). */
  async cancelAll() {
    try {
      await this.#app.desktop?.cancelDownloads();
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  /** The backend's job list arrived. */
  restore(list: JobInfo[]) {
    this.#batch.restore(list);
  }

  onJob(job: JobInfo) {
    this.#batch.onJob(job);
  }

  onItem(item: DownloadItem) {
    this.#batch.onItem(item.batchJobId, item);
  }

  /** The row shows the file, and that the track is in the library. */
  #showSaved(trackId: number, { format, lossless, source }: DownloadResult) {
    const localFile = {
      format,
      lossless,
      source: source === 'original' ? 'soundcloud-download' : 'soundcloud-stream',
    };
    this.#app.rows.patchRows(new Map([[trackId, { localFile, inLibrary: true }]]));
  }

  /** A track was saved as a file just now (by a batch or an export): its row shows it, and the counts reload soon. */
  patchSaved(trackId: number, result: DownloadResult) {
    if (!result.linked || result.alreadySaved) return;
    this.#showSaved(trackId, result);
    this.#countsTimer ??= setTimeout(() => this.#refreshCounts(), BATCH_REFRESH_MS);
  }

  #refreshCounts() {
    clearTimeout(this.#countsTimer);
    this.#countsTimer = undefined;
    this.#app.details.detailsVersion++;
    void this.#app.library.loadLibraryCounts();
  }

  /** One toast says how it went. */
  #onBatchEnd(job: JobInfo) {
    if (this.#countsTimer) this.#refreshCounts();
    else void this.#app.library.loadLibraryCounts();
    if (job.status === 'cancelled') {
      notify('info', 'Downloads cancelled.');
    } else if (job.status === 'failed') {
      notify('error', job.error ?? 'The downloads failed.');
    } else {
      const message = job.outcome ?? 'Downloads finished.';
      const failed = / failed\b/.test(message);
      notify(failed ? 'warning' : message.startsWith('Downloaded 0') ? 'info' : 'success', message);
    }
  }
}
