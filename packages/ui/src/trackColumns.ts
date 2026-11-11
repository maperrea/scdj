// The library table's movable columns (#, artwork and the actions cell stay where they are),
// how a column is sorted, and the helpers to show and sort the user's own fields.
import type { SortColumn, TrackFieldDto, TrackRow, TrackSortDto } from '@scdj/types';
import type { EditCell } from './types';

export type ColumnId =
  | 'title'
  | 'bpm'
  | 'key'
  | 'energy'
  | 'rating'
  | 'color'
  | 'genre'
  | 'tags'
  | 'time'
  | 'plays'
  | 'lastPlayed'
  | 'liked'
  | 'comment'
  | 'posted';

export interface ColumnDef {
  id: ColumnId;
  label: string;
  /** Default width in px. */
  width: number;
  /** Narrowest width in px. */
  min: number;
  defaultVisible: boolean;
  /** What it sorts by; none for a column that isn't sortable. */
  sort?: SortColumn;
  /** The first click on its header sorts largest (or newest) first. */
  firstDescending?: boolean;
  right?: boolean;
  /** No resize grip: the title takes the free space, the posted date has a set width. */
  fixed?: boolean;
}

/**
 * In their default order. The title is always shown; the posted date only in the feed
 * (the views force it, see `forcedColumns`).
 */
export const COLUMNS: ColumnDef[] = [
  { id: 'title', label: 'Title', width: 200, min: 200, defaultVisible: true, fixed: true },
  { id: 'bpm', label: 'BPM', width: 64, min: 44, defaultVisible: true, sort: 'bpm', right: true },
  { id: 'key', label: 'Key', width: 56, min: 40, defaultVisible: true, sort: 'key' },
  {
    id: 'energy',
    label: 'Energy',
    width: 64,
    min: 48,
    defaultVisible: true,
    sort: 'energy',
    firstDescending: true,
  },
  {
    id: 'rating',
    label: 'Rating',
    width: 100,
    min: 90,
    defaultVisible: true,
    sort: 'rating',
    firstDescending: true,
  },
  { id: 'color', label: 'Colour', width: 56, min: 44, defaultVisible: true, sort: 'color' },
  { id: 'genre', label: 'Genre', width: 140, min: 60, defaultVisible: true, sort: 'genre' },
  { id: 'tags', label: 'Tags', width: 190, min: 80, defaultVisible: true },
  { id: 'time', label: 'Time', width: 64, min: 50, defaultVisible: true, sort: 'duration', right: true },
  {
    id: 'plays',
    label: 'Plays',
    width: 56,
    min: 44,
    defaultVisible: false,
    sort: 'playCount',
    firstDescending: true,
    right: true,
  },
  {
    id: 'lastPlayed',
    label: 'Last played',
    width: 100,
    min: 80,
    defaultVisible: false,
    sort: 'lastPlayed',
    firstDescending: true,
  },
  {
    id: 'liked',
    label: 'Liked',
    width: 100,
    min: 80,
    defaultVisible: false,
    sort: 'liked',
    firstDescending: true,
  },
  { id: 'comment', label: 'Comment', width: 200, min: 60, defaultVisible: false, sort: 'comment' },
  { id: 'posted', label: 'Posted', width: 92, min: 92, defaultVisible: false, fixed: true },
];

/** The gap (px) between the cells of a table row. */
export const COLUMN_GAP = 10;

export const DEFAULT_ORDER: ColumnId[] = COLUMNS.map((c) => c.id);

export const COLUMN_BY_ID = new Map(COLUMNS.map((c) => [c.id, c]));

/** The title and artist lines share the title column but sort on their own. */
export const TITLE_SORTS: { sort: SortColumn; label: string }[] = [
  { sort: 'title', label: 'Title' },
  { sort: 'artist', label: 'Artist' },
];

const DESCENDING_FIRST = new Set<SortColumn>(['rating', 'energy', 'playCount', 'lastPlayed', 'liked']);

/** The sort a click on a header gives: ascending (or descending for ratings, plays, dates), flipped, then none. */
export function nextSort(current: TrackSortDto | null, column: SortColumn): TrackSortDto | null {
  const first = DESCENDING_FIRST.has(column);
  if (current?.column !== column) return { column, descending: first };
  if (current.descending === first) return { column, descending: !first };
  return null;
}

