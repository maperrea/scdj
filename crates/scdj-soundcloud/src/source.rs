//! The `SoundCloudSource` interface (PLAN.md Phase 2) and the domain types it returns.
//!
//! Everything outside this crate works with these types, never with the api-v2 response
//! types in [`crate::models`], so another backend (e.g. the official API, if an app is
//! ever approved) can be added without touching the rest of ScDJ. Track, user, and
//! playlist ids are the same in both APIs.
//!
//! The api-v2 backend is [`crate::Client`] (see `api_v2.rs`).

use async_trait::async_trait;
use serde::Serialize;
use ts_rs::TS;

use crate::error::Result;
use crate::models;
use crate::stream::StreamInfo;

/// Access to SoundCloud: profiles, likes, playlists, streams, and original downloads.
#[async_trait]
pub trait SoundCloudSource: Send + Sync {
    /// A session token is set (signed-in mode).
    fn is_signed_in(&self) -> bool;

    /// The signed-in user (needs a session).
    async fn me(&self) -> Result<ScUser>;

    /// A profile URL or bare permalink (e.g. `forss`).
    async fn resolve_user(&self, profile: &str) -> Result<ScUser>;

    /// A track URL (`https://soundcloud.com/artist/track`).
    async fn resolve_track(&self, url: &str) -> Result<ScTrack>;

    async fn track(&self, track_id: u64) -> Result<ScTrack>;

    /// Full tracks for the given ids; ids SoundCloud doesn't return are left out.
    async fn tracks(&self, track_ids: &[u64]) -> Result<Vec<ScTrack>>;

