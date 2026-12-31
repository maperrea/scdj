//! What only the desktop app sends to the UI; the library's own types are in `scdj-core`.
//! ts-rs generates `packages/types/src/generated/` from all of them (configured in
//! `.cargo/config.toml`): run `cargo test --workspace export_bindings` after changes.

use scdj_core::import::ImportSummary;
use scdj_core::settings::{KeyNotation, TrackTableLayout};
use scdj_core::view::{PlaylistRow, Source, TrackRow};
use scdj_core::{DeviceKind, ExportSource, SessionAccount};
use scdj_soundcloud::ScUser;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Login state; the default is "not logged in".
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionState {
    pub account: Option<SessionAccount>,
    /// The session comes from the `SCDJ_SC_OAUTH_TOKEN` environment variable.
    pub from_env: bool,
    /// What's wrong with the saved session. Without an `account` it no longer works (e.g.
    /// it expired); otherwise it couldn't be checked, and `account` is the remembered one.
    pub problem: Option<String>,
    /// Set when the session is saved in a file because no system keychain is running.
    pub storage_warning: Option<String>,
    /// SoundCloud couldn't be reached; `account` is the one remembered from last time.
    pub offline: bool,
}

/// A play was recorded; sent as the `play-recorded` event.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayRecorded {
    pub track_id: u64,
    pub play_count: i64,
    pub last_played_at: i64,
}

/// A SoundCloud profile or YouTube channel in search results.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UserRow {
    /// Like `TrackRow::id`.
    pub id: u64,
    pub source: Source,
    pub username: String,
    pub full_name: Option<String>,
    pub permalink_url: Option<String>,
    pub avatar_url: Option<String>,
    pub city: Option<String>,
    pub followers: Option<u64>,
    pub tracks: Option<u64>,
}

impl From<&ScUser> for UserRow {
    fn from(user: &ScUser) -> Self {
        Self {
            id: user.id,
            source: Source::SoundCloud,
            username: user.username.clone(),
            full_name: user.full_name.clone(),
            permalink_url: user.permalink_url.clone(),
            avatar_url: user.avatar_url.clone(),
            city: user.city.clone(),
            followers: user.followers_count,
            tracks: user.track_count,
        }
    }
}

/// What a pasted soundcloud.com link pointed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ResolvedKind {
    Track,
    User,
    Playlist,
}

/// Results of a search on SoundCloud and YouTube, or of resolving a pasted SoundCloud link
/// (`resolved` set; the one result is in the matching list).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchResults {
    pub tracks: Vec<TrackRow>,
    /// More SoundCloud tracks can be loaded (`search_more_tracks`).
    pub more_tracks: bool,
    pub users: Vec<UserRow>,
    pub playlists: Vec<PlaylistRow>,
    pub resolved: Option<ResolvedKind>,
}

/// More tracks of a search.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackPage {
    pub tracks: Vec<TrackRow>,
    pub more: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlaybackStatus {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Error,
}

/// A request from the media keys that the UI answers (the play queue lives there); sent
/// as the `media-command` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MediaCommand {
    Next,
    Previous,
}

/// What the player is doing; sent as the `playback` event several times a second.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlaybackState {
    pub status: PlaybackStatus,
    pub track_id: Option<u64>,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    /// e.g. "AAC 160 kbps, HLS".
    pub stream: Option<String>,
    pub preview_only: bool,
    /// The track's saved file plays, which says nothing about SoundCloud's streams.
    pub local_file: bool,
    pub error: Option<String>,
    /// The track turned out to be DRM-only (with status `error`).
    pub drm_only: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DownloadResult {
    pub track_id: u64,
    pub path: String,
    /// e.g. "wav", "flac", "mp3".
    pub format: String,
    pub lossless: Option<bool>,
    pub size: u64,
    /// The provider that made the file, like `LocalFile::source`.
    pub source: String,
    /// Of a saved stream, in kbps.
    pub bitrate_kbps: Option<u32>,
    /// Whether the file is linked to the track in the library (false if linking failed, and
    /// for YouTube, whose tracks the library doesn't hold).
    pub linked: bool,
    /// The track had a file already, so nothing was downloaded.
    pub already_saved: bool,
}

/// A finished track of a "download all" batch; sent as the `download-item` event.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DownloadItem {
    pub batch_job_id: u64,
    pub track_id: u64,
    /// What was saved (or already there); `None` if the track failed or was skipped.
    pub result: Option<DownloadResult>,
    pub error: Option<String>,
}

/// A finished track of an "Export to folder" job; sent as the `export-item` event.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportItem {
    pub job_id: u64,
    pub track_id: u64,
    /// What was downloaded into the download folder first; `None` if the track had a file.
    pub downloaded: Option<DownloadResult>,
    /// The copy in the (first) export folder; `None` if the track failed or was skipped.
    pub copied_to: Option<String>,
    pub error: Option<String>,
}

