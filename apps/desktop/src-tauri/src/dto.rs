//! Data sent to the UI. The TypeScript types in `packages/types/src/generated/` are
//! generated from these structs by ts-rs (output directory set in `.cargo/config.toml`):
//! run `cargo test -p scdj-desktop` after changes.

use scdj_soundcloud::{Playability as ScPlayability, ScPlaylist, ScTrack, ScUser};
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

impl From<&ScUser> for Account {
    fn from(user: &ScUser) -> Self {
        Self {
            id: user.id,
            username: user.username.clone(),
            permalink_url: user.permalink_url.clone(),
            avatar_url: user.avatar_url.clone(),
            likes_count: user.likes_count,
            playlist_count: user.playlist_count,
        }
    }
}

impl From<&Account> for scdj_core::SessionAccount {
    fn from(account: &Account) -> Self {
        Self {
            sc_user_id: account.id,
            username: account.username.clone(),
            permalink_url: account.permalink_url.clone(),
            avatar_url: account.avatar_url.clone(),
            likes_count: account.likes_count,
            playlist_count: account.playlist_count,
        }
    }
}

impl From<scdj_core::SessionAccount> for Account {
    fn from(account: scdj_core::SessionAccount) -> Self {
        Self {
            id: account.sc_user_id,
            username: account.username,
            permalink_url: account.permalink_url,
            avatar_url: account.avatar_url,
            likes_count: account.likes_count,
            playlist_count: account.playlist_count,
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
    /// SoundCloud couldn't be reached; `account` is the one remembered from last time.
    pub offline: bool,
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
    /// Listed in the library (`false` for tracks only seen in the feed, and for tracks
    /// shown live from SoundCloud).
    pub in_library: bool,
    /// Set for tracks in the feed list.
    pub feed: Option<FeedEntry>,
    /// How often it was played (0 for tracks not stored in the library).
    #[ts(type = "number")]
    pub play_count: i64,
    /// When it was last played (unix ms).
    #[ts(type = "number | null")]
    pub last_played_at: Option<i64>,
    /// Ids of the user's tags on it (empty for tracks not stored in the library).
    pub tag_ids: Vec<String>,
}

/// A group of user tags.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagCategoryDto {
    pub id: String,
    pub name: String,
    /// `#rrggbb`.
    pub color: Option<String>,
    pub is_exclusive: bool,
    pub tags: Vec<TagDto>,
    /// Library tracks that have any of its tags.
    #[ts(type = "number")]
    pub track_count: u64,
}

/// A user tag.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagDto {
    pub id: String,
    pub category_id: String,
    pub name: String,
    /// `#rrggbb`.
    pub color: Option<String>,
    /// `"1"` to `"9"`.
    pub hotkey: Option<String>,
    #[ts(type = "number")]
    pub track_count: u64,
}

impl From<&scdj_core::TagCategory> for TagCategoryDto {
    fn from(category: &scdj_core::TagCategory) -> Self {
        Self {
            id: category.id.clone(),
            name: category.name.clone(),
            color: category.color.clone(),
            is_exclusive: category.is_exclusive,
            tags: category
                .tags
                .iter()
                .map(|tag| TagDto {
                    id: tag.id.clone(),
                    category_id: tag.category_id.clone(),
                    name: tag.name.clone(),
                    color: tag.color.clone(),
                    hotkey: tag.hotkey.clone(),
                    track_count: tag.track_count,
                })
                .collect(),
            track_count: category.track_count,
        }
    }
}

/// A track's tags after tagging, so the UI can update its rows in place.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackTagsDto {
    /// SoundCloud id, like [`TrackRow::id`].
    #[ts(type = "number")]
    pub id: u64,
    pub tag_ids: Vec<String>,
    pub in_library: bool,
}

/// A play was recorded; sent as the `play-recorded` event.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayRecorded {
    #[ts(type = "number")]
    pub track_id: u64,
    #[ts(type = "number")]
    pub play_count: i64,
    #[ts(type = "number")]
    pub last_played_at: i64,
}

