// Dragging with the pointer (not HTML5 drag and drop, which is unreliable in WebKitGTK):
// tracks onto a crate in the sidebar, tracks within a crate to reorder it, and crates or
// folders onto a folder. A press only becomes a drag after a few pixels of travel, so
// clicks, double clicks and the cell editor work as before. Targets are found with
// `document.elementFromPoint` and these attributes: `data-drop-crate` (+ `data-drop-kind`
// `crate`/`folder`, `data-collapsed`) on sidebar entries, `data-drop-root` on the Crates
// heading, and `data-reorder-list` around the track table (its viewport has
// `data-virtual-viewport`).
import type { CrateDto, TrackRow } from '@scdj/types';
import { crates } from '../crates.svelte';
import { notify } from '../toasts.svelte';
import { trackTable } from '../trackTable.svelte';
import type { AppState } from './appState.svelte';

/** Pointer travel (px) before a press turns into a drag. */
const DRAG_THRESHOLD = 5;
/** Where hovering a collapsed folder opens it. */
const EXPAND_AFTER_MS = 600;
/** The track table's row height, to find the row boundary under the pointer. */
const ROW_HEIGHT = 44;
/** How close to the list's top or bottom edge (px) it starts scrolling while dragging. */
const SCROLL_EDGE = 44;

export type DragPayload =
  | {
      kind: 'tracks';
      rows: TrackRow[];
      /** The crate the rows are dragged out of (set when it is the one shown). */
      fromCrate: string | null;
    }
  | { kind: 'crate'; id: string; name: string };

export type DropTarget =
  | { kind: 'crate'; id: string }
  | { kind: 'folder'; id: string }
  | { kind: 'root' }
  | { kind: 'reorder'; before: number | null }
  /** Over the crate's list while a column sort is on: a drop explains instead. */
  | { kind: 'sorted' };

interface Press {
  x: number;
  y: number;
  make: () => DragPayload | null;
}

export class Drag {
  /** What is being dragged (set once the press turned into a drag). */
  payload = $state.raw<DragPayload | null>(null);
  target = $state.raw<DropTarget | null>(null);
  x = $state(0);
  y = $state(0);
  /** The drop line of a reorder, in window coordinates. */
  line = $state.raw<{ left: number; top: number; width: number } | null>(null);
  label = $derived.by(() => {
    const p = this.payload;
    if (!p) return '';
    if (p.kind === 'crate') return p.name;
    return p.rows.length === 1 ? p.rows[0].title : `${p.rows.length} tracks`;
  });
  #press: Press | null = null;
  #cancelled = false;
  #hover: { id: string; timer: ReturnType<typeof setTimeout> } | null = null;
  #scroller: ReturnType<typeof setInterval> | undefined;
  readonly #app: AppState;

  constructor(app: AppState) {
    this.#app = app;
  }

