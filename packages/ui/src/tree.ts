export interface TreeItem {
  id: string;
  parentId: string | null;
  name: string;
}

/** A flat list whose items name their parent (tags, crates and folders), as a tree. */
export class Tree<T extends TreeItem> {
  readonly byId: ReadonlyMap<string, T>;
  readonly #children = new Map<string | null, T[]>();

  constructor(items: readonly T[]) {
    this.byId = new Map(items.map((item) => [item.id, item]));
    for (const item of items) {
      // A parent that isn't known counts as top level, so no item is ever lost.
      const parent = item.parentId !== null && this.byId.has(item.parentId) ? item.parentId : null;
      const siblings = this.#children.get(parent);
      if (siblings) siblings.push(item);
      else this.#children.set(parent, [item]);
    }
  }

  /** The items directly under `parentId` (`null`: top level), in the list's order. */
  children(parentId: string | null): readonly T[] {
    return this.#children.get(parentId) ?? [];
  }

  /** The item's ancestors, top level first, then the item itself. */
  ancestry(id: string): T[] {
    const chain: T[] = [];
    let item = this.byId.get(id);
    while (item && !chain.includes(item)) {
      chain.unshift(item);
      item = item.parentId === null ? undefined : this.byId.get(item.parentId);
    }
    return chain;
  }

  /** "Techno › Hard Techno › Industrial". */
  path(id: string): string {
    return this.ancestry(id)
      .map((item) => item.name)
      .join(' › ');
  }

  /** Whether `id` is `ancestorId` or somewhere below it. */
  isInside(id: string, ancestorId: string): boolean {
    return this.ancestry(id).some((item) => item.id === ancestorId);
  }
}
