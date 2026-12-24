<script lang="ts">
  // A round swatch; clicking it opens a small palette (eight colours and "None").
  import Popover from './Popover.svelte';
  import { COLOR_CHOICES } from './trackColumns';

  interface Props {
    value: string | null;
    /** `null` clears the colour. */
    onset: (color: string | null) => void;
  }

  let { value, onset }: Props = $props();
  let open = $state(false);
  let button: HTMLButtonElement | undefined = $state();

  function pick(color: string | null) {
    open = false;
    if (color !== value) onset(color);
  }
</script>

<button
  bind:this={button}
  class="swatch"
  class:empty={!value}
  style:--swatch={value ?? 'transparent'}
  title={value ? `Colour ${value}` : 'Set a colour'}
  aria-label="Colour"
  aria-haspopup="true"
  aria-expanded={open}
  onclick={(e) => {
    e.stopPropagation();
    open = !open;
  }}
  ondblclick={(e) => e.stopPropagation()}
></button>

{#if open && button}
  <Popover
    label="Colour"
    role="menu"
    anchor={button}
    outdent={8}
    toggle={button}
    width={132}
    style="padding: 8px"
    onclose={() => (open = false)}
  >
    <div class="colors">
      {#each COLOR_CHOICES as choice (choice.value)}
        <button
          class="swatch big"
          class:current={choice.value === value}
          style:--swatch={choice.value}
          title={choice.name}
          aria-label={choice.name}
          role="menuitem"
          onclick={() => pick(choice.value)}
        ></button>
      {/each}
    </div>
    <button class="btn soft none" role="menuitem" disabled={!value} onclick={() => pick(null)}>None</button>
  </Popover>
{/if}

<style>
  .swatch {
    width: 14px;
    height: 14px;
    padding: 0;
    border-radius: 50%;
    background: var(--swatch);
    border: 1px solid color-mix(in srgb, var(--swatch) 60%, var(--text-faint));
    cursor: pointer;
  }
  .swatch.empty {
    border: 1px dashed var(--text-faint);
    opacity: 0.5;
  }
  .swatch.empty:hover {
    opacity: 1;
  }
  .colors {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
    justify-items: center;
  }
  .swatch.big {
    width: 22px;
    height: 22px;
  }
  .swatch.big.current {
    box-shadow:
      0 0 0 2px var(--bg-elev),
      0 0 0 3px var(--text);
  }
  .none {
    margin-top: 8px;
    padding: 4px 0;
  }
  .none:disabled {
    opacity: 0.45;
  }
</style>
