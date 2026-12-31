// The interface between the UI and whatever runs the app logic. Svelte components only
// use `ScdjBackend`, never Tauri directly, so the web frontend (PLAN.md Phase 10) can
// provide an HTTP implementation of the same interface.
import type {
  Account,
  AddToCrateResult,
  AppSettings,
  Backups,
  Crate,
  DataImportSummary,
  DownloadItem,
  DownloadResult,
  ExportItem,
  ExportSource,
  ExportCounts,
  ImportResult,
  JobEvent,
  JobInfo,
  KeyNotation,
  LibraryInfo,
  LibraryQuery,
  LoginMethod,
  LoginProgress,
  LogEntry,
  MediaCommand,
  NewExportPlan,
  PlayRecorded,
  PlaybackState,
  Playlists,
  SavedExportRow,
  SaveExport,
  SessionState,
  SearchResults,
  SyncStarted,
  Tag,
  TrackDetails,
  TrackField,
  TrackFields,
  TrackPage,
  TrackRow,
  TrackSort,
  TrackTableLayout,
  TrackTags,
} from '@scdj/types';

export type Unsubscribe = () => void;

export interface ScdjBackend {
  // Session
  sessionState(): Promise<SessionState>;
  /** The saved login's account as remembered on this device (no network; may be stale). */
  rememberedAccount(): Promise<Account | null>;
  /**
   * `window`: a login window with soundcloud.com's sign-in page. `browser`: the login of a
   * Firefox-family browser (opens soundcloud.com there if needed). Closing the login
   * window cancels, which resolves without an account.
   */
  login(method: LoginMethod): Promise<SessionState>;
  logout(): Promise<SessionState>;
  onLoginProgress(handler: (progress: LoginProgress) => void): Promise<Unsubscribe>;

  // Local library (scdj-core), paged: the table asks only for the rows it shows.
  /** How many tracks a listing of the library has. */
  libraryCount(query?: LibraryQuery): Promise<number>;
  /** A page of a listing, newest first. */
  libraryPage(query: LibraryQuery, offset: number, limit: number): Promise<TrackRow[]>;
  /**
   * A snapshot of a listing: the ids of all its tracks in the order of `sort` (empty values
   * come last either way). A sorted list pages from it with `libraryRows`, so rows don't
   * skip or repeat when their sort values change meanwhile.
   */
  libraryOrder(query: LibraryQuery, sort: TrackSort): Promise<number[]>;
  /** The rows for ids from `libraryOrder` (at most 1000), in the order given. */
  libraryRows(ids: number[]): Promise<TrackRow[]>;
  /** A mark of the play history now: a `notHeard` scope `asOf` it ignores later plays. */
  playHistoryMark(): Promise<number>;
  /** A mark of the time now: an `untagged` scope `asOf` it ignores tags put on later. */
  tagMark(): Promise<number>;
  /** Everything known about a track, for the detail panel (no network needed). */
  trackDetails(trackId: number): Promise<TrackDetails>;
  /** Searches SoundCloud and YouTube (tracks, people, playlists), or resolves a pasted soundcloud.com link. */
  searchSoundCloud(query: string): Promise<SearchResults>;
  /** The next SoundCloud tracks of a search; `offset` = how many of them are shown already. */
  searchMoreTracks(query: string, offset: number): Promise<TrackPage>;
  /**
   * Saves the likes and playlists of the logged-in account (or `profile`) into the
   * library, as a job (a running sync finishes first). The library belongs to the first
   * account imported. `null` if the job was cancelled.
   */
  importLibrary(profile?: string): Promise<ImportResult | null>;
  /** An automatic sync (shortly after start, then every few minutes) changed the library. */
  onLibrarySynced(handler: (result: ImportResult) => void): Promise<Unsubscribe>;
  /** The SoundCloud account the library belongs to (after the first import). */
  libraryInfo(): Promise<LibraryInfo>;
  /** The imported likes and playlist mirrors (no network needed). */
  libraryLikes(): Promise<TrackRow[]>;
  libraryPlaylists(): Promise<Playlists>;
  libraryPlaylistTracks(playlistId: number): Promise<TrackRow[]>;
  /**
   * The feed (new tracks from the accounts the library's account follows), most
   * recently posted first: what's not seen yet, or with `all`, everything. Filled by
   * imports and syncs; no network needed.
   */
  libraryFeed(all: boolean): Promise<TrackRow[]>;
  /** Marks feed tracks seen (or new again); resolves to how many are left unseen. */
  setFeedSeen(trackIds: number[], seen: boolean): Promise<number>;
  /** Puts tracks (e.g. from the feed) into the library; resolves to the library's size. */
  addToLibrary(trackIds: number[]): Promise<number>;

