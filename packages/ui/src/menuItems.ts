// What a context menu is made of.
export interface MenuAction {
  label: string;
  /** The key bound to it, shown on the right. */
  hint?: string;
  disabled?: boolean;
  danger?: boolean;
  /** Runs when picked (the menu closes first). */
  onselect?: () => void;
  /** A submenu. */
  items?: MenuItem[];
  /** Asks first, inside the menu: the question, then a Delete/Cancel pair. */
  confirm?: { message: string; label: string };
}

export type MenuItem = MenuAction | { separator: true };

export const isSeparator = (item: MenuItem): item is { separator: true } => 'separator' in item;
