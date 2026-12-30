<script lang="ts">
  // A header button that starts a background job on the list shown and cancels it while it runs.
  import Icon, { type IconName } from '../Icon.svelte';

  interface Props {
    icon: IconName;
    label: string;
    title: string;
    cancelLabel: string;
    cancelTitle: string;
    /** Finding out what the job would do. */
    counting: boolean;
    running: boolean;
    /** How many tracks are left, if known. */
    left: number | null;
    onstart: () => void;
    oncancel: () => void;
  }

  let { icon, label, title, cancelLabel, cancelTitle, counting, running, left, onstart, oncancel }: Props =
    $props();

  let labels = $derived([
    label,
    'Counting…',
    `${cancelLabel}${left ? ` (${left.toLocaleString()} left)` : ''}`,
  ]);
  let shown = $derived(labels[running ? 2 : counting ? 1 : 0]);
</script>

<button
  class="btn"
  title={running ? cancelTitle : title}
  aria-label={shown}
  disabled={!running && counting}
  onclick={() => (running ? oncancel() : onstart())}
>
  <!-- In a narrow header the icon alone tells that a click cancels. -->
  <Icon name={running ? 'x' : icon} size={14} />
  <!-- Every label sits in one grid cell, so the button is as wide as the widest and
       doesn't jump when the label changes. -->
  <span class="labels">
    {#each labels as text, i (i)}<span class:on={text === shown}>{text}</span>{/each}
  </span>
</button>

<style>
  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    flex-shrink: 0;
    white-space: nowrap;
  }
  .labels {
    display: grid;
  }
  .labels > span {
    grid-area: 1 / 1;
    visibility: hidden;
    text-align: center;
  }
  .labels > span.on {
    visibility: visible;
  }
  /* A narrow header shows only the icon (the label is the button's title and aria-label). */
  @container (max-width: 960px) {
    .labels {
      display: none;
    }
  }
</style>
