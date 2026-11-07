// Keeps rows listed while an edit would make them drop out of a filtered list.

/**
 * Keeps the rows that passed the filters listed while they are edited (untagging a row under
 * the tag filter, or changing its BPM under the BPM filter, must not make it vanish under the
 * cursor), like the paged lists do: the passing rows are remembered until `key` changes
 * (another filter, list, or reload).
 */
export class FilterSnapshot {
  #key: string | null = null;
  #passed = new Set<number>();

  /** `active`: whether any filter limits the list; `matches`: whether a row passes all of them. */
  apply<T extends { id: number }>(
    rows: T[],
    active: boolean,
    key: string,
    matches: (row: T) => boolean,
  ): T[] {
    if (!active) {
      this.#key = null;
      return rows;
    }
    if (key !== this.#key) {
      this.#key = key;
      this.#passed = new Set(rows.filter(matches).map((t) => t.id));
    }
    return rows.filter((t) => this.#passed.has(t.id) || matches(t));
  }
}
