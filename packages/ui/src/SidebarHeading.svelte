<script lang="ts">
  // The heading of a sidebar section: a click opens or closes it.
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';

  interface Props {
    label: string;
    open: boolean;
    ontoggle: () => void;
    title?: string;
    /** A small note after the label. */
    badge?: string;
    /** Something is dragged over it that it takes. */
    drop?: boolean;
    /** Buttons at its right end. */
    children?: Snippet;
  }

  let { label, open, ontoggle, title, badge, drop = false, children }: Props = $props();
</script>

<h3 class="section-title" class:drop>
  <button class="toggle" aria-expanded={open} {title} onclick={ontoggle}>
    <span class="chevron" class:open><Icon name="chevron" size={12} /></span>
    {label}
    {#if badge}<span class="saved">{badge}</span>{/if}
  </button>
  {@render children?.()}
</h3>

<style>
  h3 {
    display: flex;
    align-items: center;
    margin: 16px 10px 6px;
    border-radius: var(--radius);
  }
  h3.drop {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .toggle {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: 1;
    padding: 0;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    text-transform: inherit;
    letter-spacing: inherit;
    text-align: left;
    cursor: pointer;
  }
  .toggle:hover {
    color: var(--text-dim);
  }
  .saved {
    margin-left: 6px;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--bg-elev-2);
    font-size: 9px;
    font-weight: 500;
    letter-spacing: 0.04em;
  }
</style>
