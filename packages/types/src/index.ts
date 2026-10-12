// Types shared by the UI and the backends. Files in `generated/` come from the Rust
// DTOs in apps/desktop/src-tauri/src/dto.rs (ts-rs): run `cargo test -p scdj-desktop`.
export type { Account } from './generated/Account';
export type { AppSettings } from './generated/AppSettings';
export type { DownloadResult } from './generated/DownloadResult';
export type { ImportResult } from './generated/ImportResult';
export type { FeedEntry } from './generated/FeedEntry';
export type { JobEvent } from './generated/JobEvent';
export type { JobInfo } from './generated/JobInfo';
export type { JobKind } from './generated/JobKind';
export type { JobStatus } from './generated/JobStatus';
export type { LibraryInfo } from './generated/LibraryInfo';
export type { LinkedAccount } from './generated/LinkedAccount';
export type { LoginMethod } from './generated/LoginMethod';
export type { LoginProgress } from './generated/LoginProgress';
export type { Playability } from './generated/Playability';
export type { PlaybackState } from './generated/PlaybackState';
export type { PlaybackStatus } from './generated/PlaybackStatus';
export type { PlaylistRow } from './generated/PlaylistRow';
export type { Playlists } from './generated/Playlists';
export type { SessionState } from './generated/SessionState';
export type { TrackRow } from './generated/TrackRow';
export type { PlaylistRef } from './generated/PlaylistRef';
export type { TrackDetails } from './generated/TrackDetails';
export type { ResolvedKind } from './generated/ResolvedKind';
export type { SearchResults } from './generated/SearchResults';
export type { TrackPage } from './generated/TrackPage';
export type { UserRow } from './generated/UserRow';
