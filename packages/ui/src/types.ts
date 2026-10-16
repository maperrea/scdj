/** Progress of a running download, per track id. */
export interface DownloadState {
  done: number;
  total: number | null;
}

/** What the main area shows. */
export type View =
  | { kind: 'library' }
  /** Library tracks never played. */
  | { kind: 'notHeard' }
  /** Library tracks without any of the user's tags. */
  | { kind: 'untagged' }
  /** Library tracks with one of the user's tags. */
  | { kind: 'tag'; id: string }
  /** Library tracks with any tag of one of the user's tag categories. */
  | { kind: 'tagCategory'; id: string }
  | { kind: 'likes' }
  | { kind: 'feed' }
  /** A playlist in the sidebar (saved in the library, or the browsed profile's). */
  | { kind: 'playlist'; id: number }
  /** SoundCloud search results (or a pasted link). */
  | { kind: 'search'; query: string }
  /** Any playlist on SoundCloud (e.g. found by a search), loaded live. */
  | { kind: 'remotePlaylist'; id: number; title: string; owner: string | null };
