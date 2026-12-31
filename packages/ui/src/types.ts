/** Progress of a running download, per track id. */
export interface DownloadState {
  done: number;
  total: number | null;
  /** Waiting for its turn (nothing downloaded yet). */
  queued?: boolean;
}

/** A cell of the library table that is edited in place. */
export type EditCell = 'title' | 'artist' | 'bpm' | 'key' | 'energy' | 'comment';

/** The cell being edited: a row (by track id) and its cell. */
export interface EditTarget {
  id: number;
  cell: EditCell;
}

/** What the main area shows. */
export type View =
  | { kind: 'library' }
  /** Library tracks never played. */
  | { kind: 'notHeard' }
  /** Library tracks without any of the user's tags. */
  | { kind: 'untagged' }
  /** Library tracks with one of the user's tags or any tag below it. */
  | { kind: 'tag'; id: string }
  /** A crate: a playlist of the user's own, in the order they arranged it. */
  | { kind: 'crate'; id: string }
  | { kind: 'likes' }
  | { kind: 'feed' }
  /** The export manager: a page of its own, not a track list. */
  | { kind: 'exports' }
  /** A playlist in the sidebar (saved in the library, or the browsed profile's). */
  | { kind: 'playlist'; id: number }
  /** SoundCloud search results (or a pasted link). */
  | { kind: 'search'; query: string }
  /** Any playlist on SoundCloud (e.g. found by a search), loaded live. */
  | { kind: 'remotePlaylist'; id: number; title: string; owner: string | null };