  // Tags (the user's own, not SoundCloud's): a tree of tags, put on tracks
  /** The tags, flat, in creation order (with how many tracks have each, or any tag below it); build the tree from `parentId`. */
  tags(): Promise<Tag[]>;
  /** Resolves to the new tag's id; under a parent it gets the lowest free hotkey (1-9) among its siblings (null parent: top level). */
  createTag(parentId: string | null, name: string, color: string | null): Promise<string>;
  renameTag(id: string, name: string): Promise<void>;
  setTagColor(id: string, color: string | null): Promise<void>;
  /** `"1"`-`"9"` or null; a sibling with that key loses it. Rejects for top-level tags. */
  setTagHotkey(id: string, hotkey: string | null): Promise<void>;
  /** Rejects (with a message to show) when turning it on while a track has several of the tag's children. */
  setTagChildrenExclusive(id: string, exclusive: boolean): Promise<void>;
  /** Moves a tag with everything below it under `parentId` (null: top level). */
  moveTag(id: string, parentId: string | null): Promise<void>;
  /** Moves the tracks of `sourceId` to `targetId` and removes `sourceId`. */
  mergeTags(sourceId: string, targetId: string): Promise<void>;
  deleteTag(id: string): Promise<void>;
  /**
   * Tags (`on`) or untags tracks (SoundCloud ids). Tracks not stored yet (search results,
   * links) are stored first; tagging puts them into the library. Resolves to the tags and
   * library state of every given track.
   */
  setTrackTag(tagId: string, trackIds: number[], on: boolean): Promise<TrackTags[]>;

  // Crates: the user's own playlists, in folders
  /** Every crate and folder (build the tree from `parentId`), with how many tracks each has. */
  crates(): Promise<Crate[]>;
  /** Resolves to the new item's id. `parentId` must be a folder (null = top level). */
  createCrate(parentId: string | null, name: string, kind: 'folder' | 'crate'): Promise<string>;
  renameCrate(id: string, name: string): Promise<void>;
  /** Moves a crate or folder into a folder (null = top level). */
  moveCrate(id: string, parentId: string | null): Promise<void>;
  /** Removes a crate or folder with what's in it; the tracks stay in the library. */
  deleteCrate(id: string): Promise<void>;
  /** The tracks of a crate in their order. */
  libraryCrateTracks(crateId: string): Promise<TrackRow[]>;
  /**
   * Adds tracks (SoundCloud ids) to a crate and to the library (tracks not stored yet are
   * stored first) and makes it the last-used crate.
   */
  addToCrate(crateId: string, trackIds: number[]): Promise<AddToCrateResult>;
  /** Resolves to how many of the tracks were in the crate. */
  removeFromCrate(crateId: string, trackIds: number[]): Promise<number>;
  /** Moves tracks of a crate, in the order given, before the track `before` (null = to the end). */
  moveInCrate(crateId: string, trackIds: number[], before: number | null): Promise<void>;

  // The user's own data on tracks (title and artist overrides, BPM, key, energy, rating, colour, comment)
  /**
   * Sets one field on tracks (SoundCloud ids), or clears it (`null`). Tracks not stored
   * yet are stored first; editing puts them into the library. Rejects with a message to
   * show when a value is refused. Resolves to the fields and library state of every track.
   */
  setTrackField(trackIds: number[], field: TrackField): Promise<TrackFields[]>;

