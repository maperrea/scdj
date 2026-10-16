// Keeping the play queue in step with a crate that was reordered or lost tracks.

/**
 * Where the queue is after its list became `newIds`. The playing track keeps its place
 * wherever it went. If it was removed, the queue sits just before the first track that
 * came after it in the old queue and is still there, so "next" plays that one (the last
 * position when none is left).
 */
export function syncedIndex(
  oldIds: readonly number[],
  oldIndex: number,
  currentId: number | null,
  newIds: readonly number[],
): number {
  const at = new Map(newIds.map((id, i) => [id, i]));
  if (currentId !== null) {
    const found = at.get(currentId);
    if (found !== undefined) return found;
  }
  for (let i = Math.max(0, oldIndex + 1); i < oldIds.length; i++) {
    const found = at.get(oldIds[i]);
    if (found !== undefined) return found - 1;
  }
  return newIds.length - 1;
}