/** Identifies a sort, e.g. for list keys. */
export function sortKey(sort: TrackSortDto | null): string {
  return sort ? `${sort.column}:${sort.descending ? 'desc' : 'asc'}` : '';
}

// ---- Camelot keys ----

const MINOR_NAMES = ['Abm', 'Ebm', 'Bbm', 'Fm', 'Cm', 'Gm', 'Dm', 'Am', 'Em', 'Bm', 'F#m', 'C#m'];
const MAJOR_NAMES = ['B', 'F#', 'Db', 'Ab', 'Eb', 'Bb', 'F', 'C', 'G', 'D', 'A', 'E'];

/** "8A" → "Am" (the same names as `scdj_core::music_key::musical_name`). */
export function musicalName(camelot: string | null | undefined): string | null {
  const match = /^(\d{1,2})([AB])$/.exec(camelot ?? '');
  if (!match) return null;
  const index = Number(match[1]) - 1;
  return (match[2] === 'A' ? MINOR_NAMES : MAJOR_NAMES)[index] ?? null;
}

/** A key in the chosen notation: the Camelot code, or its musical name (the code if it has none). */
export function formatKey(camelot: string, notation: 'camelot' | 'musical'): string {
  return notation === 'musical' ? (musicalName(camelot) ?? camelot) : camelot;
}

/** Both names of a key for a tooltip: "8A · Am". */
export function keyTitle(camelot: string): string {
  const name = musicalName(camelot);
  return name ? `${camelot} · ${name}` : camelot;
}

// ---- Showing values ----

/** 128 → "128", 127.5 → "127.5", 127.46 → "127.5". */
export function formatBpm(bpm: number): string {
  return Number.isInteger(bpm) ? String(bpm) : bpm.toFixed(1);
}

/** The BPM a row shows: the user's, else SoundCloud's. */
export function effectiveBpm(track: TrackRow): number | null {
  return track.bpm ?? track.scBpm ?? null;
}

// ---- Sorting in the UI (lists that aren't paged from the library) ----

/** `null`/`''` for an empty value (it sorts last in both directions). */
type SortValue = string | number | null;

function keyRank(key: string | null): number | null {
  const match = /^(\d{1,2})([AB])$/.exec(key ?? '');
  return match ? Number(match[1]) * 2 + (match[2] === 'B' ? 1 : 0) : null;
}

function sortValue(track: TrackRow, column: SortColumn): SortValue {
  switch (column) {
    case 'title':
      return track.title.toLowerCase() || null;
    case 'artist':
      return track.artist.toLowerCase() || null;
    case 'bpm':
      return effectiveBpm(track) || null;
    case 'key':
      return keyRank(track.key);
    case 'energy':
      return track.energy;
    case 'rating':
      return track.rating;
    case 'color':
      return track.color || null;
    case 'genre':
      return track.genre?.trim().toLowerCase() || null;
    case 'duration':
      return track.durationMs || null;
    case 'playCount':
      return track.playCount || null;
    case 'lastPlayed':
      return track.lastPlayedAt;
    case 'liked':
      return track.likedAt || null;
    case 'comment':
      return track.comment?.toLowerCase() || null;
  }
}

/**
 * The rows in the order of `sort`, like the library's own sort: empty values last in both
 * directions, equal values keep their order in the list.
 */
export function sortTracks<T extends TrackRow | null>(rows: T[], sort: TrackSortDto | null): T[] {
  if (!sort) return rows;
  const direction = sort.descending ? -1 : 1;
  const keyed = rows.map((row, index) => ({
    row,
    index,
    value: row ? sortValue(row, sort.column) : null,
  }));
  keyed.sort((a, b) => {
    if (a.value === null || b.value === null) {
      return a.value === b.value ? a.index - b.index : a.value === null ? 1 : -1;
    }
    const order =
      typeof a.value === 'string' && typeof b.value === 'string'
        ? a.value.localeCompare(b.value)
        : Number(a.value) - Number(b.value);
    return order * direction || a.index - b.index;
  });
  return keyed.map((k) => k.row);
}