  // Background jobs (imports, syncs, downloads), shown in the jobs drawer
  /** The listed jobs, oldest first; changes come through `onJob`. */
  jobs(): Promise<JobInfo[]>;
  /** Cancels a waiting or running job; `false` if it already ended. */
  cancelJob(id: number): Promise<boolean>;
  clearFinishedJobs(): Promise<void>;
  onJob(handler: (event: JobEvent) => void): Promise<Unsubscribe>;

  // SoundCloud (a profile URL or name browses someone else's public library)
  loadLikes(profile?: string): Promise<TrackRow[]>;
  loadPlaylists(profile?: string): Promise<Playlists>;
  loadPlaylistTracks(playlistId: number): Promise<TrackRow[]>;

  // Playback
  play(trackId: number): Promise<PlaybackState>;
  pause(): Promise<PlaybackState>;
  resume(): Promise<PlaybackState>;
  /** Jumps to a position in the playing track. */
  seek(positionMs: number): Promise<PlaybackState>;
  stop(): Promise<PlaybackState>;
  /**
   * The waveform of a track for the player bar: peak heights from 0 to 255 (SoundCloud has
   * 1800 of them). `null` when the track has none.
   */
  waveform(trackId: number): Promise<number[] | null>;
  playbackState(): Promise<PlaybackState>;
  onPlayback(handler: (state: PlaybackState) => void): Promise<Unsubscribe>;
  /**
   * Gets a track ready in the background (stream resolved, first seconds downloaded) so
   * `play` starts at once. Replaces an earlier preload; failures are ignored.
   */
  preload(trackId: number): Promise<void>;
  /** A listen was added to the play history (play count and last played time changed). */
  onPlayRecorded(handler: (recorded: PlayRecorded) => void): Promise<Unsubscribe>;
  /** Next/previous requests from the media keys (the play queue lives in the UI). */
  onMediaCommand(handler: (command: MediaCommand) => void): Promise<Unsubscribe>;

  // Settings (stored in the library)
  settings(): Promise<AppSettings>;
  /** Remembers the view shown, to restore it on the next start. */
  setLastView(view: string | null): Promise<void>;
  /** Remembers which sidebar categories are collapsed (by key). */
  setSidebarCollapsed(collapsed: string[]): Promise<void>;
  /** Saves the library table's columns, widths and sort order. */
  setTrackTable(layout: TrackTableLayout): Promise<void>;
  /** Whether new feed tracks go into the library automatically (off by default). */
  setFeedAddsToLibrary(enabled: boolean): Promise<AppSettings>;
  /** Whether keys are shown as Camelot codes or musical names (a device setting). */
  setKeyNotation(notation: KeyNotation): Promise<AppSettings>;
  /** Saves the keyboard shortcut overrides (action id to binding; `""` = unbound). */
  setKeybindings(bindings: Record<string, string>): Promise<AppSettings>;
  /** Sets the volume (0 to 100); heard at once, also by the playing track. */
  setVolume(volume: number): Promise<void>;
  setMuted(muted: boolean): Promise<void>;

  // Log: recent warnings and errors of the app (kept in memory, newest last)
  recentLog(): Promise<LogEntry[]>;
  clearLog(): Promise<void>;
  /** Puts a message from the UI (e.g. an error toast) into the log. */
  logUiMessage(level: 'error' | 'warning', message: string): Promise<void>;
  /** A warning or error was logged. */
  onLogEntry(handler: (entry: LogEntry) => void): Promise<Unsubscribe>;

  /**
   * Where the UI loads an image (artwork, avatar) from. The desktop app serves SoundCloud's
   * from its disk cache, so they show offline too.
   */
  imageSrc(url: string): string;

  /** Desktop-only features; absent in a web backend. */
  desktop?: DesktopFeatures;
}

