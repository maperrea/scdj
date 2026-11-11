<script lang="ts">
  // The jobs drawer: imports, syncs, downloads and exports, running and recently finished.
  import type { JobInfo, JobKind } from '@scdj/types';
  import Icon from './Icon.svelte';
  import { isActive } from './jobs.svelte';

  interface Props {
    /** Oldest first (shown newest first). */
    items: JobInfo[];
    oncancel: (id: number) => void;
    onclear: () => void;
    onclose: () => void;
  }

  let { items, oncancel, onclear, onclose }: Props = $props();

  let newestFirst = $derived([...items].reverse());
  let hasFinished = $derived(items.some((j) => !isActive(j)));

  const icons: Record<JobKind, 'disc' | 'refresh' | 'download' | 'image' | 'folder'> = {
    import: 'disc',
    sync: 'refresh',
    download: 'download',
    artwork: 'image',
    export: 'folder',
  };

  function percent(job: JobInfo): number | null {
    return job.total ? Math.min(100, Math.floor(((job.done ?? 0) / job.total) * 100)) : null;
  }

  function describe(job: JobInfo): string {
    switch (job.status) {
      case 'queued':
        return job.kind === 'import' || job.kind === 'sync'
          ? 'Waiting for the running import or sync…'
          : 'Waiting…';
      case 'running': {
        const step = job.step ?? (job.kind === 'download' ? 'Downloading…' : 'Starting…');
        const p = percent(job);
        return p === null || job.step ? step : `${step} ${p}%`;
      }
      case 'done':
        return job.outcome ?? 'Done';
      case 'failed':
        return job.error ?? 'Failed';
      case 'cancelled':
        return 'Cancelled';
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') onclose();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<aside class="drawer" aria-label="Jobs">
  <header>
    <h2>Jobs</h2>
    <button class="text" disabled={!hasFinished} onclick={onclear}>Clear finished</button>
    <button class="icon" aria-label="Close" title="Close (Esc)" onclick={onclose}>
      <Icon name="x" size={15} />
    </button>
  </header>

  {#if newestFirst.length === 0}
    <p class="empty">Nothing running. Imports, syncs, and downloads show up here.</p>
  {:else}
    <ul>
      {#each newestFirst as job (job.id)}
        {@const p = percent(job)}
        <li class={job.status}>
          <span class="kind"><Icon name={icons[job.kind]} size={15} /></span>
          <div class="body">
            <div class="title" title={job.title}>{job.title}</div>
            <div class="status" title={describe(job)}>{describe(job)}</div>
            {#if job.status === 'running'}
              <div class="bar" class:indeterminate={p === null}>
                <div class="fill" style:width={p === null ? undefined : `${p}%`}></div>
              </div>
            {/if}
          </div>
          {#if isActive(job)}
            <button class="icon" aria-label="Cancel" title="Cancel" onclick={() => oncancel(job.id)}>
              <Icon name="x" size={14} />
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</aside>

<style>
  .drawer {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 76px;
    width: 360px;
    display: flex;
    flex-direction: column;
    background: var(--bg-elev);
    border-left: 1px solid var(--border);
    box-shadow: -8px 0 32px rgba(0, 0, 0, 0.35);
    z-index: 5;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 14px 12px 12px 18px;
    border-bottom: 1px solid var(--border);
  }
  h2 {
    flex: 1;
    margin: 0;
    font-size: 15px;
  }
  .text {
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    padding: 4px 6px;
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
  .icon {
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    display: flex;
    padding: 5px;
    border-radius: var(--radius);
  }
  .icon:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .empty {
    margin: 0;
    padding: 24px 18px;
    color: var(--text-dim);
    line-height: 1.5;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 6px 0;
    overflow-y: auto;
    flex: 1;
  }
  li {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 12px 10px 18px;
  }
  li:hover {
    background: var(--bg-hover);
  }
  .kind {
    display: flex;
    padding-top: 1px;
    color: var(--text-faint);
  }
  .running .kind {
    color: var(--accent);
  }
  .body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .title {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .status {
    color: var(--text-dim);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    user-select: text;
  }
  .failed .status {
    color: var(--danger);
    white-space: normal;
    word-break: break-word;
  }
  .done .status {
    color: var(--ok);
  }
  .queued .status,
  .cancelled .status {
    color: var(--text-faint);
  }
  .bar {
    margin-top: 4px;
    height: 3px;
    border-radius: 2px;
    background: var(--bg-elev-2);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s linear;
  }
  .indeterminate .fill {
    width: 30%;
    animation: slide 1.2s ease-in-out infinite;
  }
  @keyframes slide {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(340%);
    }
  }
</style>
