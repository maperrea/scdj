// The order of the library table's movable columns. Stored as the user's full order; ids it
// doesn't know are ignored, and columns missing from it (added in a later version) take
// their default place next to their default neighbours.

/** `stored` merged with `defaults`: every default id once, the stored order first. */
export function mergeOrder(stored: readonly string[], defaults: readonly string[]): string[] {
  const known = new Set(defaults);
  const result: string[] = [];
  for (const id of stored) if (known.has(id) && !result.includes(id)) result.push(id);
  // In default order, so the neighbour before a missing id is already in the result.
  defaults.forEach((id, i) => {
    if (result.includes(id)) return;
    const previous = i > 0 ? result.indexOf(defaults[i - 1]!) : -1;
    result.splice(previous + 1, 0, id);
  });
  return result;
}

/** `order` with `id` moved before `beforeId` (`null`: after the last of `among` other than `id`). */
export function moveInOrder(
  order: readonly string[],
  id: string,
  beforeId: string | null,
  among: readonly string[],
): string[] {
  const rest = order.filter((c) => c !== id);
  let index = rest.length;
  if (beforeId !== null) index = rest.indexOf(beforeId);
  else {
    const last = [...among].reverse().find((c) => c !== id && rest.includes(c));
    if (last !== undefined) index = rest.indexOf(last) + 1;
  }
  if (index < 0) return [...order];
  rest.splice(index, 0, id);
  return rest;
}

/** Whether dropping `id` before `beforeId` among the shown columns leaves them as they are. */
export function isNoopMove(shown: readonly string[], id: string, beforeId: string | null): boolean {
  const index = shown.indexOf(id);
  if (index < 0) return true;
  return beforeId === null ? index === shown.length - 1 : beforeId === id || beforeId === shown[index + 1];
}