/// Which tracks a library listing shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LibraryScope {
    #[default]
    All,
    /// Never played: by the live play count, or (`as_of` a mark from `play_history_mark`)
    /// as the history was then, so a paged list doesn't shift while tracks get played.
    #[serde(rename_all = "camelCase")]
    NotHeard {
        #[ts(type = "number | null")]
        as_of: Option<i64>,
    },
    /// Library tracks without any user tag; with `as_of` a mark from `tag_mark`, tracks
    /// tagged since still count, so a paged list doesn't shift while tagging.
    #[serde(rename_all = "camelCase")]
    Untagged {
        #[ts(type = "number | null")]
        as_of: Option<i64>,
    },
    /// Library tracks with the tag.
    #[serde(rename_all = "camelCase")]
    Tag { tag_id: String },
    /// Library tracks with any tag of the category.
    #[serde(rename_all = "camelCase")]
    TagCategory { category_id: String },
}

impl From<LibraryScope> for scdj_core::TrackScope {
    fn from(scope: LibraryScope) -> Self {
        match scope {
            LibraryScope::All => Self::All,
            LibraryScope::NotHeard { as_of } => Self::NotHeard { as_of },
            LibraryScope::Untagged { as_of } => Self::Untagged { as_of },
            LibraryScope::Tag { tag_id } => Self::Tag { tag_id },
            LibraryScope::TagCategory { category_id } => Self::TagCategory { category_id },
        }
    }
}

/// Everything known about one track, for the detail panel (besides its [`TrackRow`]).
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackDetails {
    #[ts(type = "number")]
    pub id: u64,
    /// Who uploaded it (may differ from the credited artist).
    pub uploader: Option<String>,
    pub uploader_url: Option<String>,
    /// SoundCloud tags.
    pub tags: Vec<String>,
    pub label: Option<String>,
    /// The release date (ISO) if SoundCloud has one, otherwise the release year.
    pub released: Option<String>,
    /// When it was uploaded (ISO).
    pub uploaded_at: Option<String>,
    pub description: Option<String>,
    /// Your BPM if set, otherwise SoundCloud's.
    pub bpm: Option<f64>,
    #[ts(type = "number | null")]
    pub plays: Option<u64>,
    #[ts(type = "number | null")]
    pub likes: Option<u64>,
    /// When you liked it (from the library).
    pub liked_at: Option<String>,
    pub in_library: bool,
    /// Your saved playlists it's in.
    pub playlists: Vec<PlaylistRef>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlaylistRef {
    #[ts(type = "number")]
    pub id: u64,
    pub title: String,
}

/// What the feed knows about a track.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedEntry {
    /// When it was (last) posted or reposted.
    pub posted_at: Option<String>,
    /// Set when it's only in the feed because someone reposted it.
    pub reposted_by: Option<String>,
    pub seen: bool,
}

impl From<scdj_core::FeedEntry> for FeedEntry {
    fn from(entry: scdj_core::FeedEntry) -> Self {
        Self {
            posted_at: entry.posted_at,
            reposted_by: entry.reposted_by,
            seen: entry.seen,
        }
    }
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

