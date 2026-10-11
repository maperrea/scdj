/** Progress of a running download, per track id. */
export interface DownloadState {
  done: number;
  total: number | null;
}

/** What the main area shows. */
export type View =
  { kind: 'library' } | { kind: 'likes' } | { kind: 'inbox' } | { kind: 'playlist'; id: number };
