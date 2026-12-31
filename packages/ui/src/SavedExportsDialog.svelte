<script lang="ts">
  // The export manager: the saved exports by device, each synced for new songs with one click.
  import { onMount } from 'svelte';
  import { errorMessage } from '@scdj/backend';
  import type { SavedExportRow } from '@scdj/types';
  import type { AppState } from './app/appState.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import { localDay, plural } from './format';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { notify } from './toasts.svelte';

  let { app }: { app: AppState } = $props();
  // svelte-ignore state_referenced_locally
  const { savedExports, exports, ui } = app;

  /** The export asked about before it is removed. */
  let removing = $state<SavedExportRow | null>(null);

  onMount(() => savedExports.watch());

  const close = () => (ui.showExports = false);

  function songs(row: SavedExportRow): string {
    return row.newCount > 0
      ? `${plural(row.trackCount, 'song')} · ${row.newCount.toLocaleString()} new`
      : 'Up to date';
  }

  function showFolder(row: SavedExportRow) {
    app.desktop
      ?.showInFolder(row.folder)
      .catch((e: unknown) => notify('error', `Couldn't show the folder: ${errorMessage(e)}`));
  }
</script>

<Modal
  label="Exports"
  width={760}
  zIndex={30}
  style="height: min(560px, calc(100vh - 48px)); display: flex; flex-direction: column"
  onclose={close}
>
  <header>
    <h2>Exports</h2>
    <button class="icon-btn" aria-label="Close" title="Close (Esc)" onclick={close}>
      <Icon name="x" size={16} />
    </button>
  </header>

  {#if exports.run}
    <div class="running">
      <span class="spinner"></span>
      <span class="grow">
        Exporting…{exports.left === null ? '' : ` ${plural(exports.left, 'song')} left`}
      </span>
      <button class="btn small" onclick={() => exports.cancel()}>Cancel</button>
    </div>
  {/if}

  {#if savedExports.error !== null}
    <div class="failed" role="alert">
      <span class="grow">Couldn't list the saved exports: {savedExports.error}</span>
      <button class="btn small" onclick={() => savedExports.refresh()}>Retry</button>
    </div>
  {/if}

  {#if savedExports.list === null}
    {#if savedExports.error === null}<div class="loading"><span class="spinner"></span></div>{/if}
  {:else if savedExports.devices.length === 0}
    <p class="empty">
      No saved exports yet. Open a list (a crate, a tag, a playlist, …), click “Export…” and keep “Save this
      export” ticked: it then shows up here, and one click copies the songs added since.
    </p>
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
              title={blocked ?? `Copy the new songs of every export on ${device.name}`}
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
                  <div class="folder ellipsis" title={row.folder || device.name}>
                    {row.folder || 'Top folder'}
                  </div>
                </div>
                <div class="state">
                  {#if !row.sourceMissing}
                    <div class:new={row.newCount > 0}>{songs(row)}</div>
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
                  title={rowBlocked ?? 'Copy the new songs (nothing in the folder is deleted or overwritten)'}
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
</Modal>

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
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 14px 6px 22px;
    border-bottom: 1px solid var(--border);
  }
  h2 {
    flex: 1;
    font-size: 17px;
    margin: 8px 0;
  }
  .running {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 22px;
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
    margin: 0;
    padding: 24px 22px;
    color: var(--text-dim);
    line-height: 1.5;
  }
  .devices {
    flex: 1;
    min-height: 0;
    padding: 6px 0 14px;
    overflow-y: auto;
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
