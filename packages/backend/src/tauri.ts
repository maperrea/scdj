// `ScdjBackend` for the Tauri desktop app.
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open, save } from '@tauri-apps/plugin-dialog';
import { openUrl, revealItemInDir } from '@tauri-apps/plugin-opener';
import type { ScdjBackend, Unsubscribe } from './index';

function subscribe<T>(event: string, handler: (payload: T) => void): Promise<Unsubscribe> {
  return listen<T>(event, (e) => handler(e.payload));
}

// `ScdjBackend` types every result; an argument left out arrives as `None`.
export const tauriBackend: ScdjBackend = {
  sessionState: () => invoke('session_state'),
  rememberedAccount: () => invoke('remembered_account'),
  login: (method) => invoke('login', { method }),
  logout: () => invoke('logout'),
  onLoginProgress: (handler) => subscribe('login-progress', handler),

  libraryCount: (query) => invoke('library_count', { query }),
  libraryPage: (query, offset, limit) => invoke('library_page', { query, offset, limit }),
  libraryOrder: (query, sort) => invoke('library_order', { query, sort }),
  libraryRows: (ids) => invoke('library_rows', { ids }),
  playHistoryMark: () => invoke('play_history_mark'),
  tagMark: () => invoke('tag_mark'),
  trackDetails: (trackId) => invoke('track_details', { trackId }),
  searchSoundCloud: (query) => invoke('search_soundcloud', { query }),
  searchMoreTracks: (query, offset) => invoke('search_more_tracks', { query, offset }),
  importLibrary: (profile) => invoke('import_library', { profile }),
  onLibrarySynced: (handler) => subscribe('library-synced', handler),
  libraryInfo: () => invoke('library_info'),
  libraryLikes: () => invoke('library_likes'),
  libraryPlaylists: () => invoke('library_playlists'),
  libraryPlaylistTracks: (playlistId) => invoke('library_playlist_tracks', { playlistId }),
  libraryFeed: (all) => invoke('library_feed', { all }),
  setFeedSeen: (trackIds, seen) => invoke('set_feed_seen', { trackIds, seen }),
  addToLibrary: (trackIds) => invoke('add_to_library', { trackIds }),

  tags: () => invoke('tags'),
  createTag: (parentId, name, color) => invoke('create_tag', { parentId, name, color }),
  renameTag: (id, name) => invoke('rename_tag', { id, name }),
  setTagColor: (id, color) => invoke('set_tag_color', { id, color }),
  setTagHotkey: (id, hotkey) => invoke('set_tag_hotkey', { id, hotkey }),
  setTagChildrenExclusive: (id, exclusive) => invoke('set_tag_children_exclusive', { id, exclusive }),
  moveTag: (id, parentId) => invoke('move_tag', { id, parentId }),
  mergeTags: (sourceId, targetId) => invoke('merge_tags', { sourceId, targetId }),
  deleteTag: (id) => invoke('delete_tag', { id }),
  setTrackTag: (tagId, trackIds, on) => invoke('set_track_tag', { tagId, trackIds, on }),
  crates: () => invoke('crates'),
  createCrate: (parentId, name, kind) => invoke('create_crate', { parentId, name, kind }),
  renameCrate: (id, name) => invoke('rename_crate', { id, name }),
  moveCrate: (id, parentId) => invoke('move_crate', { id, parentId }),
  deleteCrate: (id) => invoke('delete_crate', { id }),
  libraryCrateTracks: (crateId) => invoke('library_crate_tracks', { crateId }),
  addToCrate: (crateId, trackIds) => invoke('add_to_crate', { crateId, trackIds }),
  removeFromCrate: (crateId, trackIds) => invoke('remove_from_crate', { crateId, trackIds }),
  moveInCrate: (crateId, trackIds, before) => invoke('move_in_crate', { crateId, trackIds, before }),
  setTrackField: (trackIds, field) => invoke('set_track_field', { trackIds, field }),

  jobs: () => invoke('jobs'),
  cancelJob: (id) => invoke('cancel_job', { id }),
  clearFinishedJobs: () => invoke('clear_finished_jobs'),
  onJob: (handler) => subscribe('job', handler),

  loadLikes: (profile) => invoke('load_likes', { profile }),
  loadPlaylists: (profile) => invoke('load_playlists', { profile }),
  loadPlaylistTracks: (playlistId) => invoke('load_playlist_tracks', { playlistId }),

  play: (trackId) => invoke('play', { trackId }),
  pause: () => invoke('pause'),
  resume: () => invoke('resume'),
  seek: (positionMs) => invoke('seek', { positionMs }),
  waveform: (trackId) => invoke('waveform', { trackId }),
  stop: () => invoke('stop'),
  playbackState: () => invoke('playback_state'),
  onPlayback: (handler) => subscribe('playback', handler),
  preload: (trackId) => invoke('preload', { trackId }),
  onPlayRecorded: (handler) => subscribe('play-recorded', handler),
  onMediaCommand: (handler) => subscribe('media-command', handler),

  settings: () => invoke('settings'),
  setLastView: (view) => invoke('set_last_view', { view }),
  setSidebarCollapsed: (collapsed) => invoke('set_sidebar_collapsed', { collapsed }),
  setTrackTable: (layout) => invoke('set_track_table', { layout }),
  setKeyNotation: (notation) => invoke('set_key_notation', { notation }),
  setKeybindings: (bindings) => invoke('set_keybindings', { bindings }),
  setFeedAddsToLibrary: (enabled) => invoke('set_feed_adds_to_library', { enabled }),
  setVolume: (volume) => invoke('set_volume', { volume }),
  setMuted: (muted) => invoke('set_muted', { muted }),

  recentLog: () => invoke('recent_log'),
  clearLog: () => invoke('clear_log'),
  logUiMessage: (level, message) => invoke('log_ui_message', { level, message }),
  onLogEntry: (handler) => subscribe('log-entry', handler),

  // Served by the `artwork` protocol (`artwork_response` in src-tauri/src/commands/artwork.rs).
  // It caches only SoundCloud's images; YouTube's load directly (see `csp` in tauri.conf.json).
  imageSrc: (url) =>
    /^https:\/\/[^/]+\.(ytimg|ggpht)\.com\//.test(url) ? url : convertFileSrc(url, 'artwork'),

  desktop: {
    setDownloadDir: (dir) => invoke('set_download_dir', { dir }),
    download: (trackId) => invoke('download', { trackId }),
    downloadBatch: (trackIds, title) => invoke('download_batch', { trackIds, title }),
    onDownloadItem: (handler) => subscribe('download-item', handler),
    exportTracks: (trackIds, dest, title, save) => invoke('export_tracks', { trackIds, dest, title, save }),
    savedExports: () => invoke('saved_exports'),
    connectedExportDevices: () => invoke('connected_export_devices'),
    deleteSavedExport: (id) => invoke('delete_saved_export', { id }),
    syncExports: (ids, title) => invoke('sync_exports', { ids, title }),
    planNewExports: (sources, dest) => invoke('plan_new_exports', { sources, dest }),
    createExports: (dest, sources, title) => invoke('create_exports', { dest, sources, title }),
    onExportItem: (handler) => subscribe('export-item', handler),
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
    exportLibrary: (path) => invoke('export_library', { path }),
    importLibrary: (path) => invoke('import_library_file', { path }),
    backupInfo: () => invoke('backup_info'),
  },
};
