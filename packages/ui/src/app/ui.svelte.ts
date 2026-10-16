// Chrome around the lists: the settings dialog and the saved settings, the sidebar's
// collapsed categories, the jobs drawer, and opening links.
import { errorMessage } from '@scdj/backend';
import type { AppSettings } from '@scdj/types';
import { isActive, jobs } from '../jobs.svelte';
import { crates } from '../crates.svelte';
import { setOverrides } from '../keybindings.svelte';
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
  #sidebarSave: Promise<void> = Promise.resolve();
  // Background jobs (imports, syncs, downloads)
  showJobs = $state(false);
  activeJobs = $derived(jobs.items.filter(isActive).length);
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** The saved settings arrived. */
  load(settings: AppSettings) {
    this.settings = settings;
    setOverrides(settings.keybindings);
    crates.lastCrateId ??= settings.lastCrate;
    if (!this.#sidebarTouched) this.sidebarCollapsed = settings.sidebarCollapsed;
  }

  openSettings(section: 'tags' | null) {
    this.settingsSection = section;
    this.showSettings = true;
  }

  collapseSidebar(next: string[]) {
    this.#sidebarTouched = true;
    this.sidebarCollapsed = next;
    this.#sidebarSave = this.#sidebarSave
      .then(() => this.#app.backend.setSidebarCollapsed(next))
      .catch((e: unknown) => notify('error', `Couldn't save the sidebar state: ${errorMessage(e)}`));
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

  async cancelJob(id: number) {
    try {
      await this.#app.backend.cancelJob(id);
    } catch (e) {
      notify('error', errorMessage(e));
    }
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
