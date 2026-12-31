// The keyboard shortcuts: turns a key press into the action bound to it.
import { openFocusedTrackMenu } from './crateMenus';
import { actionFor, bindingFor, isArrowBinding, tagSlotFromEvent } from '../keybindings.svelte';
import type { AppState } from './appState.svelte';

const SKIP_INTRO_MS = 60_000;

/** Where typing enters text (not a slider, checkbox or button, which keep the hotkeys). */
function isTextEntry(target: HTMLElement | null): boolean {
  if (!target) return false;
  if (target.tagName === 'TEXTAREA' || target.isContentEditable) return true;
  if (target.tagName !== 'INPUT') return false;
  const type = (target as HTMLInputElement).type;
  return !['range', 'checkbox', 'radio', 'button', 'submit', 'reset', 'color', 'file'].includes(type);
}

/** The focus was last moved with Tab, not with a click. */
let tabbing = false;

export function onPointerdown() {
  tabbing = false;
}

/**
 * Whether Enter or Space is for the control with the focus: only when Tab put the focus there. A clicked
 * button keeps the focus too, but must not be pressed again by a shortcut. (`:focus-visible` can't
 * tell: WebKit turns it on for a clicked button at the next key press.)
 */
function pressesControl(target: HTMLElement | null, e: KeyboardEvent): boolean {
  return (
    tabbing &&
    (e.key === 'Enter' || e.key === ' ') &&
    !!target?.matches('button, select, input:not([type="range"])')
  );
}

export function onKeydown(app: AppState, e: KeyboardEvent) {
  const { ui, views, selection, details, player, edits, tagging, crating } = app;
  if (ui.modalOpen) {
    // Closing gives the focus back to the button that opened the dialog, not by Tab.
    tabbing = false;
    return; // the dialogs handle their own keys
  }
  if (e.key === 'Tab' || e.code === 'Tab') tabbing = true;
  const target = e.target as HTMLElement | null;
  const typing = isTextEntry(target);
  const action = actionFor(e);
  // Only a Ctrl/Alt combination may reach the search box from a text field.
  if (action === 'focusSearch' && /(^|\+)(Ctrl|Alt)\+/.test(bindingFor(action))) {
    e.preventDefault();
    app.searchInput?.focus();
    return;
  }
  if (typing) {
    if (e.key === 'Escape') {
      if (target === app.searchInput) views.search = '';
      target?.blur();
    }
    return;
  }
  if (e.defaultPrevented) return;
  // The menu key and Shift+F10 open the menu of the focused row.
  if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
    if (openFocusedTrackMenu(app)) e.preventDefault();
    return;
  }
  // The number keys toggle the active category's tags (the physical keys, any layout).
  const slot = tagSlotFromEvent(e);
  if (slot !== null) {
    if (!e.repeat && tagging.tagSlot(slot)) e.preventDefault();
    return;
  }
  if (e.key === 'Escape') {
    if (ui.showJobs) ui.showJobs = false;
    else if (selection.selectedIds.size > 1) selection.collapse();
    return;
  }
  if (!action || pressesControl(target, e)) return;
  tabbing = false; // a shortcut ran: Enter and Space are shortcuts again
  if (action === 'focusSearch') {
    e.preventDefault();
    app.searchInput?.focus();
    return;
  }
  // Sliders keep all their arrow keys.
  if (isArrowBinding(bindingFor(action)) && target?.matches('[role="slider"], input[type="range"]')) return;
  const duration = player.playback.durationMs;
  const filtered = views.filtered;
  const index = filtered.findIndex((t) => t?.id === selection.selectedId);
  // Rows of the library that haven't loaded yet can't be selected.
  const select = (i: number) => selection.focusRow(filtered[i]);
  switch (action) {
    case 'seekBack':
      player.seekBy(-10_000);
      break;
    case 'seekForward':
      player.seekBy(10_000);
      break;
    case 'seekBackLong':
      player.seekBy(-30_000);
      break;
    case 'seekForwardLong':
      player.seekBy(30_000);
      break;
    case 'jump25':
      if (duration) player.seekTo(duration / 4);
      break;
    case 'jump50':
      if (duration) player.seekTo(duration / 2);
      break;
    case 'jump75':
      if (duration) player.seekTo((duration * 3) / 4);
      break;
    case 'skipIntro':
      if (duration && duration > SKIP_INTRO_MS) player.seekTo(SKIP_INTRO_MS);
      break;
    case 'next':
      void player.playNext();
      break;
    case 'previous':
      void player.playPrevious();
      break;
    case 'playPause':
      void player.toggle();
      break;
    case 'selectNext':
      if (filtered.length) select(Math.min(filtered.length - 1, index + 1));
      break;
    case 'selectPrevious':
      if (filtered.length) select(Math.max(0, index - 1));
      break;
    case 'extendSelectionDown':
      selection.extendSelection(1);
      break;
    case 'extendSelectionUp':
      selection.extendSelection(-1);
      break;
    case 'selectAll':
      selection.selectAll();
      break;
    case 'nextTagCategory':
      tagging.switchTagParent(1);
      break;
    case 'previousTagCategory':
      tagging.switchTagParent(-1);
      break;
    case 'addToLastCrate':
      void crating.addToLastCrate();
      break;
    case 'removeFromCrate':
      // Not while the focus is in the sidebar: Delete there isn't about tracks.
      if (views.view.kind !== 'crate' || target?.closest('nav')) return;
      void crating.removeFromCrate();
      break;
    case 'moveTrackUp':
    case 'moveTrackDown':
      if (views.view.kind !== 'crate' || target?.closest('nav')) return;
      void crating.moveSelection(action === 'moveTrackUp' ? -1 : 1);
      break;
    case 'tapTempo':
      app.tapping.tap(null, e.timeStamp);
      break;
    case 'toggleDetails':
      if (views.view.kind === 'exports') return; // the panel is hidden
      details.detailsOpen = !details.detailsOpen;
      break;
    case 'playSelected': {
      const track = filtered[index];
      if (track) void player.play(track);
      break;
    }
    case 'editTrack': {
      const track = filtered[index];
      if (track && !track.unavailable) edits.editing = { id: track.id, cell: 'title' };
      break;
    }
  }
  e.preventDefault();
}
