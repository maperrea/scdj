<script lang="ts">
  import type { DesktopFeatures } from '@scdj/backend';
  import { errorMessage } from '@scdj/backend';
  import type { Account, AppSettings } from '@scdj/types';
  import Icon from './Icon.svelte';
  import { notify } from './toasts.svelte';

  interface Props {
    settings: AppSettings;
    /** Desktop-only settings (folders) need these; absent in a web backend. */
    desktop?: DesktopFeatures;
    /** The logged-in account, if any. */
    account?: Account | null;
    /** Why the login isn't in a keychain, if it isn't. */
    storageWarning?: string | null;
    /** The session comes from an environment variable and isn't saved. */
    sessionFromEnv?: boolean;
    onchange: (settings: AppSettings) => void;
    /** Turns adding new feed tracks to the library on or off. */
    onfeedadds: (enabled: boolean) => void;
    onclose: () => void;
  }

  let {
    settings,
    desktop,
    account = null,
    storageWarning = null,
    sessionFromEnv = false,
    onchange,
    onfeedadds,
    onclose,
  }: Props = $props();

  async function changeDownloadDir() {
    if (!desktop) return;
    const picked = await desktop.pickFolder(settings.downloadDir);
    if (picked) await saveDownloadDir(picked);
  }

  async function saveDownloadDir(dir: string | null) {
    if (!desktop) return;
    try {
      onchange(await desktop.setDownloadDir(dir));
    } catch (e) {
      notify('error', `Couldn't save the setting: ${errorMessage(e)}`);
    }
  }

  function reveal(path: string) {
    desktop?.showInFolder(path).catch((e) => notify('error', `Couldn't open ${path}: ${errorMessage(e)}`));
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="backdrop" role="presentation" onclick={onclose}>
  <div
    class="dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="settings-title"
    tabindex="-1"
    onclick={(e) => e.stopPropagation()}
    onkeydown={() => {}}
  >
    <header>
      <h2 id="settings-title">Settings</h2>
      <button class="close" aria-label="Close" onclick={onclose}><Icon name="x" size={16} /></button>
    </header>

    {#if account}
      <section>
        <h3>SoundCloud account</h3>
        <p class="hint">Logged in as <strong>{account.username}</strong>.</p>
        {#if sessionFromEnv}
          <p class="hint">
            The login comes from the <code>SCDJ_SC_OAUTH_TOKEN</code> environment variable and isn't saved.
          </p>
        {:else if storageWarning}
          <div class="warning" role="note">{storageWarning}</div>
        {:else}
          <p class="hint">Your login is saved in the system keychain.</p>
        {/if}
      </section>
    {/if}

    {#if desktop}
      <section>
        <h3>Downloads</h3>
        <p class="hint">Originals you download are saved here (also used by <code>scdj download</code>).</p>
        <div class="path">
          <Icon name="folder" size={14} />
          <span title={settings.downloadDir}>{settings.downloadDir}</span>
          {#if settings.downloadDirIsDefault}<span class="tag">default</span>{/if}
        </div>
        <div class="buttons">
          <button class="button" onclick={changeDownloadDir}>Change…</button>
          <button
            class="button"
            disabled={settings.downloadDirIsDefault}
            onclick={() => saveDownloadDir(null)}
          >
            Use default
          </button>
          <button class="button" onclick={() => reveal(settings.downloadDir)}>Show in folder</button>
        </div>
      </section>
    {/if}

    <section>
      <h3>Feed</h3>
      <p class="hint">
        New tracks from the accounts you follow are listed in the Feed. They join your library when you add
        them (the + button) or like them on SoundCloud.
      </p>
      <label class="check">
        <input
          type="checkbox"
          checked={settings.feedAddsToLibrary}
          onchange={(e) => onfeedadds(e.currentTarget.checked)}
        />
        Add new feed tracks to the library automatically
      </label>
    </section>

    {#if settings.libraryPath}
      <section>
        <h3>Library</h3>
        <p class="hint">Your ScDJ library: tags, crates, and settings, in one database file.</p>
        <div class="path">
          <Icon name="disc" size={14} />
          <span title={settings.libraryPath}>{settings.libraryPath}</span>
        </div>
        {#if desktop}
          <div class="buttons">
            <button class="button" onclick={() => reveal(settings.libraryPath!)}>Show in folder</button>
          </div>
        {/if}
      </section>
    {/if}
  </div>
</div>

<style>
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
  }
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 20;
  }
  .dialog {
    width: min(560px, calc(100vw - 48px));
    max-height: calc(100vh - 48px);
    overflow-y: auto;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: 10px;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
    padding: 6px 22px 22px;
    outline: none;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  h2 {
    font-size: 17px;
    margin: 14px 0;
  }
  h3 {
    margin: 0 0 4px;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-faint);
  }
  section {
    padding: 14px 0;
    border-top: 1px solid var(--border);
  }
  .hint {
    margin: 0 0 10px;
    color: var(--text-dim);
    font-size: 12px;
  }
  code {
    font-family: var(--mono);
    font-size: 11px;
    background: var(--bg-elev-2);
    padding: 1px 4px;
    border-radius: 3px;
  }
  .path {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--radius);
    background: var(--bg-elev-2);
    font-family: var(--mono);
    font-size: 12px;
    color: var(--text);
    user-select: text;
  }
  .path span:not(.tag) {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .warning {
    padding: 8px 10px;
    border-radius: var(--radius);
    border-left: 3px solid var(--warn);
    background: rgba(232, 177, 62, 0.08);
    font-size: 12px;
    line-height: 1.5;
    user-select: text;
    word-break: break-word;
  }
  .tag {
    font-family: var(--font);
    font-size: 10px;
    text-transform: uppercase;
    color: var(--text-faint);
  }
  .buttons {
    display: flex;
    gap: 8px;
    margin-top: 10px;
  }
  .button {
    padding: 6px 12px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    cursor: pointer;
  }
  .button:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .close {
    background: none;
    border: none;
    color: var(--text-faint);
    cursor: pointer;
    display: flex;
    padding: 4px;
    border-radius: 4px;
  }
  .close:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
</style>
