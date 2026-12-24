<script lang="ts">
  import type { DesktopFeatures } from '@scdj/backend';
  import { errorMessage, type FileFilter, type ScdjBackend } from '@scdj/backend';
  import type { Account, AppSettings, BackupsDto, DataImportSummary, KeyNotationDto } from '@scdj/types';
  import Icon from './Icon.svelte';
  import TagManager from './TagManager.svelte';
  import {
    ACTIONS,
    bindingFor,
    bindingFromEvent,
    formatBinding,
    isModifierKey,
    isReserved,
    keybindings,
    setOverrides,
    tagSlotFromEvent,
    withBinding,
    type ActionId,
  } from './keybindings.svelte';
  import { notify } from './toasts.svelte';

  interface Props {
    backend: ScdjBackend;
    /** Scrolls to this section when opened (`tags`). */
    section?: 'tags' | null;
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
    onfeedadds: (enabled: boolean) => void | Promise<void>;
    onkeynotation: (notation: KeyNotationDto) => void | Promise<void>;
    /** Saves the keyboard shortcut overrides. */
    onkeybindings: (bindings: Record<string, string>) => void | Promise<void>;
    /** Tags were created, changed, merged or deleted; `remap` says which tag ids went where (`null`: removed). */
    ontagschanged?: (remap?: Map<string, string | null>, structural?: boolean) => void;
    /** A JSON import changed the library: reload what the app shows. */
    ondataimported?: () => void | Promise<void>;
    onclose: () => void;
  }

  let {
    backend,
    section = null,
    settings,
    desktop,
    account = null,
    storageWarning = null,
    sessionFromEnv = false,
    onchange,
    onfeedadds,
    onkeynotation,
    onkeybindings,
    ontagschanged,
    ondataimported,
    onclose,
  }: Props = $props();

  // A failed save leaves the setting as it was, so nothing would redraw the boxes: put them back.
  let feedAddsBox: HTMLInputElement | undefined = $state();
  let notationBoxes: Partial<Record<KeyNotationDto, HTMLInputElement>> = $state({});
  async function setFeedAdds(enabled: boolean) {
    await onfeedadds(enabled);
    if (feedAddsBox) feedAddsBox.checked = settings.feedAddsToLibrary;
  }
  async function chooseKeyNotation(notation: KeyNotationDto) {
    await onkeynotation(notation);
    const box = notationBoxes[settings.keyNotation];
    if (box) box.checked = true;
  }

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

  const JSON_FILES: FileFilter[] = [{ name: 'JSON', extensions: ['json'] }];
  let backups = $state<BackupsDto | null>(null);
  let dataBusy = $state(false);

  $effect(() => {
    // Not notify() on failure: the backup list is only informative.
    desktop
      ?.backupInfo()
      .then((info) => (backups = info))
      .catch(() => {});
  });

  function today(): string {
    const d = new Date();
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  }

  function count(n: number, noun: string): string {
    return `${n} ${noun}${n === 1 ? '' : 's'}`;
  }

  async function exportData() {
    if (!desktop || dataBusy) return;
    try {
      const path = await desktop.pickSaveFile(`scdj-export-${today()}.json`, JSON_FILES);
      if (!path) return;
      dataBusy = true;
      const c = await desktop.exportLibrary(path);
      notify(
        'success',
        `Exported ${count(c.tracks, 'track')}, ${count(c.tags, 'tag')}, ${count(c.crates, 'crate')} and ${count(c.plays, 'play')}.`,
      );
    } catch (e) {
      notify('error', `Couldn't export: ${errorMessage(e)}`);
    } finally {
      dataBusy = false;
    }
  }

  function describeImport(s: DataImportSummary): string {
    const parts = [
      s.tracksCreated && count(s.tracksCreated, 'track') + ' added',
      s.tagsCreated && count(s.tagsCreated, 'tag') + ' added',
      s.cratesCreated && count(s.cratesCreated, 'crate') + ' added',
      s.crateTracksAdded &&
        `${s.crateTracksAdded} crate ${s.crateTracksAdded === 1 ? 'entry' : 'entries'} added`,
      s.playsAdded && count(s.playsAdded, 'play') + ' added',
    ].filter(Boolean);
    return parts.length ? parts.join(', ') : 'Nothing new';
  }

  /** The file chosen to import, waiting for the user to confirm. */
  let pendingImport = $state<string | null>(null);

  async function chooseImport() {
    if (!desktop || dataBusy) return;
    try {
      pendingImport = await desktop.pickOpenFile(JSON_FILES);
    } catch (e) {
      notify('error', `Couldn't open the file dialog: ${errorMessage(e)}`);
    }
  }

  async function importData() {
    const path = pendingImport;
    pendingImport = null;
    if (!desktop || !path || dataBusy) return;
    dataBusy = true;
    try {
      const summary = await desktop.importLibrary(path);
      const skipped = summary.skipped.length;
      // A warning (with "View log") when something couldn't be imported, else a success.
      notify(
        skipped ? 'warning' : 'success',
        `Imported: ${describeImport(summary)}.${skipped ? ` ${count(skipped, 'item')} skipped.` : ''}`,
      );
      await ondataimported?.();
    } catch (e) {
      notify('error', `Couldn't import: ${errorMessage(e)}`);
    } finally {
      dataBusy = false;
    }
  }

  let tagsSection: HTMLElement | undefined = $state();
  $effect(() => {
    if (section === 'tags') tagsSection?.scrollIntoView();
  });

  const groups = [...new Set(ACTIONS.map((a) => a.group))];
  /** The shortcut waiting for a key press. */
  let capturing = $state<ActionId | null>(null);
  /** A short note under the shortcuts (a refused key, or a shortcut that was taken over). */
  let shortcutNote = $state('');

  /** Shows the new shortcuts at once and saves them; a failed save (App shows why) goes back. */
  async function applyOverrides(next: Record<string, string>) {
    const previous = keybindings.overrides;
    setOverrides(next);
    try {
      await onkeybindings(next);
    } catch {
      setOverrides(previous);
    }
  }

  function assign(id: ActionId, binding: string) {
    const result = withBinding(keybindings.overrides, id, binding);
    shortcutNote = result.displaced ? `Removed from “${result.displaced.label}”.` : '';
    void applyOverrides(result.overrides);
  }

  function resetAllShortcuts() {
    shortcutNote = '';
    void applyOverrides({});
  }

  function onKeydown(e: KeyboardEvent) {
    if (capturing) {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.repeat) return;
      const binding = e.key === 'Escape' ? null : bindingFromEvent(e);
      if (e.key === 'Escape') {
        capturing = null;
        shortcutNote = '';
      } else if (tagSlotFromEvent(e) !== null) {
        shortcutNote = '1–9 are the tag keys';
      } else if (binding && isReserved(binding)) {
        shortcutNote = `${formatBinding(binding)} can't be used as a shortcut.`;
      } else if (binding) {
        assign(capturing, binding);
        capturing = null;
      } else if (!isModifierKey(e.key)) {
        shortcutNote = "This key can't be used.";
      }
      return;
    }
    if (e.key === 'Escape') {
      e.stopImmediatePropagation();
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
          bind:this={feedAddsBox}
          onchange={(e) => setFeedAdds(e.currentTarget.checked)}
        />
        Add new feed tracks to the library automatically
      </label>
    </section>

    <section>
      <h3>Keys</h3>
      <p class="hint">How musical keys are shown. They are stored as Camelot codes either way.</p>
      {#each [['camelot', 'Camelot (8A)'], ['musical', 'Musical (Am)']] as const as [notation, label] (notation)}
        <label class="check">
          <input
            type="radio"
            name="key-notation"
            bind:this={notationBoxes[notation]}
            checked={settings.keyNotation === notation}
            onchange={() => chooseKeyNotation(notation)}
          />
          {label}
        </label>
      {/each}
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

    {#if desktop}
      <section>
        <h3>Library data</h3>
        <p class="hint">
          Backups are made at startup and daily. The last 5 startup backups and one backup per day for the
          last 14 days are kept, plus one before each database upgrade.
          {#if backups?.backups.length}
            Latest: {new Date(backups.backups[0].createdAt).toLocaleString()}.
          {/if}
        </p>
        <div class="buttons">
          <button
            class="button"
            disabled={!backups}
            onclick={() => backups && reveal(backups.backups[0]?.path ?? backups.folder)}
          >
            Open backups folder
          </button>
        </div>
        <p class="hint" style="margin-top: 14px">
          Export your tags, crates, track fields, play history and likes to a JSON file, to keep or move to
          another machine. Importing merges into this library; nothing is deleted.
        </p>
        <div class="buttons">
          <button class="button" disabled={dataBusy} onclick={exportData}>Export to JSON…</button>
          <button class="button" disabled={dataBusy} onclick={chooseImport}>Import from JSON…</button>
        </div>
        {#if pendingImport}
          <div class="warning" role="note" style="margin-top: 10px">
            <div class="path"><span title={pendingImport}>{pendingImport}</span></div>
            <p style="margin: 8px 0 0">Merges into this library; nothing is deleted.</p>
            <div class="buttons">
              <button class="button" onclick={importData}>Import</button>
              <button class="button" onclick={() => (pendingImport = null)}>Cancel</button>
            </div>
          </div>
        {/if}
      </section>
    {/if}

    <section bind:this={tagsSection}>
      <h3>Tags</h3>
      <p class="hint">
        Your own tags for sorting tracks, in a tree: a tag can have tags under it. The number keys 1–9 toggle
        the tags under the active parent tag on the selected tracks.
      </p>
      <TagManager {backend} onchanged={ontagschanged} />
    </section>

    <section>
      <h3>Shortcuts</h3>
      <p class="hint">Click a shortcut, then press the new key. Escape cancels.</p>
      <p class="hint note" role="status">{shortcutNote}</p>
      {#each groups as group (group)}
        <h4>{group}</h4>
        {#each ACTIONS.filter((a) => a.group === group) as action (action.id)}
          {@const overridden = action.id in keybindings.overrides}
          <div class="shortcut">
            <span class="label"
              >{action.label}{#if capturing === action.id && shortcutNote}<span class="inline-note"
                  >{shortcutNote}</span
                >{/if}</span
            >
            <button
              class="key"
              class:capturing={capturing === action.id}
              onclick={() => {
                capturing = action.id;
                shortcutNote = '';
              }}
              onblur={() => {
                if (capturing === action.id) capturing = null;
              }}
            >
              {capturing === action.id ? 'Press a key…' : formatBinding(bindingFor(action.id))}
            </button>
            {#if overridden && /^[1-9]$/.test(bindingFor(action.id))}
              <span class="digit-warning" title="The number keys toggle tags; this shortcut never fires"
                >used by the tag keys</span
              >
            {/if}
            <button
              class="mini"
              title="Remove the shortcut"
              aria-label="Remove the shortcut"
              disabled={!bindingFor(action.id)}
              onclick={() => assign(action.id, '')}
            >
              ×
            </button>
            <button
              class="mini"
              title="Back to the default"
              disabled={!overridden}
              onclick={() => assign(action.id, action.default)}
            >
              Reset
            </button>
          </div>
        {/each}
        {#if group === 'Tagging'}
          <div class="shortcut">
            <span class="label">Toggle tag 1–9 under the active parent tag</span>
            <span class="key fixed" title="These keys can't be changed">1–9</span>
          </div>
        {/if}
      {/each}
      <div class="buttons">
        <button
          class="button"
          disabled={Object.keys(keybindings.overrides).length === 0}
          onclick={resetAllShortcuts}
        >
          Reset all shortcuts
        </button>
      </div>
    </section>
  </div>
</div>

<style>
  h4 {
    margin: 10px 0 4px;
    font-size: 11px;
    color: var(--text-dim);
  }
  .shortcut {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 0;
  }
  .shortcut .label {
    flex: 1;
    min-width: 0;
  }
  .key {
    min-width: 96px;
    padding: 3px 8px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    font-family: var(--mono);
    font-size: 12px;
    cursor: pointer;
  }
  .key.fixed {
    text-align: center;
    color: var(--text-dim);
    cursor: default;
  }
  .key:hover:not(.fixed),
  .key.capturing {
    border-color: var(--accent);
  }
  .key.capturing {
    outline: none;
  }
  .mini {
    padding: 3px 7px;
    border-radius: var(--radius);
    border: 1px solid transparent;
    background: none;
    color: var(--text-dim);
    font-size: 12px;
    cursor: pointer;
  }
  .mini:hover:not(:disabled) {
    color: var(--text);
    background: var(--bg-hover);
  }
  .mini:disabled {
    opacity: 0.3;
    cursor: default;
  }
  /* One reserved line, so a note appearing doesn't move the rows below. */
  .inline-note,
  .digit-warning {
    margin-left: 8px;
    font-size: 12px;
    color: var(--warn);
  }
  .digit-warning {
    margin-left: 0;
    white-space: nowrap;
  }
  .note {
    min-height: 1.4em;
    line-height: 1.4;
    margin-bottom: 4px;
    color: var(--warn);
  }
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
