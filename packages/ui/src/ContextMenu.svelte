<script lang="ts">
  // A context menu: items, separators, disabled items, key hints, nested submenus and an inline
  // "are you sure". Fully usable from the keyboard (arrows, Enter, Esc). It closes on a press
  // outside, Escape, or when the window loses focus. While it is open it takes every key.
  import { tick } from 'svelte';
  import { isSeparator, type MenuAction, type MenuItem } from './menuItems';

  interface Props {
    /** Where it opens (window coordinates). */
    x: number;
    y: number;
    items: MenuItem[];
    /** Highlights the first item at once (opened with the keyboard). */
    keyboard?: boolean;
    onclose: () => void;
  }

  let { x, y, items, keyboard = false, onclose }: Props = $props();

  interface Anchor {
    left: number;
    top: number;
    /** Where the panel's right edge goes instead when it doesn't fit on the right. */
    altLeft?: number;
  }

  /** The highlighted item of each open level (`-1`: none yet). */
  // svelte-ignore state_referenced_locally
  let cursors = $state<number[]>([keyboard ? firstEnabled(items, -1, 1) : -1]);
  /** Where each submenu opens: the level's anchor. */
  const anchors = $state<Anchor[]>([]);
  let confirming = $state<MenuAction | null>(null);
  /** The button the confirmation has focus on: 0 confirms, 1 cancels. */
  let confirmFocus = $state(1);
  const panels: HTMLElement[] = $state([]);

  function itemsAt(level: number): MenuItem[] {
    let list = items;
    for (let i = 0; i < level; i++) list = (list[cursors[i]] as MenuAction | undefined)?.items ?? [];
    return list;
  }

  let levels = $derived(cursors.map((_, level) => itemsAt(level)));

  function selectable(item: MenuItem | undefined): item is MenuAction {
    return !!item && !isSeparator(item) && !item.disabled;
  }

  /** The next selectable item from `from` in a direction (wrapping); `-1` when there is none. */
  function firstEnabled(list: MenuItem[], from: number, step: 1 | -1): number {
    for (let n = 1; n <= list.length; n++) {
      const i = (((from + step * n) % list.length) + list.length) % list.length;
      if (selectable(list[i])) return i;
    }
    return -1;
  }

  function rowEl(level: number, index: number): HTMLElement | undefined {
    return panels[level]?.querySelectorAll<HTMLElement>('[role="menuitem"]')[index];
  }

  async function openSub(level: number, index: number, withCursor: boolean) {
    const item = itemsAt(level)[index] as MenuAction | undefined;
    if (!item?.items || item.disabled) return;
    await tick();
    const rect = rowEl(level, index)?.getBoundingClientRect();
    if (!rect) return;
    anchors[level + 1] = { left: rect.right - 2, top: rect.top - 4, altLeft: rect.left + 2 };
    cursors = [...cursors.slice(0, level + 1), withCursor ? firstEnabled(item.items, -1, 1) : -1];
  }

  function hover(level: number, index: number) {
    const item = itemsAt(level)[index];
    if (!selectable(item)) return;
    cursors = [...cursors.slice(0, level + 1)];
    cursors[level] = index;
    if (item.items) void openSub(level, index, false);
  }

  function activate(level: number, index: number) {
    const item = itemsAt(level)[index];
    if (!selectable(item)) return;
    if (item.items) {
      void openSub(level, index, true);
    } else if (item.confirm) {
      confirming = item;
      confirmFocus = 1;
    } else {
      onclose();
      item.onselect?.();
    }
  }

  function runConfirmed() {
    const item = confirming;
    onclose();
    item?.onselect?.();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing || ['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) return;
    e.stopPropagation();
    e.preventDefault();
    if (e.key === 'Escape' || e.key === 'Tab') {
      onclose();
      return;
    }
    if (confirming) {
      if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key))
        confirmFocus = 1 - confirmFocus;
      else if (e.key === 'Enter' || e.key === ' ') {
        if (confirmFocus === 0) runConfirmed();
        else onclose();
      }
      return;
    }
    const level = cursors.length - 1;
    const list = itemsAt(level);
    const at = cursors[level];
    switch (e.key) {
      case 'ArrowDown':
        cursors[level] = firstEnabled(list, at, 1);
        break;
      case 'ArrowUp':
        cursors[level] = firstEnabled(list, at < 0 ? 0 : at, -1);
        break;
      case 'Home':
        cursors[level] = firstEnabled(list, -1, 1);
        break;
      case 'End':
        cursors[level] = firstEnabled(list, 0, -1);
        break;
      case 'ArrowRight':
        if (at >= 0) void openSub(level, at, true);
        break;
      case 'ArrowLeft':
        if (level > 0) cursors = cursors.slice(0, level);
        break;
      case 'Enter':
      case ' ':
        if (at >= 0) activate(level, at);
        break;
    }
    void tick().then(() =>
      rowEl(cursors.length - 1, cursors[cursors.length - 1])?.scrollIntoView?.({ block: 'nearest' }),
    );
  }

  function onPointerDown(e: PointerEvent) {
    if (!(e.target as Element | null)?.closest('.ctx-panel')) onclose();
  }

  /** Puts a panel at its anchor, moved or flipped so it stays inside the window. */
  function place(node: HTMLElement, anchor: Anchor) {
    const apply = () => {
      const margin = 4;
      let left = anchor.left;
      if (left + node.offsetWidth > window.innerWidth - margin) {
        left =
          anchor.altLeft !== undefined
            ? anchor.altLeft - node.offsetWidth
            : window.innerWidth - node.offsetWidth - margin;
      }
      const top = Math.min(anchor.top, window.innerHeight - node.offsetHeight - margin);
      node.style.left = `${Math.max(margin, left)}px`;
      node.style.top = `${Math.max(margin, top)}px`;
    };
    apply();
    return {
      update(next: Anchor) {
        anchor = next;
        apply();
      },
    };
  }

  /** The confirmation shows where the menu was. */
  const origin = $derived<Anchor>({ left: x, top: y });
