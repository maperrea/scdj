// Small helpers for what a track table row shows.
import type { LocalFileSummary } from '@scdj/types';
import type { DownloadState } from './types';
import { tags } from './tags.svelte';

/** The tag ids of a row that the store knows (others were deleted or merged away), in tree order. */
export function knownTags(ids: string[]): string[] {
  return tags.sortIds(ids.filter((id) => tags.tagById(id)));
}
/** A tag in a row's chip tree: `tagged` when the track has it (not only one of its descendants). */
export interface TagNode {
  id: string;
  tagged: boolean;
  children: TagNode[];
}
/**
 * A row's tags as one chip per top-level tag, with every tagged descendant inside it:
 * `Techno › hardtech, Hard Techno › (Industrial, Schranz)`. Keeps tree order.
 */
export function tagGroups(ids: string[]): TagNode[] {
  const known = knownTags(ids);
  const on = new Set(known);
  const roots: TagNode[] = [];
  const nodes = new Map<string, TagNode>();
  const node = (id: string): TagNode => {
    let n = nodes.get(id);
    if (!n) {
      n = { id, tagged: on.has(id), children: [] };
      nodes.set(id, n);
      const parentId = tags.tagById(id)?.parentId;
      if (parentId && tags.tagById(parentId)) node(parentId).children.push(n);
      else roots.push(n);
    }
    return n;
  };
  for (const id of known) node(id);
  return roots;
}

/** The text of a chip after its top-level tag, in pieces; `dim` for a parent that isn't on the track itself. */
export interface ChipSegment {
  text: string;
  dim: boolean;
}
export function chipSegments(list: TagNode[], nested = false): ChipSegment[] {
  const out: ChipSegment[] = [];
  const paren = nested && list.length > 1;
  if (paren) out.push({ text: '(', dim: false });
  list.forEach((n, i) => {
    if (i) out.push({ text: ', ', dim: false });
    const name = tags.tagById(n.id)?.name ?? '';
    if (n.children.length) {
      out.push({ text: `${name} › `, dim: !n.tagged });
      out.push(...chipSegments(n.children, true));
    } else out.push({ text: name, dim: false });
  });
  if (paren) out.push({ text: ')', dim: false });
  return out;
}

export function tagLabel(ids: string[]): string {
  return knownTags(ids)
    .map((id) => tags.path(id))
    .join(', ');
}

export function percent(state: DownloadState): string {
  if (state.queued) return 'Queued';
  return state.total ? `${Math.floor((state.done / state.total) * 100)}%` : '…';
}

export { canGetOriginal, canSaveFile } from './downloadAll';

/** The tooltip of the "Local" badge, e.g. "Saved locally (stream copy) · M4A · lossy". */
export function localFileTitle(file: LocalFileSummary): string {
  const quality = file.lossless === true ? ' · lossless' : file.lossless === false ? ' · lossy' : '';
  const kind = file.source === 'soundcloud-stream' ? 'stream copy' : 'original';
  return `Saved locally (${kind}) · ${file.format.toUpperCase()}${quality}`;
}
