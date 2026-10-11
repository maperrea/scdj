// `ScdjBackend` for the Tauri desktop app.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { openUrl, revealItemInDir } from '@tauri-apps/plugin-opener';
import type {
  Account,
  AppSettings,
  DownloadProgress,
  DownloadResult,
  ImportProgress,
  ImportResult,
  LibraryInfo,
  LoginMethod,
  LoginProgress,
  PlaybackState,
  Playlists,
  SessionState,
  TrackRow,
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

  libraryCount: (query) => invoke<number>('library_count', { query: query || null }),
  libraryPage: (offset, limit, query) =>
    invoke<TrackRow[]>('library_page', { offset, limit, query: query || null }),
  importLibrary: (profile) => invoke<ImportResult>('import_library', { profile: profile ?? null }),
  onImportProgress: (handler) => subscribe<ImportProgress>('import-progress', handler),
  onLibrarySynced: (handler) => subscribe<ImportResult>('library-synced', handler),
  libraryInfo: () => invoke<LibraryInfo>('library_info'),
  libraryLikes: () => invoke<TrackRow[]>('library_likes'),
  libraryPlaylists: () => invoke<Playlists>('library_playlists'),
  libraryPlaylistTracks: (playlistId) => invoke<TrackRow[]>('library_playlist_tracks', { playlistId }),

  loadLikes: (profile) => invoke<TrackRow[]>('load_likes', { profile: profile ?? null }),
  loadPlaylists: (profile) => invoke<Playlists>('load_playlists', { profile: profile ?? null }),
  loadPlaylistTracks: (playlistId) => invoke<TrackRow[]>('load_playlist_tracks', { playlistId }),

  play: (trackId) => invoke<PlaybackState>('play', { trackId }),
  pause: () => invoke<PlaybackState>('pause'),
  resume: () => invoke<PlaybackState>('resume'),
  stop: () => invoke<PlaybackState>('stop'),
  playbackState: () => invoke<PlaybackState>('playback_state'),
  onPlayback: (handler) => subscribe<PlaybackState>('playback', handler),

  settings: () => invoke<AppSettings>('settings'),
  setLastView: (view) => invoke<void>('set_last_view', { view }),

  desktop: {
    setDownloadDir: (dir) => invoke<AppSettings>('set_download_dir', { dir }),
    download: (trackId) => invoke<DownloadResult>('download', { trackId, dir: null }),
    onDownloadProgress: (handler) => subscribe<DownloadProgress>('download-progress', handler),
    pickFolder: async (start) => {
      const picked = await open({ directory: true, multiple: false, defaultPath: start });
      return typeof picked === 'string' ? picked : null;
    },
    openUrl: (url) => openUrl(url),
    showInFolder: (path) => revealItemInDir(path),
  },
};
