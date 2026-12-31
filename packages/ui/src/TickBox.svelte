<script lang="ts">
  // A checkbox that always shows the state it is given. (The browser flips it on a click by itself, and
  // Svelte only sets it again when the state changed.)
  import { tick } from 'svelte';

  interface Props {
    ticked: 'all' | 'some' | 'none';
    disabled?: boolean;
    ontoggle: () => void;
  }

  let { ticked, disabled = false, ontoggle }: Props = $props();

  let checked = $derived(ticked === 'all');
  let indeterminate = $derived(ticked === 'some');

  async function onchange(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget;
    ontoggle();
    await tick();
    input.checked = checked;
    input.indeterminate = indeterminate;
  }
</script>

<input type="checkbox" {checked} {indeterminate} {disabled} {onchange} />

<style>
  input {
    flex: none;
    margin: 0;
    accent-color: var(--accent);
  }
</style>