/**
 * Sorts a list in the UI, and keeps the order while the same tracks are listed: an edit
 * changes a row in place without moving it (it moves the next time the list or the sort
 * is loaded), like the library's paged lists.
 */
export class StableSorter {
  #key: string | null = null;
  #version: string | null = null;
  #sourceIds: number[] = [];
  #sortedIds: number[] = [];

  /** `version` changes when another list is shown or it was loaded again: then the rows are sorted anew. */
  apply(rows: TrackRow[], sort: TrackSortDto | null, version: string): TrackRow[] {
    if (!sort) return rows;
    const key = sortKey(sort);
    const ids = rows.map((t) => t.id);
    if (
      version === this.#version &&
      key === this.#key &&
      ids.length === this.#sourceIds.length &&
      ids.every((id, i) => id === this.#sourceIds[i])
    ) {
      const byId = new Map(rows.map((t) => [t.id, t]));
      return this.#sortedIds.map((id) => byId.get(id)!);
    }
    const sorted = sortTracks(rows, sort);
    this.#key = key;
    this.#version = version;
    this.#sourceIds = ids;
    this.#sortedIds = sorted.map((t) => t.id);
    return sorted;
  }
}

// ---- Colours ----

/** The colours the colour cell offers. */
export const COLOR_CHOICES: { name: string; value: string }[] = [
  { name: 'Pink', value: '#e8467c' },
  { name: 'Red', value: '#e5484d' },
  { name: 'Orange', value: '#f76b15' },
  { name: 'Yellow', value: '#f5d90a' },
  { name: 'Green', value: '#30a46c' },
  { name: 'Aqua', value: '#12a594' },
  { name: 'Blue', value: '#3e63dd' },
  { name: 'Purple', value: '#8e4ec6' },
];

// ---- Editing cells ----

/** The edit cells a column holds, left to right (the title column holds title and artist). */
export const EDIT_CELLS: Partial<Record<ColumnId, EditCell[]>> = {
  title: ['title', 'artist'],
  bpm: ['bpm'],
  key: ['key'],
  energy: ['energy'],
  comment: ['comment'],
};

/** What an editor starts with. */
export function editValue(track: TrackRow, cell: EditCell): string {
  switch (cell) {
    case 'title':
      return track.title;
    case 'artist':
      return track.artist;
    case 'bpm': {
      const bpm = effectiveBpm(track);
      // What is stored, up to two decimals.
      return bpm ? String(Math.round(bpm * 100) / 100) : '';
    }
    case 'key':
      return track.key ?? '';
    case 'energy':
      return track.energy === null ? '' : String(track.energy);
    case 'comment':
      return track.comment ?? '';
  }
}

/**
 * The change an edited text makes, `null` when it changes nothing, or an error to show.
 * An empty text clears the value (a title or artist goes back to SoundCloud's). The
 * backend turns a key typed as a name (`Am`) into its Camelot code and checks the ranges.
 */
export function parseEdit(
  track: TrackRow,
  cell: EditCell,
  text: string,
): { field: TrackFieldDto } | { error: string } | null {
  const value = text.trim();
  // A BPM is compared as a number: the text may be written another way.
  if (cell !== 'bpm' && value === editValue(track, cell)) return null;
  switch (cell) {
    case 'title':
      return { field: { field: 'titleOverride', value: value || null } };
    case 'artist':
      return { field: { field: 'artistOverride', value: value || null } };
    case 'key':
      return { field: { field: 'key', value: value || null } };
    case 'comment':
      return { field: { field: 'comment', value: value || null } };
    case 'bpm': {
      if (!value) return { field: { field: 'bpm', value: null } };
      const bpm = Number(value.replace(',', '.'));
      if (!Number.isFinite(bpm)) return { error: `“${value}” is not a BPM` };
      if (bpm === (effectiveBpm(track) ?? 0)) return null;
      return { field: { field: 'bpm', value: bpm } };
    }
    case 'energy': {
      if (!value) return { field: { field: 'energy', value: null } };
      if (!/^\d{1,2}$/.test(value)) return { error: `“${value}” is not an energy level (1 to 10)` };
      return { field: { field: 'energy', value: Number(value) } };
    }
  }
}