export interface DesktopFeatures {
  /** Sets the download folder; `null` goes back to the default. */
  setDownloadDir(dir: string | null): Promise<AppSettings>;
  /**
   * Saves the original file into the download folder (see settings), as a job (its
   * progress comes through `onJob`). `null` if the job was cancelled. Downloads run one
   * at a time.
   */
  download(trackId: number): Promise<DownloadResult | null>;
  /**
   * "Download all": saves the tracks in order as one background job named `title`, behind
   * any single downloads; resolves with the job's id once it started. Every finished track
   * comes through `onDownloadItem`. Batches run one after the other, in the order they were started.
   */
  downloadBatch(trackIds: number[], title: string): Promise<number>;
  /** A track of a "Download all" batch finished (saved, already saved, skipped or failed). */
  onDownloadItem(handler: (item: DownloadItem) => void): Promise<Unsubscribe>;
  /**
   * "Export to folder": copies the files of the tracks, in order, into the folder `dest`
   * as one background job named `title`; a track without a file is downloaded first (into
   * the download folder). Resolves with the job's id once it started (cancel it with
   * `cancelJob`). Every finished track comes through `onExportItem`. Only one export runs
   * at a time, and `dest` can't be the download folder. With `save`, the export is
   * remembered (see `savedExports`).
   */
  exportTracks(trackIds: number[], dest: string, title: string, save?: SaveExport): Promise<number>;
  /** The exports remembered, by device, then name, with how many songs are new in each. */
  savedExports(): Promise<SavedExportRow[]>;
  /** The `deviceKey`s of the devices connected now; cheap enough to ask every few seconds. */
  connectedExportDevices(): Promise<string[]>;
  /** Forgets a saved export; its files stay where they are. */
  deleteSavedExport(id: string): Promise<void>;
  /**
   * Copies what's new in the lists of saved exports into their folders, as one export job
   * named `title` (like `exportTracks`; nothing there is deleted or overwritten). Resolves
   * once the job started, or with a `null` job if there was nothing to copy. Rejects if a
   * device isn't connected or doesn't answer, or a folder on this computer is gone.
   * With several exports, one with a problem of its own is left out (see `problems`).
   */
  syncExports(ids: string[], title: string): Promise<SyncStarted>;
  /**
   * What exporting playlists and crates of the library into `dest` would do: the subfolder
   * each one gets, and how many tracks there are. The subfolders depend on the lists chosen
   * together, their order, and the exports already saved in `dest`.
   */
  planNewExports(sources: ExportSource[], dest?: string): Promise<NewExportPlan>;
  /**
   * Exports playlists and crates into the folder `dest` (which must exist), each into the
   * subfolder that `planNewExports` gives it and as a saved export of its own. Runs and
   * resolves like `syncExports`.
   */
  createExports(dest: string, sources: ExportSource[], title: string): Promise<SyncStarted>;
  /** A track of an export finished (copied, already there, skipped or failed). */
  onExportItem(handler: (item: ExportItem) => void): Promise<Unsubscribe>;
  /** Lets the user pick a folder; `null` if cancelled. */
  pickFolder(start?: string): Promise<string | null>;
  openUrl(url: string): Promise<void>;
  showInFolder(path: string): Promise<void>;
  /** Lets the user choose where to save a file; `null` if cancelled. */
  pickSaveFile(defaultName: string, filters?: FileFilter[]): Promise<string | null>;
  /** Lets the user pick a file to open; `null` if cancelled. */
  pickOpenFile(filters?: FileFilter[]): Promise<string | null>;
  /** Writes everything the user made (tags, crates, track fields, plays, likes) to a JSON file. */
  exportLibrary(path: string): Promise<ExportCounts>;
  /** Merges a JSON export into the library; nothing is deleted. */
  importLibrary(path: string): Promise<DataImportSummary>;
  /** The automatic backups: their folder and the files in it, newest first. */
  backupInfo(): Promise<Backups>;
}

export interface FileFilter {
  name: string;
  extensions: string[];
}

/** Error messages from the backend are plain strings; normalize anything else. */
export function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
