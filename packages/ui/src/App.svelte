<script lang="ts">
  // The whole ScDJ app. It talks to the backend only through `ScdjBackend`, so the same
  // component runs in the desktop app now and in the web frontend later (PLAN.md Phase 10).
  // The state and logic live in the stores of `./app/` (see `AppState`); this wires them to
  // the components.
  import { onMount } from 'svelte';
  import { errorMessage, type ScdjBackend, type Unsubscribe } from '@scdj/backend';
  import AppHeader from './app/AppHeader.svelte';
  import { AppState } from './app/appState.svelte';
  import { onKeydown } from './app/keyboard';
  import { RESTART_AFTER_MS } from './app/player.svelte';
  import SearchTabs from './app/SearchTabs.svelte';
  import { describeLogin } from './app/session.svelte';
  import { openTrackMenu } from './app/crateMenus';
  import ContextMenu from './ContextMenu.svelte';
  import CrateTree from './CrateTree.svelte';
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
  import SettingsDialog from './SettingsDialog.svelte';
  import Sidebar from './Sidebar.svelte';
  import Toasts from './Toasts.svelte';
  import TrackTable from './TrackTable.svelte';
  import Welcome from './Welcome.svelte';
  import { confirmTitle, plannedText, skippedText, tracksText } from './downloadAll';
  import { exportLines } from './exportFolder';
  import { setImageSource } from './format';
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
    rows,
    selection,
    details,
    player,
    volume,
    downloads,
    exports,
    edits,
    tagging,
    crating,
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
        downloads.restore(list);
        exports.restore(list);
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

<svelte:window onkeydown={(e) => onKeydown(app, e)} />