</script>

<svelte:window
  onkeydowncapture={onKeydown}
  onpointerdowncapture={onPointerDown}
  onblur={onclose}
  onresize={onclose}
/>

{#if confirming}
  <div
    class="ctx-panel confirm"
    role="alertdialog"
    aria-label={confirming.confirm?.message}
    use:place={origin}
  >
    <p>{confirming.confirm?.message}</p>
    <div class="buttons">
      <button class="danger" class:focus={confirmFocus === 0} onclick={runConfirmed}>
        {confirming.confirm?.label}
      </button>
      <button class:focus={confirmFocus === 1} onclick={onclose}>Cancel</button>
    </div>
  </div>
{:else}
  {#each levels as list, level (level)}
    <div
      class="ctx-panel"
      role="menu"
      tabindex="-1"
      bind:this={panels[level]}
      use:place={level === 0 ? origin : (anchors[level] ?? origin)}
    >
      {#each list as item, index (index)}
        {#if isSeparator(item)}
          <div class="sep" role="separator"></div>
        {:else}
          <button
            class="item"
            class:cursor={cursors[level] === index && level === cursors.length - 1}
            class:danger={item.danger}
            class:open={!!item.items && cursors[level + 1] !== undefined && cursors[level] === index}
            role="menuitem"
            aria-disabled={item.disabled || undefined}
            aria-haspopup={item.items ? 'menu' : undefined}
            tabindex="-1"
            onmouseenter={() => hover(level, index)}
            onclick={() => activate(level, index)}
          >
            <span class="label">{item.label}</span>
            {#if item.hint}<span class="hint">{item.hint}</span>{/if}
            {#if item.items}<span class="arrow">›</span>{/if}
          </button>
        {/if}
      {/each}
    </div>
  {/each}
{/if}

<style>
  .ctx-panel {
    position: fixed;
    z-index: 1000;
    min-width: 180px;
    max-width: 320px;
    max-height: calc(100vh - 8px);
    overflow-y: auto;
    padding: 4px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elev-2);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    outline: none;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 16px;
    width: 100%;
    padding: 6px 10px;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: default;
  }
  .item.cursor,
  .item.open {
    background: var(--bg-hover);
  }
  .item.cursor {
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .item[aria-disabled='true'] {
    color: var(--text-faint);
  }
  .item.danger:not([aria-disabled='true']) {
    color: var(--danger);
  }
  .label {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .hint {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text-faint);
  }
  .arrow {
    color: var(--text-faint);
  }
  .sep {
    height: 1px;
    margin: 4px 6px;
    background: var(--border);
  }
  .confirm {
    padding: 10px;
    width: 280px;
  }
  .confirm p {
    margin: 0 0 10px;
    line-height: 1.4;
    font-size: 13px;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .buttons button {
    padding: 4px 12px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev);
    color: var(--text);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  .buttons button.focus {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .buttons button.danger {
    color: var(--danger);
  }
</style>
