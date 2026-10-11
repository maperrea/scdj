//! Data sent to the UI. The TypeScript types in `packages/types/src/generated/` are
//! generated from these structs by ts-rs (output directory set in `.cargo/config.toml`):
//! run `cargo test -p scdj-desktop` after changes.

use scdj_soundcloud::{Availability, Playlist, Track, User};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The account the app is logged in with.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Account {
    #[ts(type = "number")]
    pub id: u64,
    pub username: String,
    pub permalink_url: Option<String>,
    pub avatar_url: Option<String>,
    #[ts(type = "number | null")]
    pub likes_count: Option<u64>,
    #[ts(type = "number | null")]
    pub playlist_count: Option<u64>,
}

impl From<&User> for Account {
    fn from(user: &User) -> Self {
        Self {
            id: user.id,
            username: user.username().to_string(),
            permalink_url: user.permalink_url.clone(),
            avatar_url: user.avatar_url.clone(),
            likes_count: user.likes_count,
            playlist_count: user.playlist_count,
        }
    }
}

/// Login state.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionState {
    pub account: Option<Account>,
    /// The session comes from the `SCDJ_SC_OAUTH_TOKEN` environment variable.
    pub from_env: bool,
    /// Why there's no account although a session was saved (e.g. it expired).
    pub problem: Option<String>,
    /// Set when the session is saved in a file because no system keychain is running.
    pub storage_warning: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Playability {
    Full,
    /// Only a 30-second preview.
    Preview,
    Blocked,
    /// Only available DRM-protected on SoundCloud, which ScDJ never plays. Guessed from
    /// the stream formats, then confirmed (or corrected) when playing is tried.
    Drm,
    Unknown,
}

/// A track as shown in a list.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackRow {
    #[ts(type = "number")]
    pub id: u64,
    pub title: String,
    pub artist: String,
    #[ts(type = "number")]
    pub duration_ms: u64,
    pub genre: Option<String>,
    pub artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    pub playability: Playability,
    /// The uploader allows downloading the original file.
    pub downloadable: bool,
    pub purchase_url: Option<String>,
    pub purchase_title: Option<String>,
    /// When it was liked (for like lists).
    pub liked_at: Option<String>,
    /// Deleted or private on SoundCloud: only the id is known.
    pub unavailable: bool,
}

impl TrackRow {
    /// Applies what playing the track showed (DRM-only or not), which beats the guess.
    pub fn with_drm_result(mut self, drm_only: Option<bool>) -> Self {
        match drm_only {
            Some(true) => self.playability = Playability::Drm,
            Some(false) if self.playability == Playability::Drm => {
                self.playability = Playability::Full
            }
            _ => {}
        }
        self
    }

    pub fn new(track: &Track, liked_at: Option<String>) -> Self {
        Self {
            id: track.id,
            title: track.title().to_string(),
            artist: track.artist().to_string(),
            duration_ms: track.duration_ms(),
            genre: track.genre.clone().filter(|g| !g.trim().is_empty()),
            artwork_url: track
                .artwork_url
                .clone()
                .or_else(|| track.user.as_ref().and_then(|u| u.avatar_url.clone())),
            permalink_url: track.permalink_url.clone(),
            playability: match track.availability() {
                Availability::Blocked => Playability::Blocked,
                _ if scdj_soundcloud::stream::likely_drm_only(track) => Playability::Drm,
                Availability::Full => Playability::Full,
                Availability::Preview => Playability::Preview,
                Availability::Unknown => Playability::Unknown,
            },
            downloadable: track.is_downloadable(),
            purchase_url: track.purchase_url.clone().filter(|u| !u.is_empty()),
            purchase_title: track.purchase_title.clone().filter(|t| !t.is_empty()),
            liked_at,
            unavailable: track.is_stub(),
        }
    }

