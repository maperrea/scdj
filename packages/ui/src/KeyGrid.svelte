<script lang="ts">
  // The 2 x 12 grid of keys (minor on the A row, major on the B row), labelled in the chosen
  // notation with the other one as the tooltip. Used by the value filter (several keys) and
  // the key picker (one).
  import { keyDisplay } from './keyDisplay.svelte';
  import { formatKey, musicalName } from './trackColumns';

  interface Props {
    /** The keys shown as selected (Camelot codes). */
    selected: ReadonlySet<string>;
    onpick: (key: string) => void;
  }

  let { selected, onpick }: Props = $props();

  const KEY_ROWS = ['A', 'B'].map((letter) => Array.from({ length: 12 }, (_, i) => `${i + 1}${letter}`));
  /** The tooltip: the name in the notation that isn't shown. */
  const other = (key: string) => (keyDisplay.notation === 'camelot' ? (musicalName(key) ?? key) : key);
</script>

<div class="keys" role="group" aria-label="Keys">
  {#each KEY_ROWS as row (row[0])}
    {#each row as key (key)}
      <button
        class="key"
        class:minor={key.endsWith('A')}
        aria-pressed={selected.has(key)}
        title={other(key)}
        onclick={() => onpick(key)}
      >
        {formatKey(key, keyDisplay.notation)}
      </button>
    {/each}
  {/each}
</div>

<style>
  .keys {
    display: grid;
    grid-template-columns: repeat(12, 1fr);
    gap: 3px;
  }
  .key {
    /* No native text drag of the label when a press moves. */
    user-select: none;
    -webkit-user-select: none;
    padding: 5px 0;
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: 4px;
    color: var(--text-dim);
    cursor: pointer;
  }
  .key:hover {
    background: var(--bg-hover);
  }
  .key[aria-pressed='true'] {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
</style>
