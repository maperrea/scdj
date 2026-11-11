// Exporting the list shown into a folder: copies the saved files, downloading the missing ones first.
import { errorMessage } from '@scdj/backend';
import type { ExportItem, JobInfo } from '@scdj/types';
import { SvelteSet } from 'svelte/reactivity';
import { canSaveFile, tracksText } from '../downloadAll';
import { planExport, type ExportPlan } from '../exportFolder';
import { isActive, jobs } from '../jobs.svelte';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';
import { collectViewList } from './collectList';

/** What exporting would do, with the view it was counted in and the folder chosen. */
export type PendingExport = ExportPlan & { viewName: string; folder: string };

/** The running export (one backend job). */
interface Run {
  jobId: number;
  total: number | null;
  /** How many are done, as last reported by the job. */
  done: number;
  /** The tracks not finished yet; `null` for an export found already running (after a reload). */
  remaining: SvelteSet<number> | null;
  /** The folder exported to; `null` for an export found already running. */
  folder: string | null;
  /** The first file copied (or found there), to show the folder by. */
  firstFile: string | null;
}

/** Whether two folder paths are the same, ignoring trailing separators. */
function sameFolder(a: string, b: string): boolean {
  const trim = (path: string) => (path.length > 1 ? path.replace(/[\\/]+$/, '') : path);
  return trim(a) === trim(b);
}

export class Exports {
  /** Asking for the folder or collecting the tracks of the list. */
  counting = $state(false);
  /** What the export would do, shown for confirmation. */
  pendingPlan = $state<PendingExport | null>(null);
  run = $state<Run | null>(null);
  /** How many tracks of the export are left; `null` while a restored export's size isn't known. */
  left = $derived.by(() => {
    const { run } = this;
    if (!run) return 0;
    if (run.remaining) return run.remaining.size;
    return run.total === null ? null : Math.max(0, run.total - run.done);
  });
  /** The folder chosen last, where the next picker starts (this session only). */
  #lastFolder: string | undefined;
  /** Items that arrived before the backend said which job is the export (kept only while a
   * `confirm` waits for it). */
  #earlyItems: ExportItem[] = [];
  #starting = false;
  /** The folder picker is open. */
  #picking = false;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** Asks for a folder, counts what exporting the list shown would do and asks to confirm it. */
  async request() {
    const { desktop, downloads } = this.#app;
    if (!desktop || this.counting || this.#picking || this.run || this.pendingPlan) return;
    // Only one of the two confirmations at a time.
    if (downloads.counting || downloads.pendingPlan) return;
    this.#picking = true;
    let folder: string | null | undefined;
    try {
      folder = await desktop.pickFolder(this.#lastFolder);
    } catch (e) {
      notify('error', `Couldn't choose a folder: ${errorMessage(e)}`);
      return;
    } finally {
      this.#picking = false;
    }
    if (!folder) return;
    this.#lastFolder = folder;
    const downloadDir = this.#app.ui.settings?.downloadDir;
    if (downloadDir && sameFolder(folder, downloadDir)) {
      notify('error', 'Choose a folder other than the download folder.');
      return;
    }
    this.counting = true;
    try {
      const collected = await collectViewList(this.#app);
      if (!collected) return;
      const plan = planExport(collected.list, canSaveFile);
      if (plan.ids.length > 0) {
        this.pendingPlan = { ...plan, viewName: collected.viewName, folder };
        return;
      }
      notify('info', 'Nothing to export.');
    } catch (e) {
      notify('error', `Couldn't list the tracks to export: ${errorMessage(e)}`);
    } finally {
      this.counting = false;
    }
  }

  /** The user confirmed the plan: the backend copies the files in the background. */
  async confirm() {
    const plan = this.pendingPlan;
    this.pendingPlan = null;
    const desktop = this.#app.desktop;
    if (!plan || !desktop || this.run) return;
    this.#starting = true;
    this.#earlyItems = [];
    try {
      const jobId = await desktop.exportTracks(plan.ids, plan.folder, `Export · ${plan.viewName}`);
      this.run = {
        jobId,
        total: plan.ids.length,
        done: 0,
        remaining: new SvelteSet(plan.ids),
        folder: plan.folder,
        firstFile: null,
      };
      notify('info', `Exporting ${tracksText(plan.ids.length)} in the background.`);
      // Whatever happened before the export was known.
      const early = this.#earlyItems.filter((item) => item.jobId === jobId);
      this.#earlyItems = [];
      for (const item of early) this.onItem(item);
      const job = jobs.items.find((j) => j.id === jobId);
      if (job && !isActive(job)) this.#finish(job);
    } catch (e) {
      notify('error', `Couldn't start the export: ${errorMessage(e)}`);
    } finally {
      this.#starting = false;
      this.#earlyItems = [];
    }
  }

  /** Cancels the running export (downloads waiting for other jobs stay). */
  async cancel() {
    const { run } = this;
    if (!run) return;
    try {
      await this.#app.backend.cancelJob(run.jobId);
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  /** The backend's job list arrived: an export already running (after a reload) is picked up. */
  restore(list: JobInfo[]) {
    if (this.run) return;
    const job = list.find((j) => j.kind === 'export' && isActive(j));
    if (!job) return;
    this.#earlyItems = [];
    this.run = {
      jobId: job.id,
      total: job.total,
      done: job.done ?? 0,
      remaining: null,
      folder: null,
      firstFile: null,
    };
  }

  /** A job changed: the export's end ends the export. */
  onJob(job: JobInfo) {
    const { run } = this;
    if (run?.jobId !== job.id) return;
    // Keep the last known progress when an update leaves it out.
    if (job.total !== null) run.total = job.total;
    if (job.done !== null) run.done = job.done;
    if (!isActive(job)) this.#finish(job);
  }

  /** A track of the export finished. */
  onItem(item: ExportItem) {
    const { run } = this;
    if (!run) {
      if (this.#starting) this.#earlyItems.push(item);
      return;
    }
    if (item.jobId !== run.jobId) return;
    run.remaining?.delete(item.trackId);
    run.firstFile ??= item.copiedTo;
    // Downloaded first: its row shows the file now.
    if (item.downloaded) this.#app.downloads.patchSaved(item.trackId, item.downloaded);
  }

  /** The export's job ended: one toast says how it went. */
  #finish(job: JobInfo) {
    const { run } = this;
    if (!run) return;
    void this.#app.library.loadLibraryCounts();
    this.run = null;
    this.#earlyItems = [];
    if (job.status === 'cancelled') {
      notify('info', 'Export cancelled.');
    } else if (job.status === 'failed') {
      notify('error', job.error ?? 'The export failed.');
    } else {
      const message = job.outcome ?? 'Export finished.';
      const failed = / failed\b/.test(message);
      // A file of the export (or its folder) is shown in the file manager.
      const target = run.firstFile ?? run.folder;
      const desktop = this.#app.desktop;
      const actions =
        target && desktop ? [{ label: 'Show folder', run: () => void desktop.showInFolder(target) }] : [];
      notify(failed ? 'warning' : 'success', message, actions);
    }
  }
}
