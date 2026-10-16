<script lang="ts">
  // A text field that replaces a table cell while it is edited. Enter or leaving the field
  // saves, Escape cancels, Tab / Shift+Tab save and move to the next / previous cell.
  import { onMount } from 'svelte';

  interface Props {
    value: string;
    label: string;
    /** Called with the text when it is saved (also when unchanged: the caller compares). */
    oncommit: (text: string) => void;
    /** Called once the editor is done, however it ended. */
    onclose: () => void;
    /** Tab (`1`) or Shift+Tab (`-1`), after the text was saved and the editor closed. */
    onmove?: (delta: 1 | -1) => void;
    /** The click that opened the editor turned into a double click: closed without saving. */
    ondoubleclick?: () => void;
    maxlength?: number;
    placeholder?: string;
  }

  let {
    value,
    label,
    oncommit,
    onclose,
    onmove,
    ondoubleclick,
    maxlength = 2000,
    placeholder,
  }: Props = $props();
  // The text starts as the value the editor opened with.
  // svelte-ignore state_referenced_locally
  let text = $state(value);
  let input: HTMLInputElement | undefined = $state();
  let done = false;

  onMount(() => {
    input?.focus();
    input?.select();
  });

  function finish(save: boolean) {
    if (done) return;
    done = true;
    if (save) oncommit(text);
    onclose();
  }

  // The editor opens on the first click of a cell; a second click right after it (a double
  // click, which plays the track) lands here and closes the editor instead of placing the caret.
  function onmousedown(e: MouseEvent) {
    if (e.detail < 2 || !ondoubleclick) return;
    e.preventDefault();
    e.stopPropagation();
    finish(false);
    ondoubleclick();
  }

  function onkeydown(e: KeyboardEvent) {
    // Keys typed here are not shortcuts of the app (and Escape must not clear the search box too).
    e.stopPropagation();
    if (e.key === 'Enter') {
      e.preventDefault();
      finish(true);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      finish(false);
    } else if (e.key === 'Tab' && onmove) {
      e.preventDefault();
      finish(true);
      onmove(e.shiftKey ? -1 : 1);
    }
  }
</script>

<input
  bind:this={input}
  class="cell-edit"
  aria-label={label}
  {maxlength}
  {placeholder}
  spellcheck="false"
  bind:value={text}
  {onkeydown}
  {onmousedown}
  onblur={() => finish(true)}
  onclick={(e) => e.stopPropagation()}
  ondblclick={(e) => e.stopPropagation()}
/>

<style>
  .cell-edit {
    width: 100%;
    min-width: 0;
    height: 22px;
    padding: 0 5px;
    border: 1px solid var(--accent);
    border-radius: 4px;
    background: var(--bg-elev-2);
    outline: none;
    user-select: text;
  }
</style>
