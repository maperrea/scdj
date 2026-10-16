// The context menus of crates: on a track, on a crate or folder in the sidebar, and the
// "+" button of the Crates heading.
import type { CrateDto, TrackRow } from '@scdj/types';
import { openMenu, openMenuAt } from '../contextMenu.svelte';
import { crates } from '../crates.svelte';
import type { MenuItem } from '../menuItems';
import type { AppState } from './appState.svelte';

function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? '' : 's'}`;
}

/** The crate tree as menu items: folders are submenus, crates add the tracks. */
function addItems(app: AppState, parentId: string | null): MenuItem[] {
  const rows = app.details.tagTargets;
  const items = crates.children(parentId).map((item): MenuItem => {
    if (item.kind === 'folder') {
      const inside = addItems(app, item.id);
      return {
        label: item.name,
        items: inside.length ? inside : [{ label: 'Empty folder', disabled: true }],
      };
    }
    return { label: item.name, onselect: () => void app.crating.addToCrate(item.id, rows) };
  });
  return items;
}

/** The menu of a track row: add to the last crate, to any crate, remove from this one. */
export function trackMenu(app: AppState): MenuItem[] {
  const { crating, views } = app;
  const rows = app.details.tagTargets;
  const items: MenuItem[] = [];
  const last = crates.lastCrate;
  if (last) {
    items.push({
      label: `Add to “${last.name}”`,
      hint: crating.hint('addToLastCrate'),
      onselect: () => void crating.addToCrate(last.id, rows),
    });
  }
  items.push({
    label: 'Add to crate',
    items: [
      ...addItems(app, null),
      ...(crates.items.length ? [{ separator: true } as const] : []),
      { label: 'New crate…', onselect: () => void crating.addToNewCrate(rows) },
    ],
  });
  if (views.view.kind === 'crate') {
    items.push(
      { separator: true },
      {
        label: 'Remove from this crate',
        hint: crating.hint('removeFromCrate'),
        onselect: () => void crating.removeFromCrate(),
      },
    );
  }
  return items;
}

/** The menu of a crate or folder in the sidebar. */
export function crateItemMenu(app: AppState, item: CrateDto): MenuItem[] {
  const { crating } = app;
  const isFolder = item.kind === 'folder';
  const items: MenuItem[] = [{ label: 'Rename', onselect: () => (crates.renamingId = item.id) }];
  if (isFolder) {
    items.push(
      { label: 'New crate here', onselect: () => void crating.createItem(item.id, 'crate') },
      { label: 'New folder here', onselect: () => void crating.createItem(item.id, 'folder') },
    );
  }
  const targets = crates.moveTargets(item.id);
  items.push({
    label: 'Move to',
    items: [
      {
        label: 'Top level',
        disabled: item.parentId === null,
        onselect: () => void crating.moveItem(item.id, null),
      },
      ...targets.map((folder): MenuItem => ({
        label: crates.path(folder.id),
        disabled: folder.id === item.parentId,
        onselect: () => void crating.moveItem(item.id, folder.id),
      })),
    ],
  });
  const inside = isFolder ? crates.countInside(item.id) : 0;
  items.push(
    { separator: true },
    {
      label: 'Delete',
      danger: true,
      confirm: {
        label: 'Delete',
        message: isFolder
          ? inside > 0
            ? `Delete folder “${item.name}” and the ${plural(inside, 'crate')} in it?`
            : `Delete folder “${item.name}”?`
          : `Delete crate “${item.name}”? Its tracks stay in the library.`,
      },
      onselect: () => void crating.deleteItem(item.id),
    },
  );
  return items;
}

/** The "+" button: a new crate or folder at the top level. */
export function newItemMenu(app: AppState): MenuItem[] {
  return [
    { label: 'New crate', onselect: () => void app.crating.createItem(null, 'crate') },
    { label: 'New folder', onselect: () => void app.crating.createItem(null, 'folder') },
  ];
}

/** Opens the menu of a track row: where it was clicked, or under the row for the menu key. */
export function openTrackMenu(app: AppState, track: TrackRow, e: MouseEvent) {
  e.preventDefault();
  // A right click on a row outside the selection selects it first.
  if (!app.selection.selectedIds.has(track.id)) app.selection.focusRow(track);
  const items = trackMenu(app);
  if (e.clientX === 0 && e.clientY === 0) openMenuAt(e.currentTarget as Element, items);
  else openMenu(e.clientX, e.clientY, items);
}

/** The menu key (or Shift+F10) on the focused row. `false` when no row is focused. */
export function openFocusedTrackMenu(app: AppState): boolean {
  const id = app.selection.selectedId;
  const el = id === null ? null : document.querySelector(`[data-track-id="${id}"]`);
  if (!el) return false;
  openMenuAt(el, trackMenu(app));
  return true;
}
