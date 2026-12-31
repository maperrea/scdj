<script lang="ts">
  // The export manager, a page of its own: the saved exports by device, each synced for new songs
  // with one click, and in their place the panel that creates new ones.
  import { onMount } from 'svelte';
  import { errorMessage } from '@scdj/backend';
  import type { SavedExportRow } from '@scdj/types';
  import type { AppState } from './app/appState.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import FolderPath from './FolderPath.svelte';
  import { localDay, plural } from './format';
  import Icon from './Icon.svelte';
  import NewExportPanel from './NewExportPanel.svelte';
  import { notify } from './toasts.svelte';

  let { app }: { app: AppState } = $props();
  // svelte-ignore state_referenced_locally
  const { savedExports, exports } = app;

  let creating = $derived(savedExports.creating);

  /** The export asked about before it is removed. */
  let removing = $state<SavedExportRow | null>(null);

  onMount(() => savedExports.watch());

  function tracks(row: SavedExportRow): string {
    return row.newCount > 0
      ? `${plural(row.trackCount, 'track')} · ${row.newCount.toLocaleString()} new`
      : 'Up to date';
  }

  function showFolder(row: SavedExportRow) {
    app.desktop
      ?.showInFolder(row.folder)
      .catch((e: unknown) => notify('error', `Couldn't show the folder: ${errorMessage(e)}`));
  }
</script>