  /** A press on a track row: its rows are the selection if it is in it, else just that row. */
  pressRow(e: PointerEvent, track: TrackRow) {
    this.#start(e, () => {
      const { selection, views } = this.#app;
      const ids = selection.selectedIds;
      const rows = ids.has(track.id)
        ? views.filtered.filter((t): t is TrackRow => !!t && ids.has(t.id))
        : [track];
      const view = views.view;
      return { kind: 'tracks', rows, fromCrate: view.kind === 'crate' ? view.id : null };
    });
  }

  /** A press on a crate or folder in the sidebar. */
  pressCrate(e: PointerEvent, item: CrateDto) {
    this.#start(e, () => ({ kind: 'crate', id: item.id, name: item.name }));
  }

  #start(e: PointerEvent, make: () => DragPayload | null) {
    if (e.button !== 0 || !e.isPrimary) return;
    if ((e.target as Element | null)?.closest('input, textarea, select, [contenteditable="true"]')) return;
    this.#end();
    this.#press = { x: e.clientX, y: e.clientY, make };
    this.#cancelled = false;
    window.addEventListener('pointermove', this.#onMove, true);
    window.addEventListener('pointerup', this.#onUp, true);
    window.addEventListener('pointercancel', this.#onUp, true);
    window.addEventListener('keydown', this.#onKey, true);
    window.addEventListener('blur', this.#onBlur);
  }

  readonly #onMove = (e: PointerEvent) => {
    const press = this.#press;
    if (!press || this.#cancelled) return;
    // The button was released somewhere we didn't hear about: no drag.
    if (!(e.buttons & 1)) {
      this.#end();
      return;
    }
    if (!this.payload) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < DRAG_THRESHOLD) return;
      const payload = press.make();
      if (!payload) {
        this.#end();
        return;
      }
      this.payload = payload;
      document.body.classList.add('drag-active');
      window.getSelection()?.removeAllRanges();
      clearInterval(this.#scroller);
      this.#scroller = setInterval(() => this.#autoScroll(), 16);
    }
    this.x = e.clientX;
    this.y = e.clientY;
    if (!this.#cancelled) this.#aim();
  };

  readonly #onUp = (e: PointerEvent) => {
    const dragged = !!this.payload;
    const drop = dragged && !this.#cancelled && e.type === 'pointerup' && e.button === 0;
    const target = this.target;
    const payload = this.payload;
    this.#end();
    if (!dragged) return;
    this.#swallowClick(false);
    if (drop && target && payload) this.#drop(payload, target);
  };

  /** The window lost focus (alt-tab): the drag is over, and nothing is left armed. */
  readonly #onBlur = () => {
    this.#end();
    this.#disarm?.();
  };
  #disarm: (() => void) | null = null;

  readonly #onKey = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || !this.payload) return;
    e.stopPropagation();
    e.preventDefault();
    // Over for good: the release that follows does nothing (and its click is swallowed).
    this.#end();
    this.#cancelled = true;
    this.#swallowClick(true);
  };

  /**
   * The click that follows a drag must not select, play or edit anything. After an Escape
   * the button is still down, so the swallowing starts at its release.
   */
  #swallowClick(afterRelease: boolean) {
    const swallow = (c: Event) => {
      c.stopPropagation();
      c.preventDefault();
    };
    const disarm = () => {
      window.removeEventListener('pointerup', arm, true);
      window.removeEventListener('pointercancel', arm, true);
      window.removeEventListener('click', swallow, true);
      if (this.#disarm === disarm) this.#disarm = null;
    };
    const arm = () => {
      window.removeEventListener('pointerup', arm, true);
      window.removeEventListener('pointercancel', arm, true);
      window.addEventListener('click', swallow, true);
      setTimeout(disarm, 50);
    };
    this.#disarm?.();
    this.#disarm = disarm;
    if (afterRelease) {
      window.addEventListener('pointerup', arm, true);
      window.addEventListener('pointercancel', arm, true);
    } else arm();
  }

  #end() {
    window.removeEventListener('pointermove', this.#onMove, true);
    window.removeEventListener('pointerup', this.#onUp, true);
    window.removeEventListener('pointercancel', this.#onUp, true);
    window.removeEventListener('keydown', this.#onKey, true);
    window.removeEventListener('blur', this.#onBlur);
    clearInterval(this.#scroller);
    this.#scroller = undefined;
    this.#clearHover();
    document.body.classList.remove('drag-active');
    this.#press = null;
    this.payload = null;
    this.target = null;
    this.line = null;
  }

  #clearHover() {
    if (this.#hover) clearTimeout(this.#hover.timer);
    this.#hover = null;
  }

  /** The folder hovered for a while opens. */
  #hoverFolder(id: string | null, collapsed: boolean) {
    if (this.#hover?.id === id) return;
    this.#clearHover();
    if (!id || !collapsed) return;
    const { ui } = this.#app;
    const timer = setTimeout(() => {
      this.#hover = null;
      ui.collapseSidebar(ui.sidebarCollapsed.filter((k) => k !== `crate:${id}`));
    }, EXPAND_AFTER_MS);
    this.#hover = { id, timer };
  }

  /** Finds what is under the pointer. */
  #aim() {
    const payload = this.payload;
    if (!payload) return;
    this.line = null;
    this.target = null;
    const el = document.elementFromPoint(this.x, this.y);
    const entry = el?.closest<HTMLElement>('[data-drop-crate]');
    if (entry) {
      const id = entry.dataset.dropCrate!;
      const folder = entry.dataset.dropKind === 'folder';
      this.#hoverFolder(folder ? id : null, entry.dataset.collapsed === 'true');
      if (payload.kind === 'tracks') {
        if (!folder) this.target = { kind: 'crate', id };
      } else if (folder && !crates.isInside(id, payload.id)) {
        this.target = { kind: 'folder', id };
      }
      return;
    }
    this.#hoverFolder(null, false);
    if (payload.kind === 'crate') {
      if (el?.closest('[data-drop-root]')) this.target = { kind: 'root' };
      return;
    }
    this.#aimList(payload);
  }

  #viewport(): HTMLElement | null {
    return document.querySelector<HTMLElement>('[data-reorder-list] [data-virtual-viewport]');
  }

  /** Reordering: the row boundary under the pointer in the crate's list. */
  #aimList(payload: Extract<DragPayload, { kind: 'tracks' }>) {
    const { views } = this.#app;
    const view = views.view;
    const viewport = this.#viewport();
    if (!viewport || !payload.fromCrate || view.kind !== 'crate' || view.id !== payload.fromCrate) return;
    const r = viewport.getBoundingClientRect();
    if (this.x < r.left || this.x > r.right || this.y < r.top || this.y > r.bottom) return;
    if (trackTable.sort) {
      this.target = { kind: 'sorted' };
      return;
    }
    const list = views.filtered;
    const boundary = Math.min(
      list.length,
      Math.max(0, Math.round((this.y - r.top + viewport.scrollTop) / ROW_HEIGHT)),
    );
    const moved = new Set(payload.rows.map((t) => t.id));
    let at = boundary;
    while (at < list.length && list[at] && moved.has(list[at]!.id)) at++;
    // Below the last visible row: right after it in the whole crate, not the crate's end.
    const before =
      at < list.length
        ? list[at]!.id
        : this.#app.crating.successorInCrate(list[list.length - 1]?.id ?? -1, moved);
    this.target = { kind: 'reorder', before };
    const top = r.top + boundary * ROW_HEIGHT - viewport.scrollTop;
    this.line = {
      left: r.left + 6,
      top: Math.min(r.bottom - 1, Math.max(r.top, top)),
      width: viewport.clientWidth - 12,
    };
  }

  /** Scrolls the crate's list while the pointer is near its top or bottom edge. */
  #autoScroll() {
    const payload = this.payload;
    if (!payload || payload.kind !== 'tracks' || !payload.fromCrate || this.#cancelled) return;
    const viewport = this.#viewport();
    if (!viewport) return;
    const r = viewport.getBoundingClientRect();
    if (this.x < r.left || this.x > r.right) return;
    let speed = 0;
    if (this.y < r.top + SCROLL_EDGE && this.y >= r.top - SCROLL_EDGE) {
      speed = -Math.ceil(((r.top + SCROLL_EDGE - this.y) / SCROLL_EDGE) * 14);
    } else if (this.y > r.bottom - SCROLL_EDGE && this.y <= r.bottom + SCROLL_EDGE) {
      speed = Math.ceil(((this.y - (r.bottom - SCROLL_EDGE)) / SCROLL_EDGE) * 14);
    }
    if (speed === 0) return;
    const before = viewport.scrollTop;
    viewport.scrollTop += speed;
    if (viewport.scrollTop !== before) this.#aim();
  }

  #drop(payload: DragPayload, target: DropTarget) {
    const { crating } = this.#app;
    if (target.kind === 'crate' && payload.kind === 'tracks')
      void crating.addToCrate(target.id, payload.rows);
    else if (target.kind === 'reorder' && payload.kind === 'tracks') {
      void crating.moveInCrate(
        payload.rows.map((t) => t.id),
        target.before,
      );
    } else if (target.kind === 'sorted') notify('info', 'Clear the sort to reorder the crate', [], 'crate');
    else if (target.kind === 'folder' && payload.kind === 'crate')
      void crating.moveItem(payload.id, target.id);
    else if (target.kind === 'root' && payload.kind === 'crate') void crating.moveItem(payload.id, null);
  }
}
