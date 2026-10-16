<script lang="ts">
  // A round swatch; clicking it opens a small palette (eight colours and "None").
  import { COLOR_CHOICES } from './trackColumns';

  interface Props {
    value: string | null;
    /** `null` clears the colour. */
    onset: (color: string | null) => void;
  }

  let { value, onset }: Props = $props();
  let open = $state(false);
  let button: HTMLButtonElement | undefined = $state();
  let popover: HTMLDivElement | undefined = $state();
  let position = $state({ left: 0, top: 0 });

  const WIDTH = 132;
  const HEIGHT = 112;

  function toggle(e: MouseEvent) {
    e.stopPropagation();
    if (open || !button) {
      open = false;
      return;
    }
    const rect = button.getBoundingClientRect();
    // Below the swatch, or above it near the bottom of the window.
    const top = rect.bottom + HEIGHT > window.innerHeight ? rect.top - HEIGHT - 4 : rect.bottom + 4;
    position = { left: Math.min(Math.max(4, rect.left - 8), window.innerWidth - WIDTH - 4), top };
    open = true;
  }

  function pick(color: string | null) {
    open = false;
    if (color !== value) onset(color);
  }

  function onWindowPointerDown(e: PointerEvent) {
    const target = e.target as Node;
    if (open && !popover?.contains(target) && !button?.contains(target)) open = false;
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (open && e.key === 'Escape') {
      e.stopPropagation();
      open = false;
    }
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydowncapture={onWindowKeydown} />

<button
  bind:this={button}
  class="swatch"
  class:empty={!value}
  style:--swatch={value ?? 'transparent'}
  title={value ? `Colour ${value}` : 'Set a colour'}
  aria-label="Colour"
  aria-haspopup="true"
  aria-expanded={open}
  onclick={toggle}
  ondblclick={(e) => e.stopPropagation()}
></button>

{#if open}
  <div
    class="popover"
    role="menu"
    bind:this={popover}
    style:left="{position.left}px"
    style:top="{position.top}px"
    onclick={(e) => e.stopPropagation()}
    ondblclick={(e) => e.stopPropagation()}
    onkeydown={() => {}}
    tabindex="-1"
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
    <button class="none" role="menuitem" disabled={!value} onclick={() => pick(null)}>None</button>
  </div>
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
  .popover {
    position: fixed;
    z-index: 50;
    width: 132px;
    padding: 8px;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    outline: none;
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
    width: 100%;
    margin-top: 8px;
    padding: 4px 0;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    cursor: pointer;
  }
  .none:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .none:not(:disabled):hover {
    background: var(--bg-hover);
  }
</style>
