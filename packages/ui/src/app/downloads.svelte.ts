// Saving tracks as files (the uploader's original, or SoundCloud's own stream) and their progress.
import { errorMessage } from '@scdj/backend';
import type { DownloadItem, JobInfo, TrackRow } from '@scdj/types';
import { SvelteSet } from 'svelte/reactivity';
import { planDownloads, skippedText, tracksText, type DownloadPlan } from '../downloadAll';
import { megabytes } from '../format';
import { isActive, jobs } from '../jobs.svelte';
import { notify } from '../toasts.svelte';
import type { DownloadState } from '../types';
import type { AppState } from './appState.svelte';
import { activeTagFilter, activeValueFilter } from './library.svelte';

/** The most rows `libraryRows` returns per call. */
const ROWS_CHUNK = 1000;
/** How often a running batch reloads the library counts shown. */
const BATCH_REFRESH_MS = 3000;

/** What "Download all" would do, with the view it was counted in. */
export type PendingPlan = DownloadPlan & { viewName: string };

/** The running "Download all" batch (one backend job). */
interface Batch {
  jobId: number;
  total: number | null;
  /** How many are done, as last reported by the job. */
  done: number;
  /** The tracks not finished yet; `null` for a batch found already running (after a reload). */
  remaining: SvelteSet<number> | null;
}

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
  batch = $state<Batch | null>(null);
  /** How many tracks of the batch are left; `null` while a restored batch's size isn't known. */
  batchLeft = $derived.by(() => {
    const { batch } = this;
    if (!batch) return 0;
    if (batch.remaining) return batch.remaining.size;
    return batch.total === null ? null : Math.max(0, batch.total - batch.done);
  });
  /** Patches of finished rows and a count reload wait for the next refresh. */
  #countsTimer: ReturnType<typeof setTimeout> | undefined;
  /** Items that arrived before the backend said which job is the batch (kept only while a
   * `confirmAll` waits for it). */
  #earlyItems: DownloadItem[] = [];
  #starting = false;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** Where a track's download stands (shown in its row): waiting, or its progress. */
  stateOf(trackId: number): DownloadState | undefined {
    // A single download's job reports its progress; the waiting states come after.
    const progress = this.#singles.get(trackId);
    if (progress) return progress;
    if (this.#requested.has(trackId)) return { done: 0, total: null, queued: true };
    if (this.batch?.remaining?.has(trackId)) return { done: 0, total: null, queued: true };
    return undefined;
  }

  async download(track: TrackRow) {
    const desktop = this.#app.desktop;
    if (!desktop || this.stateOf(track.id)) return;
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

  /** Counts what "Download all" would save from the list shown and asks to confirm it. */
  async requestAll() {
    const { desktop, views } = this.#app;
    if (!desktop || this.counting || this.batch || this.pendingPlan) return;
    const { viewKey, heading: viewName } = views;
    const { search, filterKey } = views;
    this.counting = true;
    try {
      const list = views.isPaged ? await this.#collectPaged() : views.filtered;
      // The user moved on while counting: this list isn't the one they asked about.
      if (views.viewKey !== viewKey || views.search !== search || views.filterKey !== filterKey) return;
      const plan = planDownloads(list, (id) => !!this.stateOf(id));
      if (plan.ids.length > 0) {
        this.pendingPlan = { ...plan, viewName };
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

  /** Every track of the paged list shown (not only the loaded pages), in its order. */
  async #collectPaged(): Promise<TrackRow[]> {
    const { backend, views } = this.#app;
    const { query } = views.paged;
    const scope = views.pagedScope();
    const tagFilter = activeTagFilter();
    const valueFilter = activeValueFilter();
    const sort = views.paged.sort;
    const rows: TrackRow[] = [];
    // The snapshot of the order the list shows, if it has one; otherwise a sorted list asks
    // for its own. (The natural order has none: it pages by offset, and the ids are
    // deduplicated afterwards.)
    const ids =
      views.paged.order ??
      (sort ? await backend.libraryOrder(query, scope, sort, tagFilter, valueFilter) : null);
    if (!ids) {
      for (;;) {
        const page = await backend.libraryPage(
          rows.length,
          ROWS_CHUNK,
          query,
          scope,
          undefined,
          tagFilter,
          valueFilter,
        );
        rows.push(...page);
        if (page.length < ROWS_CHUNK) return rows;
      }
    }
    for (let i = 0; i < ids.length; i += ROWS_CHUNK) {
      rows.push(...(await backend.libraryRows(ids.slice(i, i + ROWS_CHUNK))));
    }
    return rows;
  }

  /** The user confirmed the plan: the backend downloads the tracks in the background. */
  async confirmAll() {
    const plan = this.pendingPlan;
    this.pendingPlan = null;
    const desktop = this.#app.desktop;
    if (!plan || !desktop || this.batch) return;
    this.#starting = true;
    this.#earlyItems = [];
    try {
      const jobId = await desktop.downloadBatch(plan.ids, `Download all · ${plan.viewName}`);
      this.batch = { jobId, total: plan.ids.length, done: 0, remaining: new SvelteSet(plan.ids) };
      notify('info', `Downloading ${tracksText(plan.ids.length)} in the background.`);
      // Whatever happened before the batch was known.
      const early = this.#earlyItems.filter((item) => item.batchJobId === jobId);
      this.#earlyItems = [];
      for (const item of early) this.onItem(item);
      const job = jobs.items.find((j) => j.id === jobId);
      if (job && !isActive(job)) this.#finish(job);
    } catch (e) {
      notify('error', `Couldn't start the downloads: ${errorMessage(e)}`);
    } finally {
      this.#starting = false;
      this.#earlyItems = [];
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

  /** The backend's job list arrived: a batch already running (after a reload) is picked up. */
  restore(list: JobInfo[]) {
    if (this.batch) return;
    const job = list.find((j) => j.kind === 'download' && j.trackId === null && isActive(j));
    if (!job) return;
    this.#earlyItems = [];
    this.batch = { jobId: job.id, total: job.total, done: job.done ?? 0, remaining: null };
  }

  /** A job changed: the batch's end ends the batch. */
  onJob(job: JobInfo) {
    const { batch } = this;
    if (batch?.jobId !== job.id) return;
    // Keep the last known progress when an update leaves it out.
    if (job.total !== null) batch.total = job.total;
    if (job.done !== null) batch.done = job.done;
    if (!isActive(job)) this.#finish(job);
  }

  /** A track of a batch finished. */
  onItem(item: DownloadItem) {
    const batch = this.batch;
    if (!batch) {
      if (this.#starting) this.#earlyItems.push(item);
      return;
    }
    if (item.batchJobId !== batch.jobId) return;
    batch.remaining?.delete(item.trackId);
    const { result } = item;
    if (result?.linked && !result.alreadySaved) {
      this.#app.rows.patchRows(
        new Map([
          [
            item.trackId,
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
      this.#countsTimer ??= setTimeout(() => this.#refreshCounts(), BATCH_REFRESH_MS);
    }
  }

  #refreshCounts() {
    clearTimeout(this.#countsTimer);
    this.#countsTimer = undefined;
    this.#app.details.detailsVersion++;
    void this.#app.library.loadLibraryCounts();
  }

  /** The batch's job ended: one toast says how it went. */
  #finish(job: JobInfo) {
    if (!this.batch) return;
    if (this.#countsTimer) this.#refreshCounts();
    else void this.#app.library.loadLibraryCounts();
    this.batch = null;
    this.#earlyItems = [];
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
