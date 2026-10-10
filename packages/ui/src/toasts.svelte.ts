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
}

let nextId = 1;

export const toasts = $state<{ items: Toast[] }>({ items: [] });

export function notify(kind: Toast['kind'], message: string, actions: ToastAction[] = []): void {
  const id = nextId++;
  toasts.items.push({ id, kind, message, actions });
  setTimeout(() => dismiss(id), kind === 'error' || kind === 'warning' ? 12_000 : 6_000);
}

export function dismiss(id: number): void {
  toasts.items = toasts.items.filter((t) => t.id !== id);
}