/// Remembers an export, to sync it later.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SaveExport {
    /// The list exported, all of it (not a filtered part).
    pub source: ExportSource,
    /// What it's called now.
    pub name: String,
}

/// A saved export: a list copied into a folder, which can be synced for new songs.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SavedExportRow {
    pub id: String,
    /// What the list is called now (or was, if it is gone).
    pub name: String,
    pub source: ExportSource,
    /// The same for every export on the device, also when it's mounted elsewhere.
    pub device_key: String,
    pub device_name: String,
    pub device_kind: DeviceKind,
    /// Absolute if the device is connected, else as it's called on the device.
    pub folder: String,
    pub connected: bool,
    /// The tag, crate or playlist was deleted.
    pub source_missing: bool,
    /// Tracks in the list now.
    pub track_count: u64,
    /// Of those, the ones that can be copied and weren't yet.
    pub new_count: u64,
    /// Tracks not there that can't be downloaded: known from the library (DRM, blocked, …), or
    /// from the last try. Not in `new_count`.
    pub skipped_count: u64,
    /// When it last finished without failures (unix ms); `None` if it never did.
    pub last_synced_at: Option<i64>,
}

/// What exporting several lists at once, each into its own subfolder, would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewExportPlan {
    /// In the order they were chosen.
    pub lists: Vec<NewExportList>,
    /// Tracks in the lists; here and below, one in several lists counts once.
    pub track_count: u64,
    /// Of those, the ones without a file yet.
    pub to_download: u64,
    /// Of those, the ones that can't be had (DRM, preview, blocked, deleted).
    pub unsaveable: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewExportList {
    pub source: ExportSource,
    pub name: String,
    /// The folder it gets inside the one chosen.
    pub subfolder: String,
    pub track_count: u64,
}

/// What syncing saved exports, or creating new ones, started.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncStarted {
    /// `None` if there was nothing to copy.
    pub job_id: Option<u64>,
    /// The tracks the job copies.
    pub track_ids: Vec<u64>,
    /// Why exports were left out, one message for each.
    pub problems: Vec<String>,
}

/// What the login flow is doing; sent as the `login-progress` event.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "step")]
#[ts(export)]
pub enum LoginProgress {
    /// The ScDJ login window is open; logging in there continues automatically.
    WindowOpened,
    Searching,
    BrowserOpened,
    BrowserOpenFailed {
        error: String,
    },
}

/// How to log in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LoginMethod {
    /// A ScDJ window with soundcloud.com's sign-in page.
    Window,
    /// The login of a Firefox-family browser (opens soundcloud.com there if needed).
    Browser,
}

/// Settings shown in the app (PLAN.md Phase 1 settings store; values live in the library).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppSettings {
    /// Where downloaded originals go.
    pub download_dir: String,
    /// `download_dir` is the default (nothing chosen).
    pub download_dir_is_default: bool,
    /// The view shown last (`library`, `likes`, `feed`, `playlist:<id>`), restored on start.
    pub last_view: Option<String>,
    /// Sidebar categories the user collapsed, by key.
    pub sidebar_collapsed: Vec<String>,
    /// The library file, for information.
    pub library_path: Option<String>,
    /// New feed tracks go into the library automatically (a library setting).
    pub feed_adds_to_library: bool,
    /// Playback volume, 0 to 100.
    pub volume: u8,
    pub muted: bool,
    /// Keyboard shortcut overrides: action id to binding (`""` = unbound).
    pub keybindings: std::collections::BTreeMap<String, String>,
    /// The library table's columns and sort order.
    pub track_table: TrackTableLayout,
    /// The crate tracks were added to last (id), the target of "add to last-used crate".
    pub last_crate: Option<String>,
    /// How musical keys are shown.
    pub key_notation: KeyNotation,
}

/// One automatic backup of the library file.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Backup {
    pub path: String,
    /// Unix ms.
    pub created_at: i64,
    /// `startup`, `daily` or `pre-migration`.
    pub reason: String,
}

/// The backup folder and what is in it, newest first.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Backups {
    pub folder: String,
    pub backups: Vec<Backup>,
}

/// What an import changed (also sent as `library-synced` after an automatic sync).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportResult {
    pub account: String,
    /// Anything at all changed in the library.
    pub changed: bool,
    /// What changed, e.g. "2 new likes, 1 playlist changed"; empty if nothing did.
    pub changes: String,
}

impl From<ImportSummary> for ImportResult {
    fn from(summary: ImportSummary) -> Self {
        Self {
            changed: summary.changed(),
            changes: summary.changes(),
            account: summary.account,
        }
    }
}
