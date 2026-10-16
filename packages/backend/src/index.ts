// The interface between the UI and whatever runs the app logic. Svelte components only
// use `ScdjBackend`, never Tauri directly, so the web frontend (PLAN.md Phase 10) can
// provide an HTTP implementation of the same interface.
import type {
  Account,
  AppSettings,
  DownloadResult,
  ImportResult,
  JobEvent,
  JobInfo,
  LibraryInfo,
  LoginMethod,
  LoginProgress,
  LibraryScope,
  MediaCommand,
  PlayRecorded,
  PlaybackState,
  Playlists,
  SessionState,
  SearchResults,
  TrackDetails,
  TrackPage,
  TrackRow,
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
  /** Tracks in the local library; with `query`, only those matching every word. */
  libraryCount(query?: string, scope?: LibraryScope): Promise<number>;
  libraryPage(offset: number, limit: number, query?: string, scope?: LibraryScope): Promise<TrackRow[]>;
  /** A mark of the play history now: a `notHeard` scope `asOf` it ignores later plays. */
  playHistoryMark(): Promise<number>;
  /** Everything known about a track, for the detail panel (no network needed). */
  trackDetails(trackId: number): Promise<TrackDetails>;
  /** Searches SoundCloud (tracks, people, playlists), or resolves a pasted soundcloud.com link. */
  searchSoundCloud(query: string): Promise<SearchResults>;
  /** The next tracks of a search; `offset` = how many are shown already. */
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
  /** Whether new feed tracks go into the library automatically (off by default). */
  setFeedAddsToLibrary(enabled: boolean): Promise<AppSettings>;
  /** Saves the keyboard shortcut overrides (action id to binding; `""` = unbound). */
  setKeybindings(bindings: Record<string, string>): Promise<AppSettings>;
  /** Sets the volume (0 to 100); heard at once, also by the playing track. */
  setVolume(volume: number): Promise<void>;
  setMuted(muted: boolean): Promise<void>;

  /**
   * Where the UI loads a SoundCloud image (artwork, avatar) from. The desktop app serves
   * them from its disk cache, so they show offline too.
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
   * progress comes through `onJob`). `null` if the job was cancelled.
   */
  download(trackId: number): Promise<DownloadResult | null>;
  /** Lets the user pick a folder; `null` if cancelled. */
  pickFolder(start?: string): Promise<string | null>;
  openUrl(url: string): Promise<void>;
  showInFolder(path: string): Promise<void>;
}

/** Error messages from the backend are plain strings; normalize anything else. */
export function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
