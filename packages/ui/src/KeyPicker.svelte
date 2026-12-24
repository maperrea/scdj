<script lang="ts">
  // Sets a track's key: a popover under (or over) the element it belongs to, with a text
  // field (`8A`, `Am`, `C#m`; Enter saves) and the grid of all 24 keys (a click saves).
  // Escape cancels, a click outside saves what was typed, Tab / Shift+Tab save and move to
  // the next / previous cell like `CellEditor` does.
  import { onMount } from 'svelte';
  import KeyGrid from './KeyGrid.svelte';
  import Popover from './Popover.svelte';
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
    /** The anchor's own click opens and closes the picker. */
    anchorToggles?: boolean;
  }

  let { value, anchor, oncommit, onclose, onmove, anchorToggles = false }: Props = $props();

  // The text starts as the key in the notation shown.
  // svelte-ignore state_referenced_locally
  const initialText = value ? formatKey(value, keyDisplay.notation) : '';
  let text = $state(initialText);
  let input: HTMLInputElement | undefined = $state();
  let done = false;

  onMount(() => {
    // Focusing must not scroll the list (which closes the picker).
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
    // Keys typed here are not shortcuts of the app.
    e.stopPropagation();
    if (e.key === 'Enter' && e.target === input) {
      e.preventDefault();
      finish(typed());
    } else if (e.key === 'Tab' && onmove) {
      e.preventDefault();
      finish(typed());
      onmove(e.shiftKey ? -1 : 1);
    }
  }
</script>

<Popover
  label="Key"
  {anchor}
  width={372}
  gap={2}
  toggle={anchorToggles ? anchor : undefined}
  style="padding: 10px; gap: 8px"
  onclose={(how) => finish(how === 'outside' ? typed() : null)}
  {onkeydown}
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
    <button class="btn soft clear" disabled={!value} onclick={() => finish('')}>Clear</button>
  </div>
</Popover>

<style>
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
  }
</style>
