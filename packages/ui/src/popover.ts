// Where a popover opens.

/** A window position: the popover's left (or right) edge, and its top. */
export type PopoverPoint = { x: number; y: number } | { right: number; y: number };

/** Just below an element, lined up with its left edge. */
export function below(el: Element): { x: number; y: number } {
  const rect = el.getBoundingClientRect();
  return { x: rect.left, y: rect.bottom + 4 };
}
