<script lang="ts">
  // The "Crates" section of the sidebar: the tree of folders and crates, made, renamed, moved
  // and deleted here (buttons, context menu, drag and drop). Folders are not views: clicking
  // one opens or closes it.
  import type { CrateDto } from '@scdj/types';
  import type { AppState } from './app/appState.svelte';
  import { crateItemMenu, newItemMenu } from './app/crateMenus';
  import { openMenu, openMenuAt } from './contextMenu.svelte';
  import { crates } from './crates.svelte';
  import EditableName from './EditableName.svelte';
  import Icon from './Icon.svelte';
  import type { View } from './types';

  interface Props {
    app: AppState;
    view: View;
    /** Keys of the collapsed categories and folders (`crates`, `crate:<id>`). */
    collapsed: string[];
    oncollapse: (collapsed: string[]) => void;
    onselect: (view: View) => void;
  }

  let { app, view, collapsed, oncollapse, onselect }: Props = $props();
  // svelte-ignore state_referenced_locally
  const { crating, drag } = app;

  let sectionOpen = $derived(!collapsed.includes('crates'));
  let activeId = $derived(view.kind === 'crate' ? view.id : null);
  /** The shown crate and the folders above it: they stay listed inside a collapsed folder. */
  let activePath = $derived(new Set(activeId ? crates.ancestry(activeId).map((c) => c.id) : []));
  let dropId = $derived(
    drag.target?.kind === 'crate' || drag.target?.kind === 'folder' ? drag.target.id : null,
  );

  function toggle(key: string) {
    oncollapse(collapsed.includes(key) ? collapsed.filter((k) => k !== key) : [...collapsed, key]);
  }

  /** Opens the item's menu where it was asked for; the menu key has no position of its own. */
  function menuOf(e: MouseEvent, item: CrateDto) {
    e.preventDefault();
    e.stopPropagation();
    const items = crateItemMenu(app, item);
    if (e.clientX === 0 && e.clientY === 0) openMenuAt(e.currentTarget as Element, items);
    else openMenu(e.clientX, e.clientY, items);
  }

  function onKeydown(e: KeyboardEvent, item: CrateDto) {
    if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      e.preventDefault();
      e.stopPropagation();
      openMenuAt(e.currentTarget as Element, crateItemMenu(app, item));
    } else if (e.key === 'F2') {
      e.preventDefault();
      e.stopPropagation();
      crates.renamingId = item.id;
    }
  }

  function plusMenu(e: MouseEvent) {
    const r = (e.currentTarget as Element).getBoundingClientRect();
    openMenu(r.left, r.bottom + 2, newItemMenu(app), e.detail === 0);
  }
</script>

{#snippet branch(parentId: string | null, depth: number, visible: boolean)}
  {#each crates.children(parentId) as item (item.id)}
    {@const isFolder = item.kind === 'folder'}
    {@const key = `crate:${item.id}`}
    {@const open = !collapsed.includes(key)}
    {#if visible || activePath.has(item.id)}
      {#if crates.renamingId === item.id}
        <div class="item renaming" style:padding-left="{10 + depth * 14}px">
          <span class="chevron-space"></span>
          <Icon name={isFolder ? 'folder' : 'list'} size={14} />
          <EditableName
            value={item.name}
            label={isFolder ? 'Folder name' : 'Crate name'}
            autofocus
            onsave={(name) => crating.renameItem(item.id, name)}
            ondone={() => {
              if (crates.renamingId === item.id) crates.renamingId = null;
            }}
          />
        </div>
      {:else}
        <button
          class="item"
          class:active={!isFolder && activeId === item.id}
          class:drop={dropId === item.id}
          class:dragging={drag.payload?.kind === 'crate' && drag.payload.id === item.id}
          style:padding-left="{10 + depth * 14}px"
          title={crates.path(item.id)}
          data-drop-crate={item.id}
          data-drop-kind={item.kind}
          data-collapsed={isFolder && !open ? 'true' : 'false'}
          aria-expanded={isFolder ? open : undefined}
          onclick={() => (isFolder ? toggle(key) : onselect({ kind: 'crate', id: item.id }))}
          onpointerdown={(e) => drag.pressCrate(e, item)}
          oncontextmenu={(e) => menuOf(e, item)}
          onkeydown={(e) => onKeydown(e, item)}
        >
          {#if isFolder}
            <span class="chevron" class:open><Icon name="chevron" size={12} /></span>
            <Icon name="folder" size={14} />
          {:else}
            <span class="chevron-space"></span>
            <Icon name="list" size={14} />
          {/if}
          <span class="label">{item.name}</span>
          {#if !isFolder}<span class="count">{item.trackCount}</span>{/if}
        </button>
      {/if}
    {/if}
    {#if isFolder}
      {@render branch(item.id, depth + 1, visible && open)}
    {/if}
  {/each}
{/snippet}

<h3 data-drop-root class:drop={drag.target?.kind === 'root'}>
  <button class="toggle" aria-expanded={sectionOpen} onclick={() => toggle('crates')}>
    <span class="chevron" class:open={sectionOpen}><Icon name="chevron" size={12} /></span>
    Crates
  </button>
  <button class="plus" title="New crate or folder" aria-label="New crate or folder" onclick={plusMenu}>
    <Icon name="plus" size={13} />
  </button>
</h3>
{@render branch(null, 0, sectionOpen)}
{#if crates.loaded && crates.items.length === 0 && sectionOpen}
  <div class="item empty">
    No crates yet
    <button class="link" onclick={() => void crating.createItem(null, 'crate')}>New crate</button>
  </div>
{/if}

<style>
  h3 {
    display: flex;
    align-items: center;
    margin: 16px 10px 6px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-faint);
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
  .plus {
    display: flex;
    padding: 2px 4px;
    border: none;
    border-radius: 4px;
    background: none;
    color: inherit;
    cursor: pointer;
  }
  .plus:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .chevron {
    display: flex;
    transition: transform 0.12s;
  }
  .chevron.open {
    transform: rotate(90deg);
  }
  .chevron-space {
    flex: none;
    width: 12px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 7px 10px;
    border: none;
    border-radius: var(--radius);
    background: none;
    color: var(--text-dim);
    text-align: left;
    cursor: pointer;
  }
  .item:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  .item.active {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .item.drop {
    background: var(--accent-soft);
    color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .item.dragging {
    opacity: 0.5;
  }
  .item.renaming {
    cursor: default;
    padding-top: 2px;
    padding-bottom: 2px;
  }
  .item.renaming:hover {
    background: none;
  }
  .item.empty {
    justify-content: space-between;
    color: var(--text-faint);
    cursor: default;
  }
  .item.empty:hover {
    background: none;
    color: var(--text-faint);
  }
  .link {
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
  .label {
    flex: 1;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .count {
    font-size: 11px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
</style>
