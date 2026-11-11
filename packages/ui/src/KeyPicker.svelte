<script lang="ts">
  // Sets a track's key: a popover under (or over) the element it belongs to, with a text
  // field (`8A`, `Am`, `C#m`; Enter saves) and the grid of all 24 keys (a click saves).
  // Escape cancels, a click outside saves what was typed, Tab / Shift+Tab save and move to
  // the next / previous cell like `CellEditor` does.
  import { onMount } from 'svelte';
  import KeyGrid from './KeyGrid.svelte';
  import { keyDisplay } from './keyDisplay.svelte';
  import { formatKey } from './trackColumns';

  interface Props {
    /** The key now (a Camelot code, or `''`). */
    value: string;
    /** What the popover opens next to. */
    anchor: HTMLElement;
    /** Called with the text or code to save (`''` clears the key); the caller compares and parses. */
    oncommit: (text: string) => void;
    /** Called once the picker is done, however it ended. */
    onclose: () => void;
    /** Tab (`1`) or Shift+Tab (`-1`), after the key was saved and the picker closed. */
    onmove?: (delta: 1 | -1) => void;
    /** A press on the anchor is not "outside" (its own click toggles the picker). */
    keepOnAnchor?: boolean;
  }

  let { value, anchor, oncommit, onclose, onmove, keepOnAnchor = false }: Props = $props();

  const WIDTH = 372;
  const MARGIN = 4;
  // The text starts as the key in the notation shown.
  // svelte-ignore state_referenced_locally
  const initialText = value ? formatKey(value, keyDisplay.notation) : '';
  let text = $state(initialText);
  let popover: HTMLDivElement | undefined = $state();
  let input: HTMLInputElement | undefined = $state();
  let pos = $state({ left: -9999, top: -9999 });
  let done = false;

  /** Under the anchor, or over it when there is no room below; kept inside the window. */
  function place() {
    if (!popover) return;
    const rect = anchor.getBoundingClientRect();
    const { offsetHeight: height } = popover;
    const below = rect.bottom + 2;
    const top =
      below + height + MARGIN <= window.innerHeight ? below : Math.max(MARGIN, rect.top - height - 2);
    const left = Math.max(MARGIN, Math.min(rect.left, window.innerWidth - WIDTH - MARGIN));
    pos = { left, top };
  }

  onMount(() => {
    place();
    // Still off-screen until the position applies: focusing must not scroll (which closes it).
    input?.focus({ preventScroll: true });
    input?.select();
  });

  function finish(save: string | null) {
    if (done) return;
    done = true;
    if (save !== null) oncommit(save);
    onclose();
  }

  /** Typed text that wasn't changed counts as the key it came from. */
  const typed = () => (text.trim() === initialText ? value : text);

  function onkeydown(e: KeyboardEvent) {
    // Keys typed here are not shortcuts of the app (and Escape must not clear the search box too).
    e.stopPropagation();
    if (e.key === 'Enter' && e.target === input) {
      e.preventDefault();
      finish(typed());
    } else if (e.key === 'Escape') {
      e.preventDefault();
      finish(null);
    } else if (e.key === 'Tab' && onmove) {
      e.preventDefault();
      finish(typed());
      onmove(e.shiftKey ? -1 : 1);
    }
  }

  function onWindowPointerDown(e: PointerEvent) {
    const target = e.target as Node;
    if (popover?.contains(target) || (keepOnAnchor && anchor.contains(target))) return;
    finish(typed());
  }
</script>

<!-- Scrolling the list moves the anchor away from the popover. -->
<svelte:window onpointerdown={onWindowPointerDown} onresize={place} onscrollcapture={() => finish(null)} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="popover"
  role="dialog"
  tabindex="-1"
  aria-label="Key"
  bind:this={popover}
  style:left="{pos.left}px"
  style:top="{pos.top}px"
  {onkeydown}
  onpointerdown={(e) => e.stopPropagation()}
  oncontextmenu={(e) => {
    e.preventDefault();
    e.stopPropagation();
  }}
  onclick={(e) => e.stopPropagation()}
  ondblclick={(e) => e.stopPropagation()}
>
  <input
    bind:this={input}
    aria-label="Key"
    maxlength={16}
    placeholder="8A or Am"
    spellcheck="false"
    bind:value={text}
  />
  <KeyGrid selected={new Set(value ? [value] : [])} onpick={(key) => finish(key)} />
  <div class="foot">
    <button class="clear" disabled={!value} onclick={() => finish('')}>Clear</button>
  </div>
</div>

<style>
  .popover {
    position: fixed;
    z-index: 50;
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 372px;
    padding: 10px;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    /* The table header's uppercase style must not reach in. */
    text-transform: none;
    letter-spacing: normal;
    font-size: 13px;
    color: var(--text);
    cursor: default;
  }
  input {
    min-width: 0;
    padding: 5px 6px;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    color: var(--text);
    font: inherit;
    user-select: text;
  }
  input:focus {
    outline: none;
    border-color: var(--accent);
  }
  .foot {
    display: flex;
    justify-content: flex-end;
  }
  .clear {
    padding: 4px 12px;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    color: var(--text);
    font: inherit;
    cursor: pointer;
  }
  .clear:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .clear:disabled {
    opacity: 0.4;
    cursor: default;
  }
</style>
