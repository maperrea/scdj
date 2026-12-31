// Chrome around the lists: the settings dialog and the saved settings, the sidebar's
// collapsed categories, the jobs drawer, and opening links.
import { errorMessage } from '@scdj/backend';
import type { AppSettings, KeyNotation, LogEntry } from '@scdj/types';
import { isActive, jobs } from '../jobs.svelte';
import { crates } from '../crates.svelte';
import { keyDisplay } from '../keyDisplay.svelte';
import { setOverrides } from '../keybindings.svelte';
import { modal } from '../modal.svelte';
import { SerialQueue } from '../serialQueue';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

export class AppUi {
  // Settings (stored in the library, shared with the CLI)
  settings = $state<AppSettings | null>(null);
  showSettings = $state(false);
  /** The settings section to scroll to when the dialog opens. */
  settingsSection = $state<'tags' | null>(null);
  sidebarCollapsed = $state<string[]>([]);
  // Set once the user toggled a category, so the saved settings arriving late don't overwrite that.
  #sidebarTouched = false;
  // Saves go one after the other, so a fast double toggle can't write the older list last.
  readonly #sidebarSaves = new SerialQueue();
  // Background jobs (imports, syncs, downloads)
  showJobs = $state(false);
  activeJobs = $derived(jobs.items.filter(isActive).length);
  /** The saved exports' dialog is open. */
  showExports = $state(false);
  // The Log view
  showLog = $state(false);
  /** A modal dialog is open: the global keyboard shortcuts stand still. */
  modalOpen = $derived(modal.open > 0);
  /** Errors logged since the Log view was last open (warnings don't count). */
  unseenLogErrors = $state(0);
  #lastLogId = 0;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** The saved settings arrived. */
  load(settings: AppSettings) {
    this.settings = settings;
    setOverrides(settings.keybindings);
    keyDisplay.notation = settings.keyNotation;
    crates.lastCrateId ??= settings.lastCrate;
    if (!this.#sidebarTouched) this.sidebarCollapsed = settings.sidebarCollapsed;
  }

  /** The errors already logged when the app started count as unseen. */
  initLog(entries: LogEntry[]) {
    for (const entry of entries) this.onLogEntry(entry);
  }

  /** Counts an error once, however it arrives (the first load and the live feed overlap). */
  onLogEntry(entry: LogEntry) {
    if (entry.id <= this.#lastLogId) return;
    this.#lastLogId = entry.id;
    if (entry.level === 'error' && !this.showLog) this.unseenLogErrors++;
  }

  openLog() {
    this.showLog = true;
    this.unseenLogErrors = 0;
  }

  openSettings(section: 'tags' | null) {
    if (!this.settings) {
      notify('error', "The settings couldn't be loaded.");
      return;
    }
    this.settingsSection = section;
    this.showSettings = true;
  }

  collapseSidebar(next: string[]) {
    this.#sidebarTouched = true;
    this.sidebarCollapsed = next;
    void this.#sidebarSaves
      .run(() => this.#app.backend.setSidebarCollapsed(next))
      .catch((e: unknown) => notify('error', `Couldn't save the sidebar state: ${errorMessage(e)}`));
  }

  /** Opens or closes a category, folder or tag of the sidebar. */
  toggleCollapsed(key: string) {
    const keys = this.sidebarCollapsed;
    this.collapseSidebar(keys.includes(key) ? keys.filter((k) => k !== key) : [...keys, key]);
  }

  async setKeybindings(bindings: Record<string, string>) {
    try {
      this.settings = await this.#app.backend.setKeybindings(bindings);
      setOverrides(this.settings.keybindings);
    } catch (e) {
      notify('error', `Couldn't save the shortcuts: ${errorMessage(e)}`);
      throw e; // the settings dialog puts the old shortcuts back
    }
  }

  async setFeedAddsToLibrary(enabled: boolean) {
    try {
      this.settings = await this.#app.backend.setFeedAddsToLibrary(enabled);
    } catch (e) {
      notify('error', `Couldn't save the setting: ${errorMessage(e)}`);
    }
  }

  async setKeyNotation(notation: KeyNotation) {
    try {
      this.settings = await this.#app.backend.setKeyNotation(notation);
      keyDisplay.notation = this.settings.keyNotation;
    } catch (e) {
      notify('error', `Couldn't save the setting: ${errorMessage(e)}`);
    }
  }

  async cancelJob(id: number) {
    try {
      await this.#app.backend.cancelJob(id);
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  /** Cancels every waiting and running job, the waiting ones first: none of them starts meanwhile. */
  async cancelAllJobs() {
    const active = jobs.items.filter(isActive);
    const waiting = active.filter((job) => job.status === 'queued');
    const running = active.filter((job) => job.status === 'running');
    for (const { id } of [...waiting, ...running]) await this.cancelJob(id);
  }

  async clearFinishedJobs() {
    try {
      await this.#app.backend.clearFinishedJobs();
    } catch (e) {
      notify('error', errorMessage(e));
    }
  }

  openUrl(url: string) {
    this.#app.desktop?.openUrl(url).catch((e) => notify('error', `Couldn't open ${url}: ${errorMessage(e)}`));
  }
}
