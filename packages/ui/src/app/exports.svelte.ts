// Exporting the list shown into a folder: copies the saved files, downloading the missing ones
// first. Syncing saved exports (`SavedExports`) runs through here too.
import { errorMessage, type DesktopFeatures } from '@scdj/backend';
import type { ExportItem, ExportSource, JobInfo, SyncStarted } from '@scdj/types';
import { planExport, tracksText, type ExportPlan } from '../downloadAll';
import { plural } from '../format';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';
import { BatchRun } from './batchRun.svelte';
import { collectViewList } from './collectList';
import type { Views } from './views.svelte';

/** What exporting would do, with the view it was counted in, the folder chosen, and what to
 * save it as (`null`: the list can't be saved). */
export type PendingExport = ExportPlan & { viewName: string; folder: string; source: ExportSource | null };

/**
 * The list shown, as a source that can be exported again later: all of a view of the library.
 * `null` for a search or filter (only a part of the list), and for lists that aren't in the
 * library (the feed, a SoundCloud search, a browsed profile).
 */
export function exportSource(views: Views): ExportSource | null {
  const { view, search, filterKey, liveView } = views;
  if (search || filterKey || liveView) return null;
  switch (view.kind) {
    case 'library':
    case 'likes':
    case 'notHeard':
    case 'untagged':
      return { kind: view.kind };
    case 'tag':
    case 'crate':
      return { kind: view.kind, id: view.id };
    case 'playlist':
      return { kind: view.kind, id: view.id };
    default:
      return null;
  }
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
  /** Save the export being confirmed, to sync it later. */
  save = $state(true);
  /** A confirmed export or a sync waits for its job's id. */
  #starting = $state(false);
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

  /** An export is running or starting: no other can start. */
  get busy(): boolean {
    return this.run || this.#starting;
  }

  /** An export is running. */
  get run(): boolean {
    return this.#run.jobId !== null;
  }

  /** How many tracks of the export are left; `null` while a restored export's size isn't known. */
  get left(): number | null {
    return this.#run.leftOf(this.#run.jobId);
  }

  /** Asks for a folder to export to; `null` if none was chosen, or not a usable one. */
  async pickFolder(): Promise<string | null> {
    const { desktop } = this.#app;
    if (!desktop || this.#picking) return null;
    this.#picking = true;
    let folder: string | null;
    try {
      folder = await desktop.pickFolder(this.#lastFolder);
    } catch (e) {
      notify('error', `Couldn't choose a folder: ${errorMessage(e)}`);
      return null;
    } finally {
      this.#picking = false;
    }
    if (!folder) return null;
    this.#lastFolder = folder;
    const downloadDir = this.#app.ui.settings?.downloadDir;
    if (downloadDir && sameFolder(folder, downloadDir)) {
      notify('error', 'Choose a folder other than the download folder.');
      return null;
    }
    return folder;
  }

  /** Asks for a folder, counts what exporting the list shown would do and asks to confirm it. */
  async request() {
    const { desktop, downloads } = this.#app;
    if (!desktop || this.#picking || this.busy || this.confirming) return;
    // Only one of the two confirmations at a time.
    if (downloads.confirming) return;
    const folder = await this.pickFolder();
    if (!folder || downloads.confirming) return; // the other was asked for while the picker was open
    this.counting = true;
    try {
      // Taken together with the list, which is only collected if the view stays the same.
      const source = exportSource(this.#app.views);
      const collected = await collectViewList(this.#app);
      if (!collected) return;
      const plan = planExport(collected.list);
      if (plan.ids.length > 0) {
        this.save = true;
        this.pendingPlan = { ...plan, viewName: collected.viewName, folder, source };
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
    if (!plan || !desktop || this.busy) return;
    const { ids, folder, viewName, source } = plan;
    const save = this.save && source ? { source, name: viewName } : undefined;
    this.#folder = folder;
    this.#target = null;
    this.#starting = true;
    try {
      await this.#run.start(ids, async () => {
        const jobId = await desktop.exportTracks(ids, folder, `Export · ${viewName}`, save);
        notify('info', `Exporting ${tracksText(ids.length)} in the background.`);
        return jobId;
      });
    } catch (e) {
      notify('error', `Couldn't start the export: ${errorMessage(e)}`);
    } finally {
      this.#starting = false;
    }
  }

  /** Copies what's new in saved exports (`name`: what they are called together). */
  async sync(ids: string[], name: string) {
    await this.#startSaved(
      (desktop) => desktop.syncExports(ids, `Sync · ${name}`),
      `${name} is up to date.`,
      `Couldn't sync ${name}`,
    );
  }

  /**
   * Exports lists into `folder`, each into its own subfolder and saved (`name`: what they are
   * called together). `false` if that failed (which is said).
   */
  async create(folder: string, sources: ExportSource[], name: string): Promise<boolean> {
    return this.#startSaved(
      (desktop) => desktop.createExports(folder, sources, `Export · ${name}`),
      `Saved ${plural(sources.length, 'export')}. There was nothing to copy.`,
      "Couldn't start the export",
    );
  }

  /** Follows the job of saved exports that `start` starts. `nothing` is said if there is none, `failed` before an error. */
  async #startSaved(
    start: (desktop: DesktopFeatures) => Promise<SyncStarted>,
    nothing: string,
    failed: string,
  ): Promise<boolean> {
    const desktop = this.#app.desktop;
    if (!desktop || this.busy) return false;
    this.#folder = null;
    this.#target = null;
    this.#starting = true;
    try {
      await this.#run.startListed(async () => {
        const started = await start(desktop);
        if (started.jobId !== null) {
          notify('info', `Copying ${tracksText(started.trackIds.length)} in the background.`);
        } else if (started.problems.length === 0) {
          notify('info', nothing);
        }
        // Exports left out; the others go on.
        for (const problem of started.problems) notify('warning', problem);
        return started;
      });
      return true;
    } catch (e) {
      notify('error', `${failed}: ${errorMessage(e)}`);
      return false;
    } finally {
      this.#starting = false;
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
    void this.#app.savedExports.refresh();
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
