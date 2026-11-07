// Shows as many tag chips as fit in a Tags cell; the rest collapse into "+N" (in `.more`).
// Chips keep their natural width; only when not even the first one fits does it shrink (ellipsis).

const GAP = 4; // must match `.tags { gap }` in TrackCell.svelte

const fits = new WeakMap<Element, () => void>();
let observer: ResizeObserver | undefined;

function fit(node: HTMLElement) {
  const chips = Array.from(node.querySelectorAll<HTMLElement>(':scope > .chip'));
  const more = node.querySelector<HTMLElement>(':scope > .more');
  if (!more) return;
  for (const chip of chips) {
    chip.hidden = false;
    chip.classList.remove('squeezed');
  }
  more.hidden = true;
  const room = node.clientWidth;
  const widths = chips.map((chip) => chip.getBoundingClientRect().width);
  const all = widths.reduce((sum, w) => sum + w, 0) + GAP * Math.max(0, chips.length - 1);
  if (all <= room + 0.5) return;

  more.hidden = false;
  more.textContent = `+${chips.length}`;
  const moreWidth = more.getBoundingClientRect().width;
  let shown = 0;
  let used = 0;
  while (shown < chips.length && used + widths[shown] + GAP + moreWidth <= room + 0.5) {
    used += widths[shown] + GAP;
    shown++;
  }
  if (shown === 0) {
    shown = 1;
    chips[0].classList.add('squeezed');
  }
  chips.forEach((chip, i) => (chip.hidden = i >= shown));
  // A lone chip squeezed to fit hides nothing.
  more.hidden = shown === chips.length;
  more.textContent = `+${chips.length - shown}`;
}

/** Svelte action for the Tags cell; `key` changes whenever the chips' content does. */
export function fitChips(node: HTMLElement, key: string) {
  observer ??= new ResizeObserver((entries) => {
    for (const entry of entries) fits.get(entry.target)?.();
  });
  fits.set(node, () => fit(node));
  observer.observe(node);
  fit(node);
  return {
    update(next: string) {
      if (next !== key) {
        key = next;
        fit(node);
      }
    },
    destroy() {
      observer?.unobserve(node);
      fits.delete(node);
    },
  };
}
