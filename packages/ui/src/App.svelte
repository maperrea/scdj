<script lang="ts">
  // The whole ScDJ app. It talks to the backend only through `ScdjBackend`, so the same
  // component runs in the desktop app now and in the web frontend later (PLAN.md Phase 10).
  // The state and logic live in the stores of `./app/` (see `AppState`); this wires them to
  // the components.
  import { onMount } from 'svelte';
  import { errorMessage, type ScdjBackend, type Unsubscribe } from '@scdj/backend';
  import AppHeader from './app/AppHeader.svelte';
  import { AppState } from './app/appState.svelte';
  import { onKeydown, onPointerdown } from './app/keyboard';
  import SearchTabs from './app/SearchTabs.svelte';
  import { describeLogin } from './app/session.svelte';
  import ContextMenu from './ContextMenu.svelte';
  import DetailPanel from './DetailPanel.svelte';
  import DragOverlay from './DragOverlay.svelte';
  import SearchLists from './SearchLists.svelte';
  import TagFilterPopover from './TagFilterPopover.svelte';
  import ValueFilterPopover from './ValueFilterPopover.svelte';
  import { valueFilter } from './valueFilter.svelte';
  import JobsDrawer from './JobsDrawer.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import LogDialog from './LogDialog.svelte';
  import PlayerBar from './PlayerBar.svelte';
  import SavedExportsDialog from './SavedExportsDialog.svelte';
  import SettingsDialog from './SettingsDialog.svelte';
  import Sidebar from './Sidebar.svelte';
  import Toasts from './Toasts.svelte';
  import TrackTable from './TrackTable.svelte';
  import Welcome from './Welcome.svelte';
  import { confirmTitle, exportLines, plannedText, skippedText, tracksText } from './downloadAll';
  import { setImageSource } from './format';
  import { below } from './popover';
  import { bindingFor, formatBinding } from './keybindings.svelte';
  import { closeMenu, contextMenu } from './contextMenu.svelte';
  import { crates } from './crates.svelte';
  import { applyJobEvent, jobs, setJobs } from './jobs.svelte';
  import { tags } from './tags.svelte';
  import { notify, setToastHooks } from './toasts.svelte';
  import { trackTable } from './trackTable.svelte';

  let { backend }: { backend: ScdjBackend } = $props();
  // svelte-ignore state_referenced_locally
  setImageSource(backend.imageSrc);
  // svelte-ignore state_referenced_locally
  trackTable.attach(backend);
  // svelte-ignore state_referenced_locally
  const app = new AppState(backend);
  const {
    session,
    library,
    views,
    sc,
    feed,
    details,
    player,
    volume,
    downloads,
    exports,
    savedExports,
    drag,
    importer,
    ui,
  } = app;

  // Error and warning toasts are logged and link to the Log view.
  setToastHooks({
    onViewLog: () => ui.openLog(),
    logMessage: (level, message) => void backend.logUiMessage(level, message).catch(() => {}),
  });

  onMount(() => {
    const subscriptions: Promise<Unsubscribe>[] = [
      backend.onPlayback((state) => player.onPlayback(state)),
      backend.onPlayRecorded((recorded) => player.onPlayRecorded(recorded)),
      backend.onMediaCommand(
        (command) => void (command === 'next' ? player.playNext() : player.playPrevious()),
      ),
      backend.onLoginProgress((progress) => (session.loginMessage = describeLogin(progress))),
      backend.onJob((event) => {
        applyJobEvent(event);
        if (event.change === 'updated') {
          downloads.onJob(event.job);
          exports.onJob(event.job);
          savedExports.onJob(event.job);
        }
      }),
      ...(app.desktop
        ? [
            app.desktop.onDownloadItem((item) => downloads.onItem(item)),
            app.desktop.onExportItem((item) => exports.onItem(item)),
          ]
        : []),
      backend.onLogEntry((entry) => ui.onLogEntry(entry)),
      backend.onLibrarySynced((r) => {
        notify('info', `Synced from SoundCloud: ${r.changes}.`);
        void importer.refreshAfterImport();
      }),
    ];
    backend
      .recentLog()
      .then((entries) => ui.initLog(entries))
      .catch(() => {});
    backend
      .jobs()
      .then((list) => {
        setJobs(list);
        downloads.restore(jobs.items);
        exports.restore(jobs.items);
      })
      .catch((e: unknown) => notify('error', `Couldn't list the jobs: ${errorMessage(e)}`));

    void (async () => {
      try {
        const settings = await backend.settings();
        ui.load(settings);
        trackTable.load(settings.trackTable);
        volume.load(settings);
      } catch (e) {
        notify('error', `Couldn't load the settings: ${errorMessage(e)}`);
      }
      // Checking the login needs SoundCloud; the library doesn't. Show the remembered
      // account at once, start the check, but don't wait for it when the sidebar lists
      // come from the library (e.g. offline).
      try {
        session.account = await backend.rememberedAccount();
      } catch {
        // The check below reports problems.
      }
      const checked = session.checkSession();
      void tags.load(backend);
      void crates.load(backend);
      await library.loadLibraryCounts();
      await library.loadLinkedAccount();
      if (!library.linkedAccount) await checked;
      session.sessionChecked = true;
      try {
        player.playback = await backend.playbackState();
      } catch (e) {
        notify('error', `Couldn't get the player state: ${errorMessage(e)}`);
      }
      await views.loadLibrary();
    })();

    return () => subscriptions.forEach((s) => s.then((unsubscribe) => unsubscribe()));
  });