<div class="app">
  <div class="body">
    <Sidebar
      account={session.account}
      profile={session.profile}
      savedAccount={library.fromLibrary ? (library.linkedAccount?.username ?? null) : null}
      playlists={views.playlists}
      view={views.view}
      likesCount={views.likes?.length ?? null}
      feedUnseen={library.fromLibrary ? feed.feedUnseen : null}
      libraryCount={library.libraryTotal}
      notHeardCount={library.notHeardTotal}
      untaggedCount={library.untaggedTotal}
      onmanagetags={() => ui.openSettings('tags')}
      loggingIn={session.loggingIn}
      onselect={(next) => views.selectView(next)}
      onlogin={() => (session.showWelcome = true)}
      onlogout={() => session.logout()}
      onbrowse={(who) => session.browse(who)}
      onsearch={(q) => void sc.runSearch(q)}
      lastSearch={sc.lastSearch}
      collapsed={ui.sidebarCollapsed}
      oncollapse={(next) => ui.collapseSidebar(next)}
      onsettings={() => ui.openSettings(null)}
      activeJobs={ui.activeJobs}
      jobsOpen={ui.showJobs}
      onjobs={() => (ui.showJobs = !ui.showJobs)}
      unseenLogErrors={ui.unseenLogErrors}
      onlog={() => ui.openLog()}
      crates={cratesSection}
    />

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
        <Welcome
          loggingIn={session.loggingIn}
          loginMessage={session.loginMessage}
          onlogin={(method) => session.login(method)}
          onbrowse={(p) => session.browse(p)}
          onback={session.hasLibrary ? () => (session.showWelcome = false) : undefined}
        />
      {:else}
        <AppHeader {app} />

        {#if views.view.kind === 'search' && sc.scSearch && !sc.scSearch.resolved}
          <SearchTabs {sc} />
        {/if}

        <section class="content">
          {#if views.view.kind === 'search' && sc.scSearch && sc.searchTab !== 'tracks'}
            <SearchLists
              tab={sc.searchTab}
              users={sc.scSearch.users}
              playlists={sc.scSearch.playlists}
              onuser={(u) => void sc.openUser(u)}
              onplaylist={(p) => void sc.openPlaylist(p)}
            />
          {:else if views.viewError && !views.currentTracks}
            <div class="center message">
              <p>{views.viewError}</p>
              <button class="button" onclick={() => views.refresh()}>Try again</button>
            </div>
          {:else if views.currentTracks === null || views.loadingView}
            <div class="center">
              <span class="spinner"></span>
              <span class="loading">{views.liveView ? 'Loading from SoundCloud…' : 'Loading…'}</span>
            </div>
          {:else if views.filtered.length === 0 && views.filterKey}
            <div class="center message">
              <p>No tracks match the filters.</p>
              <div class="actions">
                <button
                  class="button"
                  onclick={() => {
                    tags.clearFilter();
                    valueFilter.clear();
                  }}
                >
                  Clear filters
                </button>
                {#if tags.filterKey}
                  <button
                    class="button"
                    onclick={(e) => {
                      const rect = e.currentTarget.getBoundingClientRect();
                      tags.filterPopover = { x: rect.left, y: rect.bottom + 4 };
                    }}
                  >
                    Edit tag filter
                  </button>
                {/if}
                {#if valueFilter.filterKey}
                  <button
                    class="button"
                    onclick={(e) => {
                      const rect = e.currentTarget.getBoundingClientRect();
                      valueFilter.popover = { x: rect.left, y: rect.bottom + 4 };
                    }}
                  >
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
                <p>
                  {views.search ? 'No unheard tracks match.' : "You've heard everything in your library."}
                </p>
              {:else if views.view.kind === 'untagged'}
                <p>
                  {views.search ? 'No untagged tracks match.' : 'Every track in your library has a tag.'}
                </p>
              {:else if views.view.kind === 'tag'}
                <p>
                  {views.search
                    ? 'No tracks match.'
                    : `No tracks tagged ${views.tagViewTag?.name ?? 'this tag'} yet`}
                </p>
              {:else if views.view.kind === 'crate'}
                <p>
                  {views.search ? 'No tracks match.' : 'This crate is empty.'}
                  Drag tracks onto it in the sidebar{bindingFor('addToLastCrate')
                    ? `, or press ${formatBinding(bindingFor('addToLastCrate'))} on a track to add it to the last-used crate`
                    : ''}.
                </p>
              {:else if views.view.kind !== 'library'}
                <p>Nothing here yet.</p>
              {:else if importer.importTarget}
                <p>Your ScDJ library is empty. Import your SoundCloud likes and playlists to fill it.</p>
                <button class="button" disabled={importer.importing} onclick={() => importer.importLibrary()}>
                  {importer.importing ? 'Importing…' : 'Import from SoundCloud'}
                </button>
              {:else}
                <p>Your ScDJ library is empty. Log in to import your SoundCloud likes and playlists.</p>
              {/if}
            </div>
          {:else}
            <TrackTable
              tracks={views.filtered}
              resetKey={`${views.viewKey}|${views.search}|${trackTable.sortId}|${views.filterKey}`}
              onrange={views.isPaged ? (start, end) => void views.paged.ensure(start, end) : undefined}
              forcedColumns={views.view.kind === 'likes' ? ['liked'] : []}
              bind:selectedId={selection.selectedId}
              bind:selectedIds={selection.selectedIds}
              bind:anchorId={selection.anchorId}
              bind:editing={edits.editing}
              currentId={player.playback.trackId}
              status={player.playback.status}
              canDownload={!!app.desktop}
              downloadFor={(id) => downloads.stateOf(id)}
              onplay={(track) => void player.play(track)}
              ondownload={(track) => downloads.download(track)}
              onopen={app.desktop ? (url) => ui.openUrl(url) : undefined}
              onadd={views.view.kind === 'feed' || views.liveView
                ? (track) => rows.addToLibrary(track)
                : undefined}
              onseen={views.view.kind === 'feed'
                ? (track, seen) => void feed.markSeen([track], seen)
                : undefined}
              onsort={(sort) => edits.setSort(sort)}
              onedit={(track, field) => edits.editField(track, field)}
              onrowpress={(track, e) => drag.pressRow(e, track)}
              onrowmenu={(track, e) => openTrackMenu(app, track, e)}
              footer={views.view.kind === 'search' && sc.scSearch?.moreTracks ? showMoreTracks : undefined}
            />
          {/if}
        </section>
      {/if}
    </main>

    {#if tags.filterPopover}
      <TagFilterPopover
        x={tags.filterPopover.x}
        y={tags.filterPopover.y}
        onclose={() => (tags.filterPopover = null)}
      />
    {/if}
    {#if valueFilter.popover}
      <ValueFilterPopover
        x={valueFilter.popover.x}
        y={valueFilter.popover.y}
        onclose={() => (valueFilter.popover = null)}
      />
    {/if}

    {#if details.detailsOpen && details.detailTrack && session.sessionChecked && session.hasLibrary && !session.showWelcome}
      {@const detailTrack = details.detailTrack}
      <DetailPanel
        track={detailTrack}
        ontap={(t, timeMs) => app.tapping.tap(t, timeMs)}
        tappable={player.playback.trackId === detailTrack.id &&
          (player.playback.status === 'playing' || player.playback.status === 'paused')}
        onedit={(t, field) => edits.editField(t, field)}
        details={details.details}
        playing={player.playback.trackId === detailTrack.id && player.playback.status === 'playing'}
        canDownload={!!app.desktop}
        download={downloads.stateOf(detailTrack.id)}
        onplay={(t) =>
          void (player.playback.trackId === t.id &&
          (player.playback.status === 'playing' || player.playback.status === 'paused')
            ? player.toggle()
            : player.play(t))}
        onopen={app.desktop ? (url) => ui.openUrl(url) : undefined}
        ondownload={(track) => downloads.download(track)}
        onplaylist={(id) => void views.selectView({ kind: 'playlist', id })}
        oncrate={(id) => void views.selectView({ kind: 'crate', id })}
        onremovefromcrate={(id) => void crating.removeTrackFrom(id, detailTrack)}
        onclose={() => (details.detailsOpen = false)}
        {backend}
        tagTargets={details.tagTargets}
        ontag={(tag) => void tagging.toggleTag(tag)}
        onmanagetags={() => ui.openSettings('tags')}
      />
    {/if}
  </div>

  {#snippet cratesSection()}
    <CrateTree
      {app}
      view={views.view}
      collapsed={ui.sidebarCollapsed}
      oncollapse={(next) => ui.collapseSidebar(next)}
      onselect={(next) => views.selectView(next)}
    />
  {/snippet}

  {#snippet showMoreTracks()}
    <div class="more">
      <button class="button" disabled={sc.loadingMoreTracks} onclick={() => sc.moreSearchTracks()}>
        {sc.loadingMoreTracks ? 'Loading…' : 'Show more'}
      </button>
    </div>
  {/snippet}

  <PlayerBar
    playback={player.playback}
    track={player.nowPlaying}
    waveform={player.waveform}
    ontoggle={() => player.toggle()}
    onstop={() => player.stop()}
    onprevious={() => void player.playPrevious()}
    onnext={() => void player.playNext()}
    hasPrevious={player.queue.hasPrevious || player.playback.positionMs > RESTART_AFTER_MS}
    hasNext={player.queue.hasNext}
    onseek={(positionMs) => player.seek(positionMs)}
    onopen={app.desktop ? (url) => ui.openUrl(url) : undefined}
    volume={volume.volume}
    muted={volume.muted}
    onvolume={(value) => volume.setVolume(value)}
    onmute={(next) => volume.setMuted(next)}
  />
  {#if ui.showJobs}
    <JobsDrawer
      items={jobs.items}
      oncancel={(id) => ui.cancelJob(id)}
      onclear={() => ui.clearFinishedJobs()}
      onclose={() => (ui.showJobs = false)}
    />
  {/if}
  {#if ui.showLog}
    <LogDialog {backend} onclose={() => (ui.showLog = false)} />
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
      <p>Downloads run one at a time in the background; you can cancel them from here or the jobs drawer.</p>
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
    <SettingsDialog
      {backend}
      section={ui.settingsSection}
      settings={ui.settings}
      desktop={app.desktop}
      account={session.account}
      storageWarning={session.storageWarning}
      sessionFromEnv={session.sessionFromEnv}
      onchange={(next) => (ui.settings = next)}
      onfeedadds={(enabled) => ui.setFeedAddsToLibrary(enabled)}
      onkeynotation={(notation) => ui.setKeyNotation(notation)}
      onkeybindings={(bindings) => ui.setKeybindings(bindings)}
      ontagschanged={(remap, structural) => tagging.onTagsChanged(remap, structural)}
      ondataimported={() => importer.refreshAfterDataImport()}
      onclose={() => (ui.showSettings = false)}
    />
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
  .button {
    padding: 7px 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    cursor: pointer;
  }
  .button:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .spinner {
    width: 22px;
    height: 22px;
    border: 3px solid var(--accent-soft);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
