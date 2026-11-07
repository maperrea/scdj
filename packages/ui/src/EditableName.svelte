<script lang="ts">
  // A name that is edited in place: Enter or leaving the field saves it, Escape puts the old one back.
  import { tick } from 'svelte';
  interface Props {
    value: string;
    label: string;
    /** Saves the name; `false` (refused) puts the old one back. */
    onsave: (name: string) => Promise<boolean>;
    /** Focus the field and select its text when it appears (a name that was just made). */
    autofocus?: boolean;
    /** Editing ended (saved, refused, or left as it was). */
    ondone?: () => void;
  }

  let { value, label, onsave, autofocus = false, ondone }: Props = $props();
  let draft = $state('');
  let input: HTMLInputElement | undefined = $state();
  $effect(() => {
    if (autofocus && input) {
      const field = input;
      // After the draft reached the field (setting it again would drop the selection).
      void tick().then(() => {
        field.focus();
        field.select();
      });
    }
  });
  $effect(() => {
    draft = value;
  });

  async function commit() {
    const name = draft.trim();
    if (name && name !== value) {
      if (!(await onsave(name))) draft = value;
    } else draft = value;
    ondone?.();
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      (e.currentTarget as HTMLInputElement).blur();
    } else if (e.key === 'Escape') {
      e.stopPropagation();
      draft = value;
      (e.currentTarget as HTMLInputElement).blur();
    }
  }
</script>

<input
  class="name"
  aria-label={label}
  maxlength="64"
  spellcheck="false"
  bind:this={input}
  bind:value={draft}
  onblur={commit}
  {onkeydown}
/>

<style>
  .name {
    flex: 1;
    min-width: 0;
    padding: 3px 6px;
    border: 1px solid transparent;
    border-radius: var(--radius);
    background: none;
    outline: none;
    text-overflow: ellipsis;
  }
  .name:hover {
    border-color: var(--border);
  }
  .name:focus {
    border-color: var(--accent);
    background: var(--bg-elev-2);
  }
</style>
