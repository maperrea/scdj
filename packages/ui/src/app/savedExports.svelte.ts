// The saved exports, by device: the list for the exports page, and syncing them for new songs
// (the run itself is an export like any other, see `Exports`).
import { errorMessage } from '@scdj/backend';
import type { JobInfo, SavedExportRow } from '@scdj/types';
import { isActive } from '../jobs.svelte';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';
import { NewExports } from './newExports.svelte';

/** How often the page looks for devices that were connected or removed. */
const POLL_MS = 2000;

/** A device with the exports saved for it. */
export interface ExportDevice {
  key: string;
  name: string;
  connected: boolean;
  /** Songs new in its exports (one that is new in two of them counts twice). */
  newCount: number;
  exports: SavedExportRow[];
}

/** The exports by device, both in the order of the list. */
export function groupByDevice(list: readonly SavedExportRow[]): ExportDevice[] {
  const devices = new Map<string, ExportDevice>();
  for (const row of list) {
    let device = devices.get(row.deviceKey);
    if (!device) {
      const { deviceKey: key, deviceName: name, connected } = row;
      device = { key, name, connected, newCount: 0, exports: [] };
      devices.set(key, device);
    }
    device.newCount += row.newCount;
    device.exports.push(row);
  }
  return [...devices.values()];
}

export class SavedExports {
  /** `null` until they are read. */
  list = $state.raw<SavedExportRow[] | null>(null);
  /** Why the list couldn't be read the last time. */
  error = $state<string | null>(null);
  devices = $derived(groupByDevice(this.list ?? []));
  /** The exports being put together, shown in place of the list; kept while other views are shown. */
  creating = $state.raw<NewExports | null>(null);
  #request = 0;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** Starts putting together new exports. */
  startNew() {
    this.creating = new NewExports(this.#app);
  }

  /** Reads the list. `false` if that failed (then `error` says why) or a newer read took over. */
  async #load(): Promise<boolean> {
    const { desktop } = this.#app;
    if (!desktop) return false;
    const request = ++this.#request;
    try {
      const list = await desktop.savedExports();
      if (request !== this.#request) return false;
      this.list = list;
      this.error = null;
      return true;
    } catch (e) {
      if (request === this.#request) this.error = errorMessage(e);
      return false;
    }
  }

  /** Reads the list again if it is on screen. */
  async refresh() {
    if (this.#app.views.view.kind === 'exports') await this.#load();
  }

  /** An import or sync of the library may have changed the lists. */
  onJob(job: JobInfo) {
    if ((job.kind !== 'import' && job.kind !== 'sync') || isActive(job)) return;
    void this.refresh();
    void this.creating?.load();
  }

  /**
   * Reads the list (until that works), and again whenever a device comes or goes, until the
   * returned function is called.
   */
  watch(): () => void {
    let known: string | null = null;
    let asking = false;
    let stopped = false;
    const poll = async () => {
      if (asking) return;
      asking = true;
      let now = known ?? '';
      try {
        now = [...((await this.#app.desktop?.connectedExportDevices()) ?? [])].sort().join('\n');
      } catch {
        // The list tells what is connected as well; the next poll tries again.
      } finally {
        asking = false;
      }
      if (stopped || now === known) return;
      if (await this.#load()) known = now;
    };
    void poll();
    const timer = setInterval(() => void poll(), POLL_MS);
    return () => {
      stopped = true;
      clearInterval(timer);
      this.#request++; // a list still being read is dropped
    };
  }

  /** Why these exports can't be synced now; `null` if they can. */
  blocked(rows: readonly SavedExportRow[]): string | null {
    if (rows.some((row) => !row.connected)) return `${rows[0].deviceName} is not connected`;
    if (rows.every((row) => row.sourceMissing)) return 'The list was deleted';
    if (this.#app.exports.busy) return 'An export is running';
    return null;
  }

  /** Copies the songs new in the exports (`name`: what they are called together). */
  async sync(rows: readonly SavedExportRow[], name: string) {
    if (this.blocked(rows)) return;
    await this.#app.exports.sync(
      rows.map((row) => row.id),
      name,
    );
    await this.refresh();
  }

  /** Forgets an export; its files stay. */
  async remove(row: SavedExportRow) {
    try {
      await this.#app.desktop?.deleteSavedExport(row.id);
    } catch (e) {
      notify('error', `Couldn't remove the export: ${errorMessage(e)}`);
    }
    await this.refresh();
  }
}