<header>
  <div class="bar">
    <h1>{creating ? 'New export' : 'Exports'}</h1>
    {#if creating}
      <button class="btn" title="Back to the saved exports" onclick={() => (savedExports.creating = null)}>
        Back
      </button>
    {:else}
      {@render newButton()}
    {/if}
  </div>
</header>

{#snippet newButton()}
  <button class="btn primary" onclick={() => savedExports.startNew()}>New export…</button>
{/snippet}

{#if exports.run}
  <div class="running">
    <span class="spinner"></span>
    <span class="grow">
      Exporting…{exports.left === null ? '' : ` ${plural(exports.left, 'track')} left`}
    </span>
    <button class="btn small" onclick={() => exports.cancel()}>Cancel</button>
  </div>
{/if}

{#if creating}
  <NewExportPanel state={creating} onback={() => (savedExports.creating = null)} />
{:else}
  {#if savedExports.error !== null}
    <div class="failed" role="alert">
      <span class="grow">Couldn't list the saved exports: {savedExports.error}</span>
      <button class="btn small" onclick={() => savedExports.refresh()}>Retry</button>
    </div>
  {/if}

  {#if savedExports.list === null}
    {#if savedExports.error === null}<div class="loading"><span class="spinner"></span></div>{/if}
  {:else if savedExports.devices.length === 0}
    <div class="empty">
      <p>
        No saved exports yet. Pick playlists and crates here, or open any list, click “Export…” and keep “Save
        this export” ticked. Saved exports show up here, and one click copies the tracks added since.
      </p>
      {@render newButton()}
    </div>
  {:else}
    <div class="devices">
      {#each savedExports.devices as device (device.key)}
        {@const blocked = savedExports.blocked(device.exports)}
        <section>
          <div class="device">
            <h3 title={device.name}>{device.name}</h3>
            {#if !device.connected}<span class="badge">Not connected</span>{/if}
            <span class="grow"></span>
            <button
              class="btn small"
              disabled={blocked !== null}
              title={blocked ?? `Copy the new tracks of every export on ${device.name}`}
              onclick={() => savedExports.sync(device.exports, device.name)}
            >
              Sync all{device.newCount > 0 ? ` (${device.newCount.toLocaleString()} new)` : ''}
            </button>
          </div>
          <ul>
            {#each device.exports as row (row.id)}
              {@const rowBlocked = savedExports.blocked([row])}
              <li>
                <div class="what">
                  <div class="name">
                    <span class="ellipsis" title={row.name}>{row.name}</span>
                    {#if row.sourceMissing}<span class="badge warn">Source deleted</span>{/if}
                  </div>
                  <div class="folder">
                    <FolderPath path={row.folder || 'Top folder'} title={row.folder || device.name} />
                  </div>
                </div>
                <div class="state">
                  {#if !row.sourceMissing}
                    <div class:new={row.newCount > 0}>{tracks(row)}</div>
                    {#if row.skippedCount > 0}
                      <div
                        class="skipped"
                        title="Protected (DRM), preview-only or blocked, or no file was offered"
                      >
                        {row.skippedCount.toLocaleString()} can't be downloaded
                      </div>
                    {/if}
                  {/if}
                  <div
                    class="synced"
                    title={row.lastSyncedAt ? new Date(row.lastSyncedAt).toLocaleString() : undefined}
                  >
                    {row.lastSyncedAt ? `Synced ${localDay(row.lastSyncedAt)}` : 'Never finished'}
                  </div>
                </div>
                <button
                  class="btn small"
                  disabled={rowBlocked !== null}
                  title={rowBlocked ??
                    'Copy the new tracks (nothing in the folder is deleted or overwritten)'}
                  onclick={() => savedExports.sync([row], row.name)}
                >
                  Sync
                </button>
                <button
                  class="icon-btn"
                  class:hidden={!row.connected}
                  title="Show folder"
                  aria-label={`Show the folder of ${row.name}`}
                  onclick={() => showFolder(row)}
                >
                  <Icon name="folder" size={15} />
                </button>
                <button
                  class="icon-btn"
                  title="Remove"
                  aria-label={`Remove ${row.name}`}
                  onclick={() => (removing = row)}
                >
                  <Icon name="x" size={15} />
                </button>
              </li>
            {/each}
          </ul>
        </section>
      {/each}
    </div>
  {/if}
{/if}

{#if removing}
  {@const row = removing}
  <ConfirmDialog
    title={`Remove the export of ${row.name}?`}
    confirmLabel="Remove"
    onconfirm={() => {
      void savedExports.remove(row); // first: `row` follows `removing`
      removing = null;
    }}
    oncancel={() => (removing = null)}
  >
    <p>ScDJ forgets this export. The files already copied to {row.deviceName} stay there.</p>
  </ConfirmDialog>
{/if}

<style>
  /* Like the header of a track list (AppHeader). */
  header {
    /* The same room at the side as the list below leaves for its scrollbar, so the buttons line up. */
    /* Always there: WebKitGTK ignores `scrollbar-gutter`. */
    overflow-y: scroll;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 18px 22px 14px;
    max-width: var(--page-width);
  }
  h1 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 22px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .running {
    display: flex;
    align-items: center;
    gap: 10px;
    /* Cancel lines up with the buttons below (which leave 10px for the scrollbar). */
    padding: 8px max(32px, calc(100% - var(--page-width) + 22px)) 8px 22px;
    border-bottom: 1px solid var(--border);
    background: var(--accent-soft);
    font-variant-numeric: tabular-nums;
  }
  .failed {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 22px;
    border-bottom: 1px solid var(--border);
    color: var(--danger);
    overflow-wrap: anywhere;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .small {
    flex: none;
    padding: 4px 10px;
    font-size: 12px;
  }
  .loading {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .empty {
    max-width: 600px;
    padding: 24px 22px;
    color: var(--text-dim);
    line-height: 1.5;
  }
  .empty p {
    margin: 0 0 16px;
  }
  .devices {
    flex: 1;
    min-height: 0;
    padding: 6px 0 14px;
    overflow-y: scroll;
  }
  .device {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 22px 6px;
  }
  h3 {
    min-width: 0;
    margin: 0;
    font-size: 14px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badge {
    flex: none;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  section {
    max-width: var(--page-width);
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 22px;
  }
  li:hover {
    background: var(--bg-hover);
  }
  .what {
    flex: 1;
    min-width: 0;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 600;
  }
  .ellipsis {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .folder {
    margin-top: 2px;
    color: var(--text-faint);
    font-size: 12px;
  }
  .state {
    flex: none;
    color: var(--text-dim);
    font-size: 12px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .new {
    color: var(--accent);
  }
  .skipped,
  .synced {
    margin-top: 2px;
    color: var(--text-faint);
  }
  .hidden {
    visibility: hidden;
  }
</style>
