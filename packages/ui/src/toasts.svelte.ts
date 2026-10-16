// Notifications shown in the bottom-right corner.
export interface ToastAction {
  label: string;
  run: () => void;
}

export interface Toast {
  id: number;
  kind: 'info' | 'success' | 'warning' | 'error';
  message: string;
  actions: ToastAction[];
  /** A new toast of the same group replaces the old one instead of stacking. */
  group?: string;
}

/** At most this many toasts show at once; the oldest goes first. */
const MAX_TOASTS = 2;

let nextId = 1;

export const toasts = $state<{ items: Toast[] }>({ items: [] });

export function notify(
  kind: Toast['kind'],
  message: string,
  actions: ToastAction[] = [],
  group?: string,
): void {
  const id = nextId++;
  const kept = toasts.items.filter((t) => !group || t.group !== group);
  toasts.items = [...kept, { id, kind, message, actions, group }].slice(-MAX_TOASTS);
  setTimeout(() => dismiss(id), kind === 'error' || kind === 'warning' ? 12_000 : 6_000);
}

export function dismiss(id: number): void {
  toasts.items = toasts.items.filter((t) => t.id !== id);
}
