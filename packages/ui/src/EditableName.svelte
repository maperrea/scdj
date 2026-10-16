<script lang="ts">
  // A name that is edited in place: Enter or leaving the field saves it, Escape puts the old one back.
  interface Props {
    value: string;
    label: string;
    /** Saves the name; `false` (refused) puts the old one back. */
    onsave: (name: string) => Promise<boolean>;
  }

  let { value, label, onsave }: Props = $props();
  let draft = $state('');
  $effect(() => {
    draft = value;
  });

  async function commit() {
    const name = draft.trim();
    if (name && name !== value) {
      if (!(await onsave(name))) draft = value;
    } else draft = value;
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
  }
  .name:hover {
    border-color: var(--border);
  }
  .name:focus {
    border-color: var(--accent);
    background: var(--bg-elev-2);
  }
</style>
