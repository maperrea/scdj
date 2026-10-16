<script lang="ts">
  // Five stars: click star n to set n, click the current rating to clear it; hovering previews.
  import Icon from './Icon.svelte';

  interface Props {
    value: number | null;
    /** `null` clears the rating. */
    onset: (rating: number | null) => void;
  }

  let { value, onset }: Props = $props();
  let hover = $state<number | null>(null);
  let shown = $derived(hover ?? value ?? 0);
</script>

<span class="rating" role="group" aria-label="Rating" onmouseleave={() => (hover = null)}>
  {#each [1, 2, 3, 4, 5] as n (n)}
    <button
      class="star"
      class:on={n <= shown}
      class:preview={hover !== null}
      title={n === value ? 'Clear the rating' : `${n} ${n === 1 ? 'star' : 'stars'}`}
      aria-label={`${n} ${n === 1 ? 'star' : 'stars'}`}
      aria-pressed={n <= (value ?? 0)}
      onmouseenter={() => (hover = n)}
      onclick={(e) => {
        e.stopPropagation();
        onset(n === value ? null : n);
      }}
      ondblclick={(e) => e.stopPropagation()}
    >
      <Icon name={n <= shown ? 'star-fill' : 'star'} size={13} />
    </button>
  {/each}
</span>

<style>
  .rating {
    display: inline-flex;
    align-items: center;
  }
  .star {
    display: flex;
    padding: 1px;
    background: none;
    border: none;
    cursor: pointer;
    color: var(--text-faint);
    opacity: 0.45;
  }
  .star.on {
    color: var(--warn);
    opacity: 1;
  }
  .star.on.preview {
    opacity: 0.8;
  }
  .star:hover {
    opacity: 1;
  }
</style>