    /// A user's liked tracks, newest first; `max` stops early.
    async fn track_likes(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrackLike>>;

    /// A user's liked playlists and albums, newest first.
    async fn playlist_likes(&self, user_id: u64) -> Result<Vec<ScPlaylistLike>>;

    /// A playlist or album by id (its track list may be incomplete, see
    /// [`ScPlaylist::tracks`]).
    async fn playlist(&self, playlist_id: u64) -> Result<ScPlaylist>;

    /// Playlists and albums a user created.
    async fn user_playlists(&self, user_id: u64) -> Result<Vec<ScPlaylist>>;

    /// All tracks of a playlist, fully loaded and in order. Tracks SoundCloud no longer
    /// returns (deleted, private) stay stubs ([`ScTrack::stub`]).
    async fn playlist_tracks(&self, playlist: &ScPlaylist) -> Result<Vec<ScTrack>>;

    /// The signed-in user's feed: tracks and playlists posted or reposted by the accounts
    /// they follow, newest first (needs a session). Stops at the first item posted at or
    /// before `since` (ISO 8601), or after `max` items.
    async fn feed(&self, since: Option<&str>, max: usize) -> Result<Vec<ScFeedItem>>;

    /// The accounts a user follows.
    async fn followings(&self, user_id: u64) -> Result<Vec<ScUser>>;

    /// A user's newest uploads (up to `max`), newest first. Only the first few pages are
    /// read, so an account whose uploads are mostly hidden may return fewer.
    async fn user_tracks(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrack>>;

    /// Tracks matching `query` (as soundcloud.com's search): `limit` of them from
    /// `offset` on.
    async fn search_tracks(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<ScSearchPage<ScTrack>>;

    /// People matching `query`.
    async fn search_users(&self, query: &str, limit: usize) -> Result<Vec<ScUser>>;

    /// Playlists and albums matching `query`.
    async fn search_playlists(&self, query: &str, limit: usize) -> Result<Vec<ScPlaylist>>;

    /// What a soundcloud.com URL (track, profile, playlist) points to.
    async fn resolve_url(&self, url: &str) -> Result<ScResolved>;

    /// A short-lived URL of the best playable stream. Never a DRM-protected one: such
    /// tracks fail with [`Error::NoPlayableStream`](crate::Error::NoPlayableStream).
    async fn stream(&self, track: &ScTrack) -> Result<StreamInfo>;

    /// A short-lived URL of the original file, for tracks whose uploader enabled
    /// downloads ([`ScTrack::download`]); needs a session.
    async fn download_url(&self, track: &ScTrack) -> Result<String>;
}

/// One page of search results.
#[derive(Debug, Clone, Default)]
pub struct ScSearchPage<T> {
    pub items: Vec<T>,
    /// There are more results after this page.
    pub more: bool,
}

/// What a soundcloud.com URL points to.
#[derive(Debug, Clone)]
pub enum ScResolved {
    Track(ScTrack),
    User(ScUser),
    Playlist(ScPlaylist),
}

impl ScResolved {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Track(_) => "track",
            Self::User(_) => "user",
            Self::Playlist(_) => "playlist",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ScUser {
    pub id: u64,
    pub username: String,
    pub permalink: Option<String>,
    pub permalink_url: Option<String>,
    pub full_name: Option<String>,
    pub avatar_url: Option<String>,
    pub city: Option<String>,
    pub country_code: Option<String>,
    pub followers_count: Option<u64>,
    pub followings_count: Option<u64>,
    pub likes_count: Option<u64>,
    pub playlist_likes_count: Option<u64>,
    pub playlist_count: Option<u64>,
    pub track_count: Option<u64>,
}

/// Whether a track can be streamed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Playability {
    /// The whole track.
    Full,
    /// Only a 30-second preview (e.g. SoundCloud Go+ content).
    Preview,
    /// Not playable (e.g. geo-blocked).
    Blocked,
    /// Very likely only available DRM-protected, which ScDJ never plays. Judged from the
    /// stream formats offered; only playing it tells for sure.
    Drm,
    /// Unknown (e.g. a stub).
    #[default]
    Unknown,
}

/// Whether the uploader's original file can be downloaded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginalDownload {
    /// The uploader hasn't enabled downloads.
    #[default]
    NotEnabled,
    Available,
    /// Enabled, but the uploader's download limit is used up.
    LimitReached,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScTrack {
    pub id: u64,
    /// Only the id is known: not loaded yet (e.g. a playlist entry before
    /// [`SoundCloudSource::playlist_tracks`]), or deleted or private on SoundCloud.
    pub stub: bool,
    pub title: String,
    /// The credited artist if the uploader set one, otherwise the uploader's name.
    pub artist: String,
    pub uploader: Option<ScUser>,
    pub permalink_url: Option<String>,
    /// Full length in milliseconds (also for previews); 0 if unknown.
    pub duration_ms: u64,
    pub genre: Option<String>,
    /// SoundCloud's tags as entered: space-separated, multi-word tags in quotes.
    pub tag_list: Option<String>,
    pub label_name: Option<String>,
    pub release_date: Option<String>,
    /// When it was uploaded.
    pub created_at: Option<String>,
    /// When it was published: later than `created_at` for scheduled releases.
    pub display_date: Option<String>,
    pub description: Option<String>,
    pub artwork_url: Option<String>,
    pub waveform_url: Option<String>,
    /// A "buy" or free-download link set by the uploader.
    pub purchase_url: Option<String>,
    pub purchase_title: Option<String>,
    pub isrc: Option<String>,
    pub playability: Playability,
    pub download: OriginalDownload,
    pub playback_count: Option<u64>,
    pub likes_count: Option<u64>,
    /// What the api-v2 backend needs to stream or download the track: only its `media`,
    /// `track_authorization`, and `secret_token` are set.
    #[serde(skip)]
    pub(crate) api: Box<models::Track>,
}

impl ScTrack {
    pub fn is_downloadable(&self) -> bool {
        self.download == OriginalDownload::Available
    }
}

/// The tags in a SoundCloud `tag_list`: space-separated, multi-word tags in double quotes
/// (`techno "hard techno" berlin`). Empty tags and duplicates are dropped.
pub fn parse_tag_list(tag_list: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let mut rest = tag_list.trim();
    while !rest.is_empty() {
        let (tag, after) = match rest.strip_prefix('"') {
            Some(quoted) => match quoted.find('"') {
                Some(end) => (&quoted[..end], &quoted[end + 1..]),
                None => (quoted, ""), // unclosed quote: the rest is one tag
            },
            None => match rest.find(char::is_whitespace) {
                Some(end) => (&rest[..end], &rest[end..]),
                None => (rest, ""),
            },
        };
        let tag = tag.trim();
        if !tag.is_empty() && !tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
            tags.push(tag.to_string());
        }
        rest = after.trim_start();
    }
    tags
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScPlaylist {
    pub id: u64,
    pub title: String,
    pub permalink_url: Option<String>,
    pub description: Option<String>,
    pub artwork_url: Option<String>,
    pub genre: Option<String>,
    pub tag_list: Option<String>,
    pub created_at: Option<String>,
    pub last_modified: Option<String>,
    /// Total length in milliseconds, if known.
    pub duration_ms: Option<u64>,
    pub track_count: u64,
    /// An album, EP, single, or compilation rather than a plain playlist.
    pub is_album: bool,
    /// e.g. `album`, `ep`, `single`, `compilation`; `None` for plain playlists.
    pub set_type: Option<String>,
    pub public: Option<bool>,
    pub likes_count: Option<u64>,
    pub owner: Option<ScUser>,
    /// The tracks as listed: may be incomplete or contain stubs; use
    /// [`SoundCloudSource::playlist_tracks`] for all of them.
    pub tracks: Vec<ScTrack>,
    /// Private playlists shared by link need it to load their tracks.
    #[serde(skip)]
    pub(crate) secret_token: Option<String>,
}

impl ScPlaylist {
    /// The token a private playlist shared by link needs, to store with a mirror.
    pub fn secret_token(&self) -> Option<&str> {
        self.secret_token.as_deref()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScTrackLike {
    /// When the like was made (ISO 8601).
    pub liked_at: Option<String>,
    pub track: ScTrack,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScPlaylistLike {
    /// When the like was made (ISO 8601).
    pub liked_at: Option<String>,
    pub playlist: ScPlaylist,
}

/// An entry of the signed-in user's feed.
#[derive(Debug, Clone, Serialize)]
pub struct ScFeedItem {
    /// When it was posted or reposted (ISO 8601).
    pub created_at: Option<String>,
    /// Reposted by [`Self::by`] rather than posted.
    pub repost: bool,
    /// Who posted or reposted it.
    pub by: Option<ScUser>,
    pub entry: ScFeedEntry,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScFeedEntry {
    Track(ScTrack),
    /// A playlist or album; its track list may be incomplete, see [`ScPlaylist::tracks`].
    Playlist(ScPlaylist),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_soundcloud_tag_lists() {
        assert_eq!(
            parse_tag_list(r#"techno "hard techno" berlin  Techno "" "#),
            ["techno", "hard techno", "berlin"]
        );
        assert_eq!(
            parse_tag_list(r#"dub "unclosed tag"#),
            ["dub", "unclosed tag"]
        );
        assert!(parse_tag_list("   ").is_empty());
    }
}
