// Keyboard shortcuts: the actions, their default keys, and the user's overrides.
//
// A binding is a string: modifiers in the order `Ctrl+`, `Alt+`, `Shift+`, then the key
// (`KeyboardEvent.key`, single characters lower-cased, the space bar as `Space`). `Ctrl`
// also matches Cmd. `Shift+` is written only for named keys (`Shift+ArrowRight`) and
// letters; for other characters (digits, symbols) the character itself implies it.
// Capturing (the settings dialog) and matching (App) both go through `bindingFromEvent`.

export type ActionId =
  | 'seekBack'
  | 'seekForward'
  | 'seekBackLong'
  | 'seekForwardLong'
  | 'jump25'
  | 'jump50'
  | 'jump75'
  | 'skipIntro'
  | 'next'
  | 'previous'
  | 'playPause'
  | 'selectNext'
  | 'selectPrevious'
  | 'extendSelectionDown'
  | 'extendSelectionUp'
  | 'selectAll'
  | 'playSelected'
  | 'toggleDetails'
  | 'tapTempo'
  | 'editTrack'
  | 'focusSearch'
  | 'nextTagCategory'
  | 'previousTagCategory'
  | 'addToLastCrate'
  | 'removeFromCrate'
  | 'moveTrackUp'
  | 'moveTrackDown';

export interface Action {
  id: ActionId;
  label: string;
  group: string;
  default: string;
  /** `false`: holding the key doesn't repeat the action. */
  repeat?: boolean;
}

export const ACTIONS: Action[] = [
  { id: 'seekBack', label: 'Jump back 10 s', group: 'Previewing', default: 'ArrowLeft' },
  { id: 'seekForward', label: 'Jump forward 10 s', group: 'Previewing', default: 'ArrowRight' },
  { id: 'seekBackLong', label: 'Jump back 30 s', group: 'Previewing', default: 'Shift+ArrowLeft' },
  { id: 'seekForwardLong', label: 'Jump forward 30 s', group: 'Previewing', default: 'Shift+ArrowRight' },
  { id: 'jump25', label: 'Jump to 25 %', group: 'Previewing', default: 'q' },
  { id: 'jump50', label: 'Jump to 50 %', group: 'Previewing', default: 'w' },
  { id: 'jump75', label: 'Jump to 75 %', group: 'Previewing', default: 'e' },
  { id: 'skipIntro', label: 'Skip intro (to 1:00)', group: 'Previewing', default: 's' },
  { id: 'next', label: 'Next track', group: 'Previewing', default: 'n', repeat: false },
  { id: 'previous', label: 'Previous track', group: 'Previewing', default: 'p', repeat: false },
  { id: 'playPause', label: 'Play / pause', group: 'Playback & library', default: 'Space' },
  { id: 'selectNext', label: 'Select next track', group: 'Playback & library', default: 'ArrowDown' },
  { id: 'selectPrevious', label: 'Select previous track', group: 'Playback & library', default: 'ArrowUp' },
  {
    id: 'extendSelectionDown',
    label: 'Extend selection down',
    group: 'Playback & library',
    default: 'Shift+ArrowDown',
  },
  {
    id: 'extendSelectionUp',
    label: 'Extend selection up',
    group: 'Playback & library',
    default: 'Shift+ArrowUp',
  },
  { id: 'selectAll', label: 'Select all tracks', group: 'Playback & library', default: 'Ctrl+a' },
  { id: 'playSelected', label: 'Play selected track', group: 'Playback & library', default: 'Enter' },
  { id: 'toggleDetails', label: 'Show / hide track details', group: 'Playback & library', default: 'i' },
  {
    id: 'tapTempo',
    label: 'Tap tempo',
    group: 'Playback & library',
    default: 't',
    repeat: false,
  },
  {
    id: 'editTrack',
    label: 'Edit the selected track',
    group: 'Playback & library',
    default: 'F2',
    repeat: false,
  },
  { id: 'focusSearch', label: 'Search', group: 'Playback & library', default: 'Ctrl+f' },
  { id: 'nextTagCategory', label: 'Next parent tag', group: 'Tagging', default: 'c', repeat: false },
  {
    id: 'previousTagCategory',
    label: 'Previous parent tag',
    group: 'Tagging',
    default: 'Shift+c',
    repeat: false,
  },
  { id: 'addToLastCrate', label: 'Add to the last-used crate', group: 'Crates', default: 'a', repeat: false },
  {
    id: 'removeFromCrate',
    label: 'Remove from this crate',
    group: 'Crates',
    default: 'Delete',
    repeat: false,
  },
  { id: 'moveTrackUp', label: 'Move up in the crate', group: 'Crates', default: 'Alt+ArrowUp' },
  { id: 'moveTrackDown', label: 'Move down in the crate', group: 'Crates', default: 'Alt+ArrowDown' },
];

/** Keys that keep their fixed meaning (closing, moving focus). */
const RESERVED = new Set(['Escape', 'Tab', 'Shift+Tab']);

const MODIFIER_KEYS = new Set([
  'Control',
  'Shift',
  'Alt',
  'Meta',
  'AltGraph',
  'CapsLock',
  'NumLock',
  'ScrollLock',
  'Fn',
  'FnLock',
  'Hyper',
  'Super',
  'OS',
  'Symbol',
  'SymbolLock',
]);