    /// A track from the local library (`scdj-core`).
    pub fn from_library(track: &scdj_core::Track) -> Self {
        Self {
            // Playing and downloading go by SoundCloud id; every library track comes
            // from SoundCloud so far.
            id: track.sc_track_id.unwrap_or_default(),
            title: track.title().to_string(),
            artist: track.artist().to_string(),
            duration_ms: track.sc_duration_ms.unwrap_or_default(),
            genre: track.sc_genre.clone().filter(|g| !g.trim().is_empty()),
            artwork_url: track.sc_artwork_url.clone(),
            permalink_url: track.sc_permalink_url.clone(),
            playability: match track.sc_policy.as_deref() {
                Some("ALLOW" | "MONETIZE") => Playability::Full,
                Some("SNIP") => Playability::Preview,
                Some("BLOCK") => Playability::Blocked,
                _ => Playability::Unknown,
            },
            downloadable: track.sc_downloadable == Some(true),
            purchase_url: track.sc_purchase_url.clone().filter(|u| !u.is_empty()),
            purchase_title: track.sc_purchase_title.clone().filter(|t| !t.is_empty()),
            liked_at: None,
            unavailable: !track.sc_available,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlaylistRow {
    #[ts(type = "number")]
    pub id: u64,
    pub title: String,
    pub owner: Option<String>,
    #[ts(type = "number")]
    pub track_count: u64,
    pub artwork_url: Option<String>,
    /// `album`, `ep`, … or empty for plain playlists.
    pub set_type: Option<String>,
    pub private: bool,
    pub liked_at: Option<String>,
}

impl PlaylistRow {
    pub fn new(playlist: &Playlist, liked_at: Option<String>) -> Self {
        Self {
            id: playlist.id,
            title: playlist.title().to_string(),
            owner: playlist.user.as_ref().map(|u| u.username().to_string()),
            track_count: playlist.track_count(),
            artwork_url: playlist.artwork_url.clone(),
            set_type: playlist.set_type.clone().filter(|t| !t.is_empty()),
            private: playlist.sharing.as_deref() == Some("private"),
            liked_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Playlists {
    pub own: Vec<PlaylistRow>,
    pub liked: Vec<PlaylistRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlaybackStatus {
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Error,
}

/// What the player is doing; sent as the `playback` event several times a second.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlaybackState {
    pub status: PlaybackStatus,
    #[ts(type = "number | null")]
    pub track_id: Option<u64>,
    #[ts(type = "number")]
    pub position_ms: u64,
    #[ts(type = "number | null")]
    pub duration_ms: Option<u64>,
    /// e.g. "AAC 160 kbps, HLS".
    pub stream: Option<String>,
    pub preview_only: bool,
    pub error: Option<String>,
    /// The track turned out to be DRM-only (with status `error`).
    pub drm_only: bool,
}

impl PlaybackState {
    pub fn idle() -> Self {
        Self {
            status: PlaybackStatus::Idle,
            track_id: None,
            position_ms: 0,
            duration_ms: None,
            stream: None,
            preview_only: false,
            error: None,
            drm_only: false,
        }
    }
}

/// Download progress; sent as the `download-progress` event.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DownloadProgress {
    #[ts(type = "number")]
    pub track_id: u64,
    #[ts(type = "number")]
    pub done: u64,
    #[ts(type = "number | null")]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DownloadResult {
    #[ts(type = "number")]
    pub track_id: u64,
    pub path: String,
    /// e.g. "wav", "flac", "mp3".
    pub format: String,
    pub lossless: Option<bool>,
    #[ts(type = "number")]
    pub size: u64,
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
    /// The view shown last (`library`, `likes`, `playlist:<id>`), restored on start.
    pub last_view: Option<String>,
    /// The library file, for information.
    pub library_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(protocols: &[&str]) -> Track {
        let transcodings: Vec<_> = protocols
            .iter()
            .map(|protocol| {
                serde_json::json!({
                    "url": format!("https://api/aac_160k/{protocol}"),
                    "preset": "aac_160k",
                    "format": {"protocol": protocol, "mime_type": "audio/mp4; codecs=\"mp4a.40.2\""},
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "id": 1,
            "title": "Tune",
            "policy": "ALLOW",
            "media": {"transcodings": transcodings},
        }))
        .unwrap()
    }

    #[test]
    fn marks_likely_drm_only_tracks_and_applies_play_results() {
        let drm = track(&["ctr-encrypted-hls"]);
        assert_eq!(TrackRow::new(&drm, None).playability, Playability::Drm);
        let plain = track(&["hls", "ctr-encrypted-hls"]);
        assert_eq!(TrackRow::new(&plain, None).playability, Playability::Full);

        // Playing it beats the guess, both ways.
        let played = TrackRow::new(&drm, None).with_drm_result(Some(false));
        assert_eq!(played.playability, Playability::Full);
        let failed = TrackRow::new(&plain, None).with_drm_result(Some(true));
        assert_eq!(failed.playability, Playability::Drm);
        let untried = TrackRow::new(&drm, None).with_drm_result(None);
        assert_eq!(untried.playability, Playability::Drm);
    }
}
