<script lang="ts" module>
  /** Its width in px. */
  export const VALUE_FILTER_WIDTH = 372;
</script>

<script lang="ts">
  // The value filter: BPM range, Camelot keys, energy and rating ranges, and a "Clear" button.
  // Opens under the header's Filters button. The filter itself lives in the value filter
  // store; toggles and selects apply at once, typed BPM numbers after a short pause.
  import { onDestroy } from 'svelte';
  import { musicalName } from './trackColumns';
  import { valueFilter } from './valueFilter.svelte';

  interface Props {
    /** Where it opens (window coordinates). */
    x: number;
    y: number;
    onclose: () => void;
  }

  let { x, y, onclose }: Props = $props();
  let popover: HTMLDivElement | undefined = $state();
  let firstInput: HTMLInputElement | undefined = $state();

  let left = $derived(Math.max(4, Math.min(x, window.innerWidth - VALUE_FILTER_WIDTH - 4)));
  let top = $derived(Math.max(4, Math.min(y, window.innerHeight - 120)));
  let maxHeight = $derived(window.innerHeight - top - 8);

  const BPM_MIN = 20;
  const BPM_MAX = 300;
  const KEY_ROWS = ['A', 'B'].map((letter) => Array.from({ length: 12 }, (_, i) => `${i + 1}${letter}`));
  const NUMBERS = (to: number) => Array.from({ length: to }, (_, i) => i + 1);

  const filter = valueFilter.filter;
  let keys = $derived(new Set(valueFilter.filter.keys));
  let bpmMinText = $state(filter.bpmMin === null ? '' : String(filter.bpmMin));
  let bpmMaxText = $state(filter.bpmMax === null ? '' : String(filter.bpmMax));
  let timer: ReturnType<typeof setTimeout> | undefined;

  /** The number typed, within the range BPM can have; `null` for an empty or unusable text. */
  function parseBpm(text: string): number | null {
    const n = Number(text);
    if (text.trim() === '' || !Number.isFinite(n)) return null;
    return Math.min(BPM_MAX, Math.max(BPM_MIN, n));
  }

  function typedBpm(which: 'min' | 'max', text: string) {
    if (which === 'min') bpmMinText = text;
    else bpmMaxText = text;
    clearTimeout(timer);
    timer = setTimeout(applyBpm, 200);
  }

  function applyBpm() {
    clearTimeout(timer);
    timer = undefined;
    valueFilter.filter.bpmMin = parseBpm(bpmMinText);
    valueFilter.filter.bpmMax = parseBpm(bpmMaxText);
  }

  function toggleKey(key: string) {
    const current = valueFilter.filter.keys;
    valueFilter.filter.keys = current.includes(key) ? current.filter((k) => k !== key) : [...current, key];
  }

  /** The value of a select (`''`: no bound) as a bound. */
  const bound = (value: string): number | null => (value === '' ? null : Number(value));

  function clearAll() {
    clearTimeout(timer);
    timer = undefined;
    bpmMinText = '';
    bpmMaxText = '';
    valueFilter.clear();
  }

  $effect(() => firstInput?.focus());
  onDestroy(() => {
    // A pending number still counts when the popover closes.
    if (timer !== undefined) applyBpm();
  });

  function onWindowPointerDown(e: PointerEvent) {
    if (!popover?.contains(e.target as Node)) onclose();
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydowncapture={onWindowKeydown} />

<div
  class="popover"
  role="dialog"
  aria-label="Filters"
  bind:this={popover}
  style:left="{left}px"
  style:top="{top}px"
  style:max-height="{maxHeight}px"
>
  <section>
    <h3 class:on={valueFilter.fields.includes('bpm')}>BPM</h3>
    <div class="range">
      <input
        type="number"
        min={BPM_MIN}
        max={BPM_MAX}
        step="1"
        placeholder="Min"
        aria-label="Minimum BPM"
        bind:this={firstInput}
        value={bpmMinText}
        oninput={(e) => typedBpm('min', e.currentTarget.value)}
        onchange={applyBpm}
      />
      <span class="to">to</span>
      <input
        type="number"
        min={BPM_MIN}
        max={BPM_MAX}
        step="1"
        placeholder="Max"
        aria-label="Maximum BPM"
        value={bpmMaxText}
        oninput={(e) => typedBpm('max', e.currentTarget.value)}
        onchange={applyBpm}
      />
    </div>
  </section>

  <section>
    <h3 class:on={valueFilter.fields.includes('key')}>
      Key
      <button class="any" disabled={keys.size === 0} onclick={() => (valueFilter.filter.keys = [])}
        >Any</button
      >
    </h3>
    <div class="keys" role="group" aria-label="Keys">
      {#each KEY_ROWS as row (row[0])}
        {#each row as key (key)}
          <button
            class="key"
            class:minor={key.endsWith('A')}
            aria-pressed={keys.has(key)}
            title={musicalName(key) ?? key}
            onclick={() => toggleKey(key)}
          >
            {key}
          </button>
        {/each}
      {/each}
    </div>
  </section>

  <section class="pair">
    <div>
      <h3 class:on={valueFilter.fields.includes('energy')}>Energy</h3>
      <div class="range">
        <select
          aria-label="Minimum energy"
          value={valueFilter.filter.energyMin === null ? '' : String(valueFilter.filter.energyMin)}
          onchange={(e) => (valueFilter.filter.energyMin = bound(e.currentTarget.value))}
        >
          <option value="">Min</option>
          {#each NUMBERS(10) as n (n)}<option value={String(n)}>{n}</option>{/each}
        </select>
        <span class="to">to</span>
        <select
          aria-label="Maximum energy"
          value={valueFilter.filter.energyMax === null ? '' : String(valueFilter.filter.energyMax)}
          onchange={(e) => (valueFilter.filter.energyMax = bound(e.currentTarget.value))}
        >
          <option value="">Max</option>
          {#each NUMBERS(10) as n (n)}<option value={String(n)}>{n}</option>{/each}
        </select>
      </div>
    </div>
    <div>
      <h3 class:on={valueFilter.fields.includes('rating')}>Rating</h3>
      <div class="range">
        <select
          aria-label="Minimum rating"
          value={valueFilter.filter.ratingMin === null ? '' : String(valueFilter.filter.ratingMin)}
          onchange={(e) => (valueFilter.filter.ratingMin = bound(e.currentTarget.value))}
        >
          <option value="">Min</option>
          {#each NUMBERS(5) as n (n)}<option value={String(n)}>{n}★</option>{/each}
        </select>
        <span class="to">to</span>
        <select
          aria-label="Maximum rating"
          value={valueFilter.filter.ratingMax === null ? '' : String(valueFilter.filter.ratingMax)}
          onchange={(e) => (valueFilter.filter.ratingMax = bound(e.currentTarget.value))}
        >
          <option value="">Max</option>
          {#each NUMBERS(5) as n (n)}<option value={String(n)}>{n}★</option>{/each}
        </select>
      </div>
    </div>
  </section>

  <div class="foot">
    <span class="hint">Tracks without a value are left out of a limited field.</span>
    <button
      class="clear"
      disabled={valueFilter.activeCount === 0 && !bpmMinText && !bpmMaxText}
      onclick={clearAll}
    >
      Clear
    </button>
  </div>
</div>

<style>
  .popover {
    position: fixed;
    z-index: 50;
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 372px;
    padding: 10px;
    overflow-y: auto;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    /* The header's uppercase style must not reach in. */
    text-transform: none;
    letter-spacing: normal;
    font-size: 13px;
    color: var(--text);
  }
  h3 {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 0 0 4px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-dim);
  }
  h3.on {
    color: var(--accent);
  }
  .pair {
    display: flex;
    gap: 14px;
  }
  .pair > div {
    flex: 1;
    min-width: 0;
  }
  .range {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .to {
    color: var(--text-faint);
  }
  input,
  select {
    flex: 1;
    min-width: 0;
    padding: 5px 4px;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    color: var(--text);
    font: inherit;
  }
  input:focus,
  select:focus {
    outline: none;
    border-color: var(--accent);
  }
  .keys {
    display: grid;
    grid-template-columns: repeat(12, 1fr);
    gap: 3px;
  }
  .key {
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
  .any,
  .clear {
    padding: 2px 8px;
    background: var(--bg-elev-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    color: var(--text);
    font: inherit;
    text-transform: none;
    letter-spacing: normal;
    cursor: pointer;
  }
  .any {
    font-size: 11px;
    padding: 1px 8px;
  }
  .clear {
    padding: 5px 12px;
  }
  .any:hover:not(:disabled),
  .clear:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .any:disabled,
  .clear:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .hint {
    font-size: 11px;
    color: var(--text-faint);
  }
</style>