/** Keys that produce no usable binding (dead keys, input-method composition). */
const UNUSABLE_KEYS = new Set(['Dead', 'Unidentified', 'Process']);

/** Whether a key is a bare modifier (pressing it alone does nothing). */
export function isModifierKey(key: string): boolean {
  return MODIFIER_KEYS.has(key);
}

export const keybindings = $state({ overrides: {} as Record<string, string> });

export function setOverrides(map: Record<string, string> | undefined): void {
  keybindings.overrides = { ...(map ?? {}) };
}

/**
 * The key bound to an action: the override, else the default; `""` when unbound. A default
 * that another action's override has taken is `""` too, so no two actions share a key.
 */
export function bindingFor(id: ActionId, overrides: Record<string, string> = keybindings.overrides): string {
  const override = overrides[id];
  if (override !== undefined) return override;
  const fallback = ACTIONS.find((a) => a.id === id)?.default ?? '';
  if (fallback && ACTIONS.some((a) => a.id !== id && overrides[a.id] === fallback)) return '';
  return fallback;
}

/** The binding a key press makes; `null` for a bare modifier or an unusable key. */
export function bindingFromEvent(e: KeyboardEvent): string | null {
  if (e.isComposing || MODIFIER_KEYS.has(e.key) || UNUSABLE_KEYS.has(e.key)) return null;
  const key = e.key === ' ' ? 'Space' : e.key.length === 1 ? e.key.toLowerCase() : e.key;
  const isLetter = key.length === 1 && key.toLowerCase() !== key.toUpperCase();
  let out = '';
  if (e.ctrlKey || e.metaKey) out += 'Ctrl+';
  if (e.altKey) out += 'Alt+';
  if (e.shiftKey && (key.length > 1 || isLetter)) out += 'Shift+';
  return out + key;
}

export function isReserved(binding: string): boolean {
  return RESERVED.has(binding);
}

/**
 * The tag slot (1-9) a key press stands for: the physical digit key (also on the numpad,
 * with or without Shift), so it is the same on AZERTY and QWERTY. The one exception to
 * matching typed characters. Reserved: no action can be bound to these keys.
 */
export function tagSlotFromEvent(e: KeyboardEvent): number | null {
  if (e.ctrlKey || e.altKey || e.metaKey || e.isComposing) return null;
  const match = /^(?:Digit|Numpad)([1-9])$/.exec(e.code);
  return match ? Number(match[1]) : null;
}

/** The action a key press triggers, if any. */
export function actionFor(e: KeyboardEvent): ActionId | null {
  const binding = bindingFromEvent(e);
  if (!binding) return null;
  const find = (b: string) => {
    for (const action of ACTIONS) {
      if (bindingFor(action.id) !== b) continue;
      if (action.repeat === false && e.repeat) return null;
      return action.id;
    }
    return null;
  };
  const exact = find(binding);
  if (exact) return exact;
  // Shift+letter, Shift+Space and Shift+Enter still trigger the plain key's action
  // (not arrows: Shift+Arrow is an action of its own).
  const parts = binding.split('+');
  const key = parts.pop() ?? '';
  const loose = key.length === 1 || key === 'Space' || key === 'Enter';
  if (!e.shiftKey || !loose || parts[parts.length - 1] !== 'Shift') return null;
  parts.pop();
  return find([...parts, key].join('+'));
}

/** Whether a binding's key part is an arrow key (sliders keep those). */
export function isArrowBinding(binding: string): boolean {
  return binding.split('+').pop()?.startsWith('Arrow') ?? false;
}

const SYMBOLS: Record<string, string> = {
  ArrowLeft: '←',
  ArrowRight: '→',
  ArrowUp: '↑',
  ArrowDown: '↓',
};

/** A binding as shown to the user. */
export function formatBinding(binding: string): string {
  if (!binding) return '—';
  const parts = binding.split('+');
  const key = parts.pop() ?? '';
  const shown = SYMBOLS[key] ?? (key.length === 1 ? key.toUpperCase() : key);
  return [...parts, shown].join('+');
}

/** A label with the key bound to an action, if there is one: "Next (N)". */
export function hotkeyTitle(label: string, id: ActionId): string {
  const key = bindingFor(id);
  return key ? `${label} (${formatBinding(key)})` : label;
}

/**
 * The overrides after giving `id` the key `binding` (`""` unbinds). Another action that
 * had that key loses it, so no two actions share a key. Overrides equal to the default
 * are dropped. `displaced` is the action that lost the key, if any.
 */
export function withBinding(
  overrides: Record<string, string>,
  id: ActionId,
  binding: string,
): { overrides: Record<string, string>; displaced: Action | null } {
  const next = { ...overrides };
  let displaced: Action | null = null;
  if (binding) {
    displaced = ACTIONS.find((a) => a.id !== id && bindingFor(a.id, next) === binding) ?? null;
    if (displaced) next[displaced.id] = '';
  }
  next[id] = binding;
  for (const action of ACTIONS) {
    if (next[action.id] === action.default) delete next[action.id];
  }
  return { overrides: next, displaced };
}
