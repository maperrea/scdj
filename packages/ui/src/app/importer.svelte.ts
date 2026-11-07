// Importing the SoundCloud account into the library (and showing what a sync changed).
import { errorMessage } from '@scdj/backend';
import { crates } from '../crates.svelte';
import { isActive, jobs } from '../jobs.svelte';
import { tags } from '../tags.svelte';
import { notify } from '../toasts.svelte';
import type { AppState } from './appState.svelte';

export class Importer {
  readonly #app!: AppState;
  importing = $state(false);
  /** The import waiting or running, if any (its progress shows as a banner). */
  importJob = $derived(jobs.items.findLast((j) => j.kind === 'import' && isActive(j)));
  importMessage = $derived.by(() => {
    if (!this.importJob) return null;
    if (this.importJob.status === 'queued') return 'Import: waiting for the running sync to finish…';
    return `${this.importJob.title}: ${this.importJob.step ?? 'starting…'}`;
  });
  /** Whose likes an import brings in: the profile being browsed, else the logged-in account. */
  importTarget = $derived(
    this.#app.session.profile ??
      this.#app.session.account?.username ??
      this.#app.library.linkedAccount?.username ??
      null,
  );

  constructor(app: AppState) {
    this.#app = app;
  }

  async importLibrary() {
    if (this.importing) return;
    const { backend, session, library } = this.#app;
    this.importing = true;
    try {
      // Without a login, update the imported account through its public profile.
      const who =
        session.profile ?? (session.account ? undefined : (library.linkedAccount?.permalinkUrl ?? undefined));
      const r = await backend.importLibrary(who);
      if (!r) return; // cancelled
      notify('success', r.changed ? `Imported ${r.account}: ${r.changes}.` : `${r.account} is up to date.`);
      if (r.changed) await this.refreshAfterImport();
    } catch (e) {
      notify('error', `Import failed: ${errorMessage(e)}`);
    } finally {
      this.importing = false;
    }
  }

  /** Shows what importing a JSON export changed: tags and crates too, besides the lists. */
  async refreshAfterDataImport() {
    const { backend } = this.#app;
    await Promise.all([tags.load(backend), crates.load(backend)]);
    await this.refreshAfterImport();
  }

  /** Shows what an import changed: the library, and the sidebar if it lists the library. */
  async refreshAfterImport() {
    const { views, feed, library, details } = this.#app;
    views.reloads++;
    details.detailsVersion++;
    await library.loadLinkedAccount();
    await library.reloadLibrary();
    if (!library.fromLibrary) return;
    const current = views.view;
    views.playlistTracks = {};
    await views.loadSoundCloudLists();
    if (current.kind === 'playlist') await views.selectView(current);
    if (current.kind === 'feed' && views.view.kind === 'feed') await feed.loadFeed();
  }
}
