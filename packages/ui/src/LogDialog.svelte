<script lang="ts">
  // The Log view: recent warnings and errors of the app, newest first, updated live.
  import { onMount } from 'svelte';
  import { errorMessage, type ScdjBackend } from '@scdj/backend';
  import type { LogEntry } from '@scdj/types';
  import Icon from './Icon.svelte';
  import { notify } from './toasts.svelte';

  interface Props {
    backend: ScdjBackend;
    onclose: () => void;
  }

  let { backend, onclose }: Props = $props();

  /** As many as the backend keeps. */
  const MAX_ENTRIES = 500;

  /** Oldest first, as the backend keeps them. */
  let entries = $state<LogEntry[]>([]);
  let newestFirst = $derived([...entries].reverse());

  /** Adds entries, skipping those already listed (the live feed and the first load overlap). */
  function add(more: LogEntry[]) {
    const seen = new Set(entries.map((e) => e.id));
    const fresh = more.filter((e) => !seen.has(e.id));
    if (fresh.length) entries = [...entries, ...fresh].sort((a, b) => a.id - b.id).slice(-MAX_ENTRIES);
  }

  onMount(() => {
    const subscription = backend.onLogEntry((entry) => add([entry]));
    backend
      .recentLog()
      .then(add)
      // Not notify(): an error toast would be logged again, here. The list just stays empty.
      .catch(() => {});
    return () => void subscription.then((unsubscribe) => unsubscribe());
  });

  function time(ms: number): string {
    const d = new Date(ms);
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  }

  async function copyAll() {
    const text = newestFirst
      .map((e) => `${time(e.timeMs)} ${e.level.toUpperCase()} ${e.target}: ${e.message}`)
      .join('\n');
    try {
      await navigator.clipboard.writeText(text);
      notify('success', 'Copied the log.');
    } catch (e) {
      notify('error', `Couldn't copy the log: ${errorMessage(e)}`);
    }
  }

  async function clear() {
    try {
      await backend.clearLog();
      entries = [];
    } catch (e) {
      notify('error', `Couldn't clear the log: ${errorMessage(e)}`);
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopImmediatePropagation();
      onclose();
    }
  }
</script>

<!-- Capturing, so Escape closes only this dialog even with Settings open beneath it. -->
<svelte:window onkeydowncapture={onKeydown} />

<div class="backdrop" role="presentation" onclick={onclose}>
  <div
    class="dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="log-title"
    tabindex="-1"
    onclick={(e) => e.stopPropagation()}
    onkeydown={() => {}}
  >
    <header>
      <h2 id="log-title">Log</h2>
      <button class="text" disabled={entries.length === 0} onclick={copyAll}>Copy all</button>
      <button class="text" disabled={entries.length === 0} onclick={clear}>Clear</button>
      <button class="close" aria-label="Close" title="Close (Esc)" onclick={onclose}>
        <Icon name="x" size={16} />
      </button>
    </header>

    {#if newestFirst.length === 0}
      <p class="empty">
        No warnings or errors. Problems (a failed backup, tracks an import couldn't match) show up here.
      </p>
    {:else}
      <ul>
        {#each newestFirst as entry (entry.id)}
          <li class={entry.level}>
            <span class="time">{time(entry.timeMs)}</span>
            <span class="badge">{entry.level === 'error' ? 'error' : 'warning'}</span>
            <span class="target">{entry.target}</span>
            <span class="message">{entry.message}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 30; /* above the settings dialog (20) */
  }
  .dialog {
    width: min(760px, calc(100vw - 48px));
    height: min(560px, calc(100vh - 48px));
    display: flex;
    flex-direction: column;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: 10px;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
    outline: none;
  }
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
  .text {
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    padding: 4px 8px;
    border-radius: 4px;
  }
  .text:hover:not(:disabled) {
    color: var(--text);
    background: var(--bg-hover);
  }
  .text:disabled {
    opacity: 0.4;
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
  .empty {
    margin: 0;
    padding: 24px 22px;
    color: var(--text-dim);
    line-height: 1.5;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 6px 0;
    overflow-y: auto;
    flex: 1;
    min-height: 0;
  }
  li {
    display: grid;
    grid-template-columns: auto auto auto 1fr;
    align-items: baseline;
    gap: 4px 10px;
    padding: 6px 22px;
    font-size: 12px;
    border-left: 3px solid transparent;
  }
  li:hover {
    background: var(--bg-hover);
  }
  li.error {
    border-left-color: var(--danger);
  }
  li.warning {
    border-left-color: var(--warn);
  }
  .time {
    color: var(--text-faint);
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
  }
  .badge {
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    padding: 1px 6px;
    border-radius: 3px;
  }
  .error .badge {
    color: var(--danger);
    background: rgba(255, 95, 95, 0.14);
  }
  .warning .badge {
    color: var(--warn);
    background: rgba(232, 177, 62, 0.14);
  }
  .target {
    color: var(--text-dim);
    font-family: var(--mono);
  }
  .message {
    min-width: 0;
    line-height: 1.4;
    word-break: break-word;
    white-space: pre-wrap;
    user-select: text;
  }
  @media (max-width: 640px) {
    li {
      grid-template-columns: auto auto 1fr;
    }
    .message {
      grid-column: 1 / -1;
    }
  }
</style>
