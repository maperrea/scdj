// A drag with the pointer (HTML5 drag and drop is unreliable in WebKitGTK).

/** Pointer travel (px) before a press turns into a drag, so clicks and double clicks work as usual. */
const DRAG_THRESHOLD = 5;

interface DragHandlers {
  /** The press turned into a drag (`onmove` follows). */
  onstart?: () => void;
  onmove: (e: PointerEvent) => void;
  /** Released with the drag still on (`onend` follows). */
  ondrop: () => void;
  /** The drag is over, however it ended. Not called for a press that never became one. */
  onend: () => void;
}

/**
 * Follows a press of the primary button until it is released. Escape, a lost pointer or the window
 * losing the focus cancel the drag, and so does the function returned.
 */
export function pressDrag(
  press: PointerEvent,
  { onstart, onmove, ondrop, onend }: DragHandlers,
  axis: 'x' | 'both' = 'both',
): () => void {
  if (press.button !== 0 || !press.isPrimary) return () => {};
  const listening = new AbortController();
  const options = { capture: true, signal: listening.signal };
  let dragging = false;

  function end() {
    listening.abort();
    if (dragging) onend();
    dragging = false;
  }

  function move(e: PointerEvent) {
    // The button was released somewhere we didn't hear about.
    if (!(e.buttons & 1)) return end();
    if (!dragging) {
      const dy = axis === 'x' ? 0 : e.clientY - press.clientY;
      if (Math.hypot(e.clientX - press.clientX, dy) < DRAG_THRESHOLD) return;
      dragging = true;
      window.getSelection()?.removeAllRanges();
      onstart?.();
    }
    onmove(e);
  }

  function up(e: PointerEvent) {
    if (dragging) swallowClick(true);
    if (dragging && e.type === 'pointerup' && e.button === 0) ondrop();
    end();
  }

  function key(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !dragging) return;
    e.stopPropagation();
    e.preventDefault();
    end();
    swallowClick(false);
  }

  window.addEventListener('pointermove', move, options);
  window.addEventListener('pointerup', up, options);
  window.addEventListener('pointercancel', up, options);
  window.addEventListener('keydown', key, options);
  window.addEventListener('blur', end, { signal: listening.signal });
  return end;
}

/**
 * The click that follows a drag must not select, sort or play anything. After Escape the button is
 * still down (not `released`), so the swallowing starts at its release.
 */
function swallowClick(released: boolean) {
  const armed = new AbortController();
  const disarm = () => armed.abort();
  const { signal } = armed;
  const swallow = (e: Event) => {
    e.stopPropagation();
    e.preventDefault();
  };
  const arm = () => {
    window.addEventListener('click', swallow, { capture: true, signal });
    setTimeout(disarm, 50);
  };
  if (released) return arm();
  window.addEventListener('pointerup', arm, { capture: true, once: true, signal });
  window.addEventListener('pointercancel', arm, { capture: true, once: true, signal });
  window.addEventListener('blur', disarm, { signal });
}
