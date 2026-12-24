<script lang="ts">
  // The frame of a modal dialog: a backdrop and a box that holds the focus and gives it back when it closes.
  // Escape or a press on the backdrop closes the topmost one.
  import { onMount, type Snippet } from 'svelte';
  import { openModal } from './modal.svelte';

  interface Props {
    /** Names the dialog for screen readers. */
    label: string;
    width: number;
    zIndex: number;
    /** Extra style of the box. */
    style?: string;
    /** What gets the focus at first (the box itself without it). */
    initialFocus?: HTMLElement;
    onclose: () => void;
    /** Sees every key first; a key it prevents the default of is not handled here. */
    onkeydown?: (e: KeyboardEvent) => void;
    children: Snippet;
  }

  let { label, width, zIndex, style = '', initialFocus, onclose, onkeydown, children }: Props = $props();

  let box: HTMLDivElement | undefined = $state();
  let isTop = () => false;
  /** The press started on the backdrop (not a text selection that ends there). */
  let pressed = false;

  onMount(() => {
    const before = document.activeElement;
    // The focus comes back without a ring where there was none.
    const focusVisible = before?.matches(':focus-visible');
    const entry = openModal();
    isTop = entry.isTop;
    (initialFocus ?? box)?.focus();
    return () => {
      entry.close();
      if (before instanceof HTMLElement) before.focus({ focusVisible } as FocusOptions);
    };
  });

  function onWindowKeydown(e: KeyboardEvent) {
    if (!isTop()) return;
    onkeydown?.(e);
    if (e.defaultPrevented) return;
    if (e.key === 'Escape') {
      // The dialog below becomes the topmost one: it must not see this key.
      e.stopImmediatePropagation();
      onclose();
    } else if (e.key === 'Tab' || e.code === 'Tab') {
      // WebKitGTK can report Shift+Tab with another `key`, so the physical key counts too.
      cycleFocus(e);
    }
  }

  /** Tab goes round inside the dialog. */
  function cycleFocus(e: KeyboardEvent) {
    const fields = [
      ...(box?.querySelectorAll<HTMLElement>(
        ':is(button, input, select, a[href]):not(:disabled, [tabindex="-1"])',
      ) ?? []),
    ];
    const first = fields[0];
    const last = fields[fields.length - 1];
    const at = document.activeElement;
    const inside = fields.includes(at as HTMLElement);
    if (inside && at !== (e.shiftKey ? first : last)) return;
    e.preventDefault();
    (e.shiftKey ? last : first)?.focus();
  }

  // Focus that lands outside the dialog somehow comes back in.
  function onFocusin(e: FocusEvent) {
    if (box && isTop() && e.target instanceof Node && !box.contains(e.target)) (initialFocus ?? box).focus();
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />
<svelte:document onfocusin={onFocusin} />

<div
  class="backdrop"
  role="presentation"
  style:z-index={zIndex}
  onpointerdown={(e) => (pressed = e.target === e.currentTarget)}
  onclick={(e) => {
    if (pressed && e.target === e.currentTarget) onclose();
  }}
>
  <div
    class="dialog"
    role="dialog"
    aria-modal="true"
    aria-label={label}
    tabindex="-1"
    bind:this={box}
    style="width: min({width}px, calc(100vw - 48px)); {style}"
  >
    {@render children()}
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
  }
  .dialog {
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: 10px;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
    outline: none;
  }
</style>
