<script lang="ts">
  import Icon from './Icon.svelte';
  import { dismiss, toasts } from './toasts.svelte';
</script>

<div class="toasts" aria-live="polite">
  {#each toasts.items as toast (toast.id)}
    <div class="toast {toast.kind}">
      <div class="message">{toast.message}</div>
      {#each toast.actions as action (action.label)}
        <button
          class="action"
          onclick={() => {
            action.run();
            dismiss(toast.id);
          }}>{action.label}</button
        >
      {/each}
      <button class="close" aria-label="Dismiss" onclick={() => dismiss(toast.id)}>
        <Icon name="x" size={14} />
      </button>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    right: 16px;
    bottom: 92px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    z-index: 100;
    max-width: 420px;
  }
  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 10px 10px 14px;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-left: 3px solid var(--text-dim);
    border-radius: var(--radius);
    box-shadow: 0 6px 24px rgba(0, 0, 0, 0.4);
    user-select: text;
  }
  .toast.success {
    border-left-color: var(--ok);
  }
  .toast.warning {
    border-left-color: var(--warn);
  }
  .toast.error {
    border-left-color: var(--danger);
  }
  .message {
    flex: 1;
    line-height: 1.4;
    word-break: break-word;
  }
  .action {
    background: var(--accent-soft);
    color: var(--accent);
    border: none;
    border-radius: 4px;
    padding: 4px 8px;
    cursor: pointer;
    white-space: nowrap;
  }
  .close {
    background: none;
    border: none;
    color: var(--text-faint);
    cursor: pointer;
    display: flex;
    padding: 2px;
  }
  .close:hover {
    color: var(--text);
  }
</style>