    pub fn new(track: &ScTrack, liked_at: Option<String>) -> Self {
        Self {
            id: track.id,
            title: track.title.clone(),
            artist: track.artist.clone(),
            duration_ms: track.duration_ms,
            genre: track.genre.clone(),
            artwork_url: track
                .artwork_url
                .clone()
                .or_else(|| track.uploader.as_ref().and_then(|u| u.avatar_url.clone())),
            permalink_url: track.permalink_url.clone(),
            playability: match track.playability {
                ScPlayability::Full => Playability::Full,
                ScPlayability::Preview => Playability::Preview,
                ScPlayability::Blocked => Playability::Blocked,
                ScPlayability::Drm => Playability::Drm,
                ScPlayability::Unknown => Playability::Unknown,
            },
            downloadable: track.is_downloadable(),
            purchase_url: track.purchase_url.clone(),
            purchase_title: track.purchase_title.clone(),
            liked_at,
            unavailable: track.stub,
            in_library: false,
            feed: None,
            play_count: 0,
            last_played_at: None,
            tag_ids: Vec::new(),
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
            playability: library_playability(track),
            downloadable: track.sc_downloadable == Some(true),
            purchase_url: track.sc_purchase_url.clone().filter(|u| !u.is_empty()),
            purchase_title: track.sc_purchase_title.clone().filter(|t| !t.is_empty()),
            liked_at: None,
            unavailable: !track.sc_available,
            in_library: track.in_library,
            feed: None,
            play_count: track.play_count,
            last_played_at: track.last_played_at,
            tag_ids: track.tag_ids.clone(),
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
    pub fn new(playlist: &ScPlaylist, liked_at: Option<String>) -> Self {
        Self {
            id: playlist.id,
            title: playlist.title.clone(),
            owner: playlist.owner.as_ref().map(|u| u.username.clone()),
            track_count: playlist.track_count,
            artwork_url: playlist.artwork_url.clone(),
            set_type: playlist.set_type.clone(),
            private: playlist.public == Some(false),
            liked_at,
        }
    }
}

impl PlaylistRow {
    /// A mirror of a SoundCloud playlist in the library (same id as on SoundCloud).
    pub fn from_library(playlist: &scdj_core::ScPlaylist) -> Self {
        Self {
            id: playlist.sc_playlist_id,
            title: playlist.title.clone(),
            owner: playlist.owner.clone(),
            track_count: playlist.track_count,
            artwork_url: playlist.artwork_url.clone(),
            set_type: playlist.set_type.clone(),
            private: playlist.is_private,
            liked_at: playlist.liked_at.clone(),
        }
    }
}

/// A SoundCloud profile in search results.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UserRow {
    #[ts(type = "number")]
    pub id: u64,
    pub username: String,
    pub full_name: Option<String>,
    pub permalink_url: Option<String>,
    pub avatar_url: Option<String>,
    pub city: Option<String>,
    #[ts(type = "number | null")]
    pub followers: Option<u64>,
    #[ts(type = "number | null")]
    pub tracks: Option<u64>,
}

impl From<&ScUser> for UserRow {
    fn from(user: &ScUser) -> Self {
        Self {
            id: user.id,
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

/// Results of a SoundCloud search, or of resolving a pasted link (`resolved` set; the
/// one result is in the matching list).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchResults {
    pub tracks: Vec<TrackRow>,
    /// More tracks can be loaded (`search_more_tracks`).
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

/// The SoundCloud account the library belongs to (set by the first import).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LinkedAccount {
    #[ts(type = "number")]
    pub id: u64,
    pub username: String,
    pub permalink_url: Option<String>,
}

/// What the library holds besides its tracks.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryInfo {
    /// `None` until the first import.
    pub account: Option<LinkedAccount>,
    /// Tracks in the feed not seen yet.
    #[ts(type = "number")]
    pub feed_unseen: u64,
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

/// What the library knows about a track's playability: what playing it showed, else
/// the importer's judgement, else (older rows) SoundCloud's policy.
fn library_playability(track: &scdj_core::Track) -> Playability {
    let judged = match track.sc_playability.as_deref() {
        Some("full") => Some(Playability::Full),
        Some("preview") => Some(Playability::Preview),
        Some("blocked") => Some(Playability::Blocked),
        Some("drm") => Some(Playability::Drm),
        Some(_) => Some(Playability::Unknown),
        None => None,
    };
    let judged = judged.unwrap_or(match track.sc_policy.as_deref() {
        Some("ALLOW" | "MONETIZE") => Playability::Full,
        Some("SNIP") => Playability::Preview,
        Some("BLOCK") => Playability::Blocked,
        _ => Playability::Unknown,
    });
    match track.sc_drm_only {
        Some(true) => Playability::Drm,
        Some(false) if judged == Playability::Drm => Playability::Full,
        _ => judged,
    }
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
    #[ts(type = "number")]
    pub likes: u64,
    #[ts(type = "number")]
    pub new_likes: u64,
    #[ts(type = "number")]
    pub unliked: u64,
    #[ts(type = "number")]
    pub playlists: u64,
    #[ts(type = "number")]
    pub new_playlists: u64,
    #[ts(type = "number")]
    pub updated_playlists: u64,
    #[ts(type = "number")]
    pub removed_playlists: u64,
    #[ts(type = "number")]
    pub tracks: u64,
    #[ts(type = "number")]
    pub new_tracks: u64,
    #[ts(type = "number")]
    pub updated_tracks: u64,
    /// Tracks that came into the feed, and those in it not seen yet.
    #[ts(type = "number")]
    pub new_in_feed: u64,
    #[ts(type = "number")]
    pub feed_unseen: u64,
}

impl From<scdj_core::import::ImportSummary> for ImportResult {
    fn from(s: scdj_core::import::ImportSummary) -> Self {
        Self {
            changed: s.changed(),
            changes: s.changes(),
            account: s.account,
            likes: s.likes,
            new_likes: s.new_likes,
            unliked: s.unliked,
            playlists: s.playlists,
            new_playlists: s.new_playlists,
            updated_playlists: s.updated_playlists,
            removed_playlists: s.removed_playlists,
            tracks: s.tracks,
            new_tracks: s.new_tracks,
            updated_tracks: s.updated_tracks,
            new_in_feed: s.new_in_feed,
            feed_unseen: s.feed_unseen,
        }
    }
}

/// A background job (import, sync, download) for the jobs drawer.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JobInfo {
    #[ts(type = "number")]
    pub id: u64,
    pub kind: JobKind,
    pub title: String,
    pub status: JobStatus,
    /// What it's doing now, e.g. "Fetching likes…".
    pub step: Option<String>,
    /// How far the current step got (bytes, playlists, …), out of `total` if known.
    #[ts(type = "number | null")]
    pub done: Option<u64>,
    #[ts(type = "number | null")]
    pub total: Option<u64>,
    /// What it did, once done, e.g. "2 new likes".
    pub outcome: Option<String>,
    pub error: Option<String>,
    /// The track it's about, if any.
    #[ts(type = "number | null")]
    pub track_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum JobKind {
    Import,
    Sync,
    Download,
    Artwork,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum JobStatus {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// A change to the job list; sent as the `job` event.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "change")]
#[ts(export)]
pub enum JobEvent {
    Updated {
        job: JobInfo,
    },
    Removed {
        #[ts(type = "number")]
        id: u64,
    },
}

impl From<scdj_core::JobInfo> for JobInfo {
    fn from(job: scdj_core::JobInfo) -> Self {
        Self {
            id: job.id,
            kind: match job.kind {
                scdj_core::JobKind::Import => JobKind::Import,
                scdj_core::JobKind::Sync => JobKind::Sync,
                scdj_core::JobKind::Download => JobKind::Download,
                scdj_core::JobKind::Artwork => JobKind::Artwork,
            },
            title: job.title,
            status: match job.status {
                scdj_core::JobStatus::Queued => JobStatus::Queued,
                scdj_core::JobStatus::Running => JobStatus::Running,
                scdj_core::JobStatus::Done => JobStatus::Done,
                scdj_core::JobStatus::Failed => JobStatus::Failed,
                scdj_core::JobStatus::Cancelled => JobStatus::Cancelled,
            },
            step: job.step,
            done: job.done,
            total: job.total,
            outcome: job.outcome,
            error: job.error,
            track_id: job.track_id,
        }
    }
}

impl From<scdj_core::JobEvent> for JobEvent {
    fn from(event: scdj_core::JobEvent) -> Self {
        match event {
            scdj_core::JobEvent::Updated { job } => Self::Updated { job: job.into() },
            scdj_core::JobEvent::Removed { id } => Self::Removed { id },
        }
    }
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
    #[ts(type = "Record<string, string>")]
    pub keybindings: std::collections::BTreeMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(protocols: &[&str]) -> ScTrack {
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
        .map(scdj_soundcloud::models::Track::into)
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
