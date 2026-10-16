// The one context menu the app shows at a time (right click, the menu key, a "+" button).
import type { MenuItem } from './menuItems';

export const contextMenu = $state<{
  current: { x: number; y: number; items: MenuItem[]; keyboard: boolean } | null;
}>({ current: null });

/** Opens the menu at a window position, replacing any open one. */
export function openMenu(x: number, y: number, items: MenuItem[], keyboard = false): void {
  contextMenu.current = { x, y, items, keyboard };
}

export function closeMenu(): void {
  contextMenu.current = null;
}

/** Opens the menu under an element, with its first item highlighted (for keyboard use). */
export function openMenuAt(el: Element, items: MenuItem[]): void {
  const r = el.getBoundingClientRect();
  openMenu(r.left + Math.min(r.width / 2, 40), r.bottom - 4, items, true);
}
