<script lang="ts">
  // A small modal that asks to confirm an action. Cancel has the focus at first: a stray Space or
  // Enter must not start the action. Enter confirms once the focus is on neither button.
  import type { Snippet } from 'svelte';
  import Modal from './Modal.svelte';

  interface Props {
    title: string;
    confirmLabel: string;
    onconfirm: () => void;
    oncancel: () => void;
    children?: Snippet;
  }

  let { title, confirmLabel, onconfirm, oncancel, children }: Props = $props();

  let cancelButton: HTMLButtonElement | undefined = $state();

  function onkeydown(e: KeyboardEvent) {
    const press = e.key === 'Enter' || e.key === ' ';
    if (press && e.repeat) e.preventDefault();
    else if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement)) {
      e.preventDefault();
      onconfirm();
    } else if (e.ctrlKey || e.metaKey || e.altKey) {
      // No browser shortcuts (e.g. Ctrl+A selecting the page) behind the dialog.
      e.preventDefault();
    }
  }
</script>

<Modal
  label={title}
  width={440}
  zIndex={30}
  style="padding: 18px 22px"
  initialFocus={cancelButton}
  onclose={oncancel}
  {onkeydown}
>
  <h2>{title}</h2>
  <div class="body">{@render children?.()}</div>
  <footer>
    <button class="btn" bind:this={cancelButton} onclick={oncancel}>Cancel</button>
    <button class="btn primary" onclick={onconfirm}>{confirmLabel}</button>
  </footer>
</Modal>

<style>
  h2 {
    font-size: 17px;
    margin: 0 0 12px;
  }
  /* Folder paths have nowhere to break. */
  h2,
  .body {
    overflow-wrap: anywhere;
  }
  .body {
    color: var(--text-dim);
    line-height: 1.5;
  }
  .body :global(p) {
    margin: 0 0 8px;
  }
  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
  }
  .primary {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
</style>
