<script lang="ts">
  // The value filter: BPM range, Camelot keys, energy and rating ranges, and a "Clear" button.
  // Opens under the header's Filters button. The filter itself lives in the value filter
  // store; toggles and selects apply at once, typed BPM numbers after a short pause.
  import { onDestroy } from 'svelte';
  import KeyGrid from './KeyGrid.svelte';
  import type { PopoverPoint } from './popover';
  import Popover from './Popover.svelte';
  import { valueFilter } from './valueFilter.svelte';

  interface Props {
    anchor: PopoverPoint;
    onclose: () => void;
  }

  let { anchor, onclose }: Props = $props();
  let firstInput: HTMLInputElement | undefined = $state();

  const BPM_MIN = 20;
  const BPM_MAX = 300;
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
</script>

<Popover
  label="Filters"
  {anchor}
  width={372}
  toggle="value-filter"
  style="padding: 10px; gap: 10px"
  {onclose}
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
      <button class="btn soft any" disabled={keys.size === 0} onclick={() => (valueFilter.filter.keys = [])}
        >Any</button
      >
    </h3>
    <KeyGrid selected={keys} onpick={toggleKey} />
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
      class="btn soft clear"
      disabled={valueFilter.activeCount === 0 && !bpmMinText && !bpmMaxText}
      onclick={clearAll}
    >
      Clear
    </button>
  </div>
</Popover>

<style>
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
  .any {
    padding: 1px 8px;
    font-size: 11px;
    text-transform: none;
    letter-spacing: normal;
    color: var(--text);
  }
  .clear {
    padding: 5px 12px;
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
