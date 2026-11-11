// `ScdjBackend` for the Tauri desktop app.
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open, save } from '@tauri-apps/plugin-dialog';
import { openUrl, revealItemInDir } from '@tauri-apps/plugin-opener';
import type {
  Account,
  AddToCrateDto,
  AppSettings,
  BackupsDto,
  CrateDto,
  DataImportSummary,
  DownloadItem,
  DownloadResult,
  ExportItem,
  ExportCountsDto,
  ImportResult,
  JobEvent,
  JobInfo,
  LibraryInfo,
  LogEntry,
  LoginMethod,
  LoginProgress,
  MediaCommand,
  PlayRecorded,
  PlaybackState,
  Playlists,
  SessionState,
  SearchResults,
  TagDto,
  TrackDetails,
  TrackFieldsDto,
  TrackPage,
  TrackRow,
  TrackTagsDto,
} from '@scdj/types';
import type { ScdjBackend, Unsubscribe } from './index';

function subscribe<T>(event: string, handler: (payload: T) => void): Promise<Unsubscribe> {
  return listen<T>(event, (e) => handler(e.payload));
}

export const tauriBackend: ScdjBackend = {
  sessionState: () => invoke<SessionState>('session_state'),
  rememberedAccount: () => invoke<Account | null>('remembered_account'),
  login: (method: LoginMethod) => invoke<SessionState>('login', { method }),
  logout: () => invoke<SessionState>('logout'),
  onLoginProgress: (handler) => subscribe<LoginProgress>('login-progress', handler),

  libraryCount: (query, scope, tagFilter, valueFilter) =>
    invoke<number>('library_count', {
      query: query || null,
      scope: scope ?? null,
      tagFilter: tagFilter ?? null,
      valueFilter: valueFilter ?? null,
    }),
  libraryPage: (offset, limit, query, scope, sort, tagFilter, valueFilter) =>
    invoke<TrackRow[]>('library_page', {
      offset,
      limit,
      query: query || null,
      scope: scope ?? null,
      sort: sort ?? null,
      tagFilter: tagFilter ?? null,
      valueFilter: valueFilter ?? null,
    }),
  libraryOrder: (query, scope, sort, tagFilter, valueFilter) =>
    invoke<number[]>('library_order', {
      query: query || null,
      scope: scope ?? null,
      sort,
      tagFilter: tagFilter ?? null,
      valueFilter: valueFilter ?? null,
    }),
  libraryRows: (ids) => invoke<TrackRow[]>('library_rows', { ids }),
  playHistoryMark: () => invoke<number>('play_history_mark'),
  tagMark: () => invoke<number>('tag_mark'),
  trackDetails: (trackId) => invoke<TrackDetails>('track_details', { trackId }),
  searchSoundCloud: (query) => invoke<SearchResults>('search_soundcloud', { query }),
  searchMoreTracks: (query, offset) => invoke<TrackPage>('search_more_tracks', { query, offset }),
  importLibrary: (profile) => invoke<ImportResult | null>('import_library', { profile: profile ?? null }),
  onLibrarySynced: (handler) => subscribe<ImportResult>('library-synced', handler),
  libraryInfo: () => invoke<LibraryInfo>('library_info'),
  libraryLikes: () => invoke<TrackRow[]>('library_likes'),
  libraryPlaylists: () => invoke<Playlists>('library_playlists'),
  libraryPlaylistTracks: (playlistId) => invoke<TrackRow[]>('library_playlist_tracks', { playlistId }),
  libraryFeed: (all) => invoke<TrackRow[]>('library_feed', { all }),
  setFeedSeen: (trackIds, seen) => invoke<number>('set_feed_seen', { trackIds, seen }),
  addToLibrary: (trackIds) => invoke<number>('add_to_library', { trackIds }),

  tags: () => invoke<TagDto[]>('tags'),
  createTag: (parentId, name, color) => invoke<string>('create_tag', { parentId, name, color }),
  renameTag: (id, name) => invoke<void>('rename_tag', { id, name }),
  setTagColor: (id, color) => invoke<void>('set_tag_color', { id, color }),
  setTagHotkey: (id, hotkey) => invoke<void>('set_tag_hotkey', { id, hotkey }),
  setTagChildrenExclusive: (id, exclusive) => invoke<void>('set_tag_children_exclusive', { id, exclusive }),
  moveTag: (id, parentId) => invoke<void>('move_tag', { id, parentId }),
  mergeTags: (sourceId, targetId) => invoke<void>('merge_tags', { sourceId, targetId }),
  deleteTag: (id) => invoke<void>('delete_tag', { id }),
  setTrackTag: (tagId, trackIds, on) => invoke<TrackTagsDto[]>('set_track_tag', { tagId, trackIds, on }),
  crates: () => invoke<CrateDto[]>('crates'),
  createCrate: (parentId, name, kind) => invoke<string>('create_crate', { parentId, name, kind }),
  renameCrate: (id, name) => invoke<void>('rename_crate', { id, name }),
  moveCrate: (id, parentId) => invoke<void>('move_crate', { id, parentId }),
  deleteCrate: (id) => invoke<void>('delete_crate', { id }),
  libraryCrateTracks: (crateId) => invoke<TrackRow[]>('library_crate_tracks', { crateId }),
  addToCrate: (crateId, trackIds) => invoke<AddToCrateDto>('add_to_crate', { crateId, trackIds }),
  removeFromCrate: (crateId, trackIds) => invoke<number>('remove_from_crate', { crateId, trackIds }),
  moveInCrate: (crateId, trackIds, before) => invoke<void>('move_in_crate', { crateId, trackIds, before }),
  setTrackField: (trackIds, field) => invoke<TrackFieldsDto[]>('set_track_field', { trackIds, field }),

  jobs: () => invoke<JobInfo[]>('jobs'),
  cancelJob: (id) => invoke<boolean>('cancel_job', { id }),
  clearFinishedJobs: () => invoke<void>('clear_finished_jobs'),
  onJob: (handler) => subscribe<JobEvent>('job', handler),

  loadLikes: (profile) => invoke<TrackRow[]>('load_likes', { profile: profile ?? null }),
  loadPlaylists: (profile) => invoke<Playlists>('load_playlists', { profile: profile ?? null }),
  loadPlaylistTracks: (playlistId) => invoke<TrackRow[]>('load_playlist_tracks', { playlistId }),

  play: (trackId) => invoke<PlaybackState>('play', { trackId }),
  pause: () => invoke<PlaybackState>('pause'),
  resume: () => invoke<PlaybackState>('resume'),
  seek: (positionMs) => invoke<PlaybackState>('seek', { positionMs }),
  waveform: (trackId) => invoke<number[] | null>('waveform', { trackId }),
  stop: () => invoke<PlaybackState>('stop'),
  playbackState: () => invoke<PlaybackState>('playback_state'),
  onPlayback: (handler) => subscribe<PlaybackState>('playback', handler),
  preload: (trackId) => invoke<void>('preload', { trackId }),
  onPlayRecorded: (handler) => subscribe<PlayRecorded>('play-recorded', handler),
  onMediaCommand: (handler) => subscribe<MediaCommand>('media-command', handler),

  settings: () => invoke<AppSettings>('settings'),
  setLastView: (view) => invoke<void>('set_last_view', { view }),
  setSidebarCollapsed: (collapsed) => invoke<void>('set_sidebar_collapsed', { collapsed }),
  setTrackTable: (layout) => invoke<void>('set_track_table', { layout }),
  setKeyNotation: (notation) => invoke<AppSettings>('set_key_notation', { notation }),
  setKeybindings: (bindings) => invoke<AppSettings>('set_keybindings', { bindings }),
  setFeedAddsToLibrary: (enabled) => invoke<AppSettings>('set_feed_adds_to_library', { enabled }),
  setVolume: (volume) => invoke<void>('set_volume', { volume }),
  setMuted: (muted) => invoke<void>('set_muted', { muted }),

  recentLog: () => invoke<LogEntry[]>('recent_log'),
  clearLog: () => invoke<void>('clear_log'),
  logUiMessage: (level, message) => invoke<void>('log_ui_message', { level, message }),
  onLogEntry: (handler) => subscribe<LogEntry>('log-entry', handler),

  // Served by the `artwork` protocol (`artwork_response` in src-tauri/src/commands.rs).
  imageSrc: (url) => convertFileSrc(url, 'artwork'),

  desktop: {
    setDownloadDir: (dir) => invoke<AppSettings>('set_download_dir', { dir }),
    download: (trackId) => invoke<DownloadResult | null>('download', { trackId, dir: null }),
    downloadBatch: (trackIds, title) => invoke<number>('download_batch', { trackIds, title }),
    onDownloadItem: (handler) => subscribe<DownloadItem>('download-item', handler),
    cancelDownloads: () => invoke<number>('cancel_downloads'),
    exportTracks: (trackIds, dest, title) => invoke<number>('export_tracks', { trackIds, dest, title }),
    onExportItem: (handler) => subscribe<ExportItem>('export-item', handler),
    pickFolder: async (start) => {
      const picked = await open({ directory: true, multiple: false, defaultPath: start });
      return typeof picked === 'string' ? picked : null;
    },
    openUrl: (url) => openUrl(url),
    showInFolder: (path) => revealItemInDir(path),
    pickSaveFile: async (defaultName, filters) => (await save({ defaultPath: defaultName, filters })) ?? null,
    pickOpenFile: async (filters) => {
      const picked = await open({ directory: false, multiple: false, filters });
      return typeof picked === 'string' ? picked : null;
    },
    exportLibrary: (path) => invoke<ExportCountsDto>('export_library', { path }),
    importLibrary: (path) => invoke<DataImportSummary>('import_library_file', { path }),
    backupInfo: () => invoke<BackupsDto>('backup_info'),
  },
};
