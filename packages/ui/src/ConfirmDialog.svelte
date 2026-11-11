<script lang="ts">
  // A small modal that asks to confirm an action. Cancel has the focus at first; Enter confirms (or presses the
  // focused button), Escape cancels; every other key is kept from the app behind it.
  import { onMount, type Snippet } from 'svelte';
  import { trackModal } from './modal.svelte';

  interface Props {
    title: string;
    confirmLabel: string;
    cancelLabel?: string;
    onconfirm: () => void;
    oncancel: () => void;
    children?: Snippet;
  }

  let { title, confirmLabel, cancelLabel = 'Cancel', onconfirm, oncancel, children }: Props = $props();

  let dialog: HTMLElement | undefined = $state();
  let confirmButton: HTMLButtonElement | undefined = $state();
  let cancelButton: HTMLButtonElement | undefined = $state();

  onMount(() => {
    const before = document.activeElement;
    // Cancel has the focus: a stray Space or Enter must not start the action.
    cancelButton?.focus();
    return () => {
      if (before instanceof HTMLElement) before.focus();
    };
  });
  // The shortcuts behind the dialog stand still while it is open.
  onMount(trackModal);

  function onKeydown(e: KeyboardEvent) {
    // Nothing reaches the app behind the dialog; Enter and Space are handled here too (the
    // focused button is clicked), so a held key can't repeat them.
    e.stopImmediatePropagation();
    const button = e.target instanceof HTMLButtonElement ? e.target : null;
    if (e.key === 'Escape') {
      e.preventDefault();
      oncancel();
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (e.repeat) return;
      if (button) button.click();
      else if (e.key === 'Enter') onconfirm();
    } else if (e.key === 'Tab' || e.code === 'Tab' || e.key === 'ISO_Left_Tab') {
      // Focus cycles between the two buttons, in both directions. WebKitGTK can report
      // Shift+Tab with another `key`, so the physical key counts too.
      e.preventDefault();
      const order = [cancelButton, confirmButton];
      const at = order.findIndex((b) => b === document.activeElement);
      const step = e.shiftKey ? -1 : 1;
      const next = at < 0 ? (e.shiftKey ? order.length - 1 : 0) : (at + step + order.length) % order.length;
      order[next]?.focus();
    } else if (e.ctrlKey || e.metaKey || e.altKey) {
      // No browser shortcuts (e.g. Ctrl+A selecting the page) behind the dialog either.
      e.preventDefault();
    }
  }

  // A button's click on Space would come with the key's release: handled on the press.
  function onKeyup(e: KeyboardEvent) {
    if (e.key !== ' ') return;
    e.stopImmediatePropagation();
    e.preventDefault();
  }

  // Focus that lands outside the dialog somehow comes back in.
  function onFocusin(e: FocusEvent) {
    if (dialog && e.target instanceof Node && !dialog.contains(e.target)) cancelButton?.focus();
  }
</script>

<!-- Capturing, so Escape closes only this dialog even with another one beneath it, and no
     key gets to the shortcuts. -->
<svelte:window onkeydowncapture={onKeydown} onkeyupcapture={onKeyup} />
<svelte:document onfocusin={onFocusin} />

<div class="backdrop" role="presentation" onclick={oncancel}>
  <div
    class="dialog"
    bind:this={dialog}
    role="dialog"
    aria-modal="true"
    aria-labelledby="confirm-title"
    tabindex="-1"
    onclick={(e) => e.stopPropagation()}
    onkeydown={() => {}}
  >
    <h2 id="confirm-title">{title}</h2>
    <div class="body">{@render children?.()}</div>
    <footer>
      <button class="button" bind:this={cancelButton} onclick={oncancel}>{cancelLabel}</button>
      <button class="button primary" bind:this={confirmButton} onclick={onconfirm}>{confirmLabel}</button>
    </footer>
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
    z-index: 30;
  }
  .dialog {
    width: min(440px, calc(100vw - 48px));
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: 10px;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
    outline: none;
    padding: 18px 22px;
  }
  h2 {
    font-size: 17px;
    margin: 0 0 12px;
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
  .button {
    padding: 7px 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    cursor: pointer;
  }
  .button:hover {
    border-color: var(--accent);
  }
  .button.primary {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
</style>
