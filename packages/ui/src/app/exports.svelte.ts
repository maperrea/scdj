// Exporting the list shown into a folder: copies the saved files, downloading the missing ones first.
import { errorMessage } from '@scdj/backend';
import type { ExportItem, JobInfo } from '@scdj/types';
import { planExport, tracksText, type ExportPlan } from '../downloadAll';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';
import { BatchRun } from './batchRun.svelte';
import { collectViewList } from './collectList';

/** What exporting would do, with the view it was counted in and the folder chosen. */
export type PendingExport = ExportPlan & { viewName: string; folder: string };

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
  readonly #run = new BatchRun<ExportItem>(
    (job) => job.kind === 'export',
    (item) => {
      this.#target ??= item.copiedTo;
      // Downloaded first: its row shows the file now.
      if (item.downloaded) this.#app.downloads.patchSaved(item.trackId, item.downloaded);
    },
    (job) => this.#onEnd(job),
  );
  /** The first file copied (or found there), to show the folder by. */
  #target: string | null = null;
  /** The folder exported to; `null` for an export found already running. */
  #folder: string | null = null;
  /** The folder chosen last, where the next picker starts (this session only). */
  #lastFolder: string | undefined;
  /** The folder picker is open. */
  #picking = false;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** Counting for the confirmation, or showing it. */
  get confirming(): boolean {
    return this.counting || this.pendingPlan !== null;
  }

  /** An export is running. */
  get run(): boolean {
    return this.#run.jobId !== null;
  }

  /** How many tracks of the export are left; `null` while a restored export's size isn't known. */
  get left(): number | null {
    return this.#run.leftOf(this.#run.jobId);
  }

  /** Asks for a folder, counts what exporting the list shown would do and asks to confirm it. */
  async request() {
    const { desktop, downloads } = this.#app;
    if (!desktop || this.#picking || this.run || this.confirming) return;
    // Only one of the two confirmations at a time.
    if (downloads.confirming) return;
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
    if (downloads.confirming) return; // asked for while the picker was open
    const downloadDir = this.#app.ui.settings?.downloadDir;
    if (downloadDir && sameFolder(folder, downloadDir)) {
      notify('error', 'Choose a folder other than the download folder.');
      return;
    }
    this.counting = true;
    try {
      const collected = await collectViewList(this.#app);
      if (!collected) return;
      const plan = planExport(collected.list);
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
    this.#folder = plan.folder;
    this.#target = null;
    try {
      await this.#run.start(plan.ids, async () => {
        const jobId = await desktop.exportTracks(plan.ids, plan.folder, `Export · ${plan.viewName}`);
        notify('info', `Exporting ${tracksText(plan.ids.length)} in the background.`);
        return jobId;
      });
    } catch (e) {
      notify('error', `Couldn't start the export: ${errorMessage(e)}`);
    }
  }

  /** Cancels the running export (downloads waiting for other jobs stay). */
  async cancel() {
    const { jobId } = this.#run;
    if (jobId !== null) await this.#app.ui.cancelJob(jobId);
  }

  /** The backend's job list arrived. */
  restore(list: JobInfo[]) {
    this.#run.restore(list);
  }

  onJob(job: JobInfo) {
    this.#run.onJob(job);
  }

  onItem(item: ExportItem) {
    this.#run.onItem(item.jobId, item);
  }

  /** One toast says how it went. */
  #onEnd(job: JobInfo) {
    void this.#app.library.loadLibraryCounts();
    if (job.status === 'cancelled') {
      notify('info', 'Export cancelled.');
    } else if (job.status === 'failed') {
      notify('error', job.error ?? 'The export failed.');
    } else {
      const message = job.outcome ?? 'Export finished.';
      const failed = / failed\b/.test(message);
      // A file of the export (or its folder) is shown in the file manager.
      const target = this.#target ?? this.#folder;
      const desktop = this.#app.desktop;
      const actions =
        target && desktop ? [{ label: 'Show folder', run: () => void desktop.showInFolder(target) }] : [];
      notify(failed ? 'warning' : 'success', message, actions);
    }
  }
}
