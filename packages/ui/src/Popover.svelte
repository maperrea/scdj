<script lang="ts">
  // A small floating panel, kept inside the window: at a point, or under (over, without room below) an element.
  // A press outside or Escape closes it, and so does scrolling when it belongs to an element, which would move away.
  import type { Snippet } from 'svelte';
  import type { PopoverPoint } from './popover';

  interface Props {
    label: string;
    anchor: PopoverPoint | HTMLElement;
    width: number;
    /** Distance to the anchor element, and how far to the left of it the panel starts. */
    gap?: number;
    outdent?: number;
    /**
     * What opens and closes the popover: a press there isn't "outside", its click does the toggling. An element,
     * or a name that buttons carry as `data-toggles`.
     */
    toggle?: HTMLElement | string;
    role?: 'dialog' | 'menu';
    /** Extra style of the panel (padding, gap). */
    style?: string;
    onclose: (how: 'escape' | 'outside' | 'scroll') => void;
    onkeydown?: (e: KeyboardEvent) => void;
    children: Snippet;
  }

  let {
    label,
    anchor,
    width,
    gap = 4,
    outdent = 0,
    toggle,
    role = 'dialog',
    style = '',
    onclose,
    onkeydown,
    children,
  }: Props = $props();

  /** Room left to the window's edges. */
  const MARGIN = 4;
  let panel: HTMLDivElement | undefined = $state();

  function place() {
    if (!panel) return;
    let left: number;
    let top: number;
    if (anchor instanceof HTMLElement) {
      const rect = anchor.getBoundingClientRect();
      const height = panel.offsetHeight;
      left = rect.left - outdent;
      top = rect.bottom + gap;
      if (top + height + MARGIN > window.innerHeight) top = Math.max(MARGIN, rect.top - height - gap);
    } else {
      left = 'x' in anchor ? anchor.x : anchor.right - width;
      top = Math.max(MARGIN, Math.min(anchor.y, window.innerHeight - 120));
      // Scrolls instead of running off the window.
      panel.style.maxHeight = `${window.innerHeight - top - 8}px`;
    }
    panel.style.left = `${Math.max(MARGIN, Math.min(left, window.innerWidth - width - MARGIN))}px`;
    panel.style.top = `${top}px`;
  }
  $effect(place);

  function onPointerdown(e: PointerEvent) {
    const target = e.target as Element;
    const toggles =
      typeof toggle === 'string' ? target.closest(`[data-toggles="${toggle}"]`) : toggle?.contains(target);
    if (!toggles && !panel?.contains(target)) onclose('outside');
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    onclose('escape');
  }

  function onScroll(e: Event) {
    if (anchor instanceof HTMLElement && !panel?.contains(e.target as Node)) onclose('scroll');
  }
</script>

<!-- Capturing: a press counts even where it is stopped, and Escape closes nothing else. -->
<svelte:window
  onpointerdowncapture={onPointerdown}
  onkeydowncapture={onWindowKeydown}
  onscrollcapture={onScroll}
  onresize={place}
/>

<!-- What happens in the panel is not for the row or header it was opened from. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="popover"
  {role}
  tabindex="-1"
  aria-label={label}
  bind:this={panel}
  style="width: {width}px; {style}"
  onkeydown={(e) => onkeydown?.(e)}
  onpointerdown={(e) => e.stopPropagation()}
  onclick={(e) => e.stopPropagation()}
  ondblclick={(e) => e.stopPropagation()}
  oncontextmenu={(e) => {
    e.stopPropagation();
    if (anchor instanceof HTMLElement) e.preventDefault();
  }}
>
  {@render children()}
</div>

<style>
  .popover {
    position: fixed;
    /* Off-screen until it is placed. */
    left: -9999px;
    top: -9999px;
    z-index: 50;
    display: flex;
    flex-direction: column;
    overflow-y: auto;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    outline: none;
    /* The look of the header or cell it was opened from must not reach in. */
    text-transform: none;
    letter-spacing: normal;
    font-size: 13px;
    color: var(--text);
    cursor: default;
  }
</style>