</script>

<svelte:window onkeydown={(e) => onKeydown(app, e)} onpointerdowncapture={onPointerdown} />

<div class="app">
  <div class="body">
    <Sidebar {app} />

    <main>
      {#if session.loggingIn && session.loginMessage && session.hasLibrary && !session.showWelcome}
        <div class="banner">{session.loginMessage}</div>
      {/if}
      {#if importer.importMessage}
        <div class="banner">{importer.importMessage}</div>
      {/if}

      {#if !session.sessionChecked}
        <div class="center"><span class="spinner"></span></div>
      {:else if !session.hasLibrary || session.showWelcome}
        <Welcome {session} />
      {:else}
        <AppHeader {app} />

        {#if views.view.kind === 'search' && sc.scSearch && !sc.scSearch.resolved}
          <SearchTabs {sc} />
        {/if}

        <section class="content">
          {#if views.view.kind === 'search' && sc.scSearch && sc.searchTab !== 'tracks'}
            <SearchLists {sc} />
          {:else if views.viewError && !views.currentTracks}
            <div class="center message">
              <p>{views.viewError}</p>
              <button class="btn" onclick={() => views.refresh()}>Try again</button>
            </div>
          {:else if views.currentTracks === null}
            <div class="center">
              <span class="spinner"></span>
              <span class="loading">{views.liveView ? 'Loading from SoundCloud…' : 'Loading…'}</span>
            </div>
          {:else if views.filtered.length === 0 && views.filterKey}
            <div class="center message">
              <p>No tracks match the filters.</p>
              <div class="actions">
                <button
                  class="btn"
                  onclick={() => {
                    tags.clearFilter();
                    valueFilter.clear();
                  }}
                >
                  Clear filters
                </button>
                {#if tags.filterKey}
                  <button class="btn" onclick={(e) => (tags.filterPopover = below(e.currentTarget))}>
                    Edit tag filter
                  </button>
                {/if}
                {#if valueFilter.filterKey}
                  <button class="btn" onclick={(e) => (valueFilter.popover = below(e.currentTarget))}>
                    Edit filters
                  </button>
                {/if}
              </div>
            </div>
          {:else if views.filtered.length === 0 && views.search}
            <div class="center message"><p>No tracks match “{views.search}”.</p></div>
          {:else if views.filtered.length === 0}
            <div class="center message">
              {#if views.view.kind === 'search'}
                <p>
                  {views.viewError ?? `No tracks found for “${views.view.query}”.`}
                  {#if sc.scSearch && (sc.scSearch.users.length || sc.scSearch.playlists.length)}
                    See the People and Playlists tabs.
                  {/if}
                </p>
              {:else if views.view.kind === 'feed'}
                <p>
                  {feed.feedAll ? 'Your feed is empty.' : 'Nothing new.'} New tracks from the accounts you follow
                  show up here after each update from SoundCloud.
                </p>
              {:else if views.view.kind === 'notHeard'}
                <p>You've heard everything in your library.</p>
              {:else if views.view.kind === 'untagged'}
                <p>Every track in your library has a tag.</p>
              {:else if views.view.kind === 'tag'}
                <p>No tracks tagged {views.tagViewTag?.name ?? 'this tag'} yet</p>
              {:else if views.view.kind === 'crate'}
                <p>
                  This crate is empty. Drag tracks onto it in the sidebar{bindingFor('addToLastCrate')
                    ? `, or press ${formatBinding(bindingFor('addToLastCrate'))} on a track to add it to the last-used crate`
                    : ''}.
                </p>
              {:else if views.view.kind !== 'library'}
                <p>Nothing here yet.</p>
              {:else if importer.importTarget}
                <p>Your ScDJ library is empty. Import your SoundCloud likes and playlists to fill it.</p>
                <button class="btn" disabled={importer.importing} onclick={() => importer.importLibrary()}>
                  {importer.importing ? 'Importing…' : 'Import from SoundCloud'}
                </button>
              {:else}
                <p>Your ScDJ library is empty. Log in to import your SoundCloud likes and playlists.</p>
              {/if}
            </div>
          {:else}
            <TrackTable
              {app}
              footer={views.view.kind === 'search' && sc.scSearch?.moreTracks ? showMoreTracks : undefined}
            />
          {/if}
        </section>
      {/if}
    </main>

    {#if tags.filterPopover}
      <TagFilterPopover anchor={tags.filterPopover} onclose={() => (tags.filterPopover = null)} />
    {/if}
    {#if valueFilter.popover}
      <ValueFilterPopover anchor={valueFilter.popover} onclose={() => (valueFilter.popover = null)} />
    {/if}

    {#if details.detailsOpen && details.detailTrack && session.sessionChecked && session.hasLibrary && !session.showWelcome}
      <DetailPanel {app} track={details.detailTrack} />
    {/if}
  </div>

  {#snippet showMoreTracks()}
    <div class="more">
      <button class="btn" disabled={sc.loadingMoreTracks} onclick={() => sc.moreSearchTracks()}>
        {sc.loadingMoreTracks ? 'Loading…' : 'Show more'}
      </button>
    </div>
  {/snippet}

  <PlayerBar {app} />
  {#if ui.showJobs}<JobsDrawer {ui} />{/if}
  {#if ui.showLog}
    <LogDialog {backend} onclose={() => (ui.showLog = false)} />
  {/if}
  {#if ui.showExports}
    <SavedExportsDialog {app} />
  {/if}
  {#if downloads.pendingPlan}
    {@const plan = downloads.pendingPlan}
    {@const skipped = skippedText(plan)}
    <ConfirmDialog
      title={confirmTitle(plan.ids.length, plan.viewName)}
      confirmLabel={`Download ${tracksText(plan.ids.length)}`}
      onconfirm={() => downloads.confirmAll()}
      oncancel={() => (downloads.pendingPlan = null)}
    >
      <p>{plannedText(plan)}</p>
      {#if skipped}<p>Skipped: {skipped}</p>{/if}
      <p>
        Downloads run one at a time in the background; you can cancel them from this list's button or the jobs
        drawer.{downloads.batch ? ' These start after the downloads already waiting or running.' : ''}
      </p>
    </ConfirmDialog>
  {/if}
  {#if exports.pendingPlan}
    {@const plan = exports.pendingPlan}
    <ConfirmDialog
      title={`Export ${tracksText(plan.ids.length)} from ${plan.viewName} to ${plan.folder}?`}
      confirmLabel={`Export ${tracksText(plan.ids.length)}`}
      onconfirm={() => exports.confirm()}
      oncancel={() => (exports.pendingPlan = null)}
    >
      {#each exportLines(plan) as line (line)}<p>{line}</p>{/each}
      {#if plan.source}
        <label class="check">
          <input type="checkbox" bind:checked={exports.save} />
          Save this export, to sync new songs later
        </label>
      {/if}
      <p>The export runs in the background; you can cancel it from here or the jobs drawer.</p>
    </ConfirmDialog>
  {/if}
  <Toasts />
  <DragOverlay {drag} />
  {#if contextMenu.current}
    <ContextMenu
      x={contextMenu.current.x}
      y={contextMenu.current.y}
      items={contextMenu.current.items}
      keyboard={contextMenu.current.keyboard}
      onclose={closeMenu}
    />
  {/if}
  {#if ui.showSettings && ui.settings}
    <SettingsDialog {app} settings={ui.settings} />
  {/if}
</div>

<style>
  .app {
    height: 100vh;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  main {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .banner {
    padding: 10px 20px;
    background: var(--accent-soft);
    color: var(--accent);
    border-bottom: 1px solid var(--border);
  }
  .more {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .content {
    flex: 1;
    min-height: 0;
  }
  .center {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
  }
  .actions {
    display: flex;
    gap: 8px;
  }
  .message p {
    margin: 0;
    color: var(--text-dim);
    max-width: 520px;
    text-align: center;
    line-height: 1.5;
    user-select: text;
  }
  .loading {
    color: var(--text-dim);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 8px;
    color: var(--text);
  }
  .spinner {
    width: 22px;
    height: 22px;
    border-width: 3px;
  }
</style>
