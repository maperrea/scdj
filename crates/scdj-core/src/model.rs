//! Library data as the rest of the app sees it.

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use scdj_platform::VolumeKind;
use scdj_soundcloud::ScUser;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// SoundCloud's data for one track, as stored in the `sc_*` columns.
///
/// A track that SoundCloud no longer returns in full (deleted or private; a "stub") is
/// recorded with `available: false`; its stored metadata is then left as it was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScTrackData {
    pub sc_track_id: u64,
    pub available: bool,
    pub permalink_url: Option<String>,
    pub user_id: Option<u64>,
    pub user_name: Option<String>,
    pub title: Option<String>,
    /// The credited artist (publisher metadata), if the uploader set one.
    pub artist: Option<String>,
    pub artwork_url: Option<String>,
    pub waveform_url: Option<String>,
    pub genre: Option<String>,
    pub tag_list: Option<String>,
    pub bpm: Option<f64>,
    pub label_name: Option<String>,
    pub release_year: Option<i32>,
    pub duration_ms: Option<u64>,
    /// `ALLOW`, `MONETIZE`, `SNIP` or `BLOCK`.
    pub policy: Option<String>,
    pub streamable: Option<bool>,
    pub downloadable: Option<bool>,
    pub purchase_url: Option<String>,
    pub purchase_title: Option<String>,
    /// `full`, `preview`, `blocked`, `drm` (likely DRM-only), or `unknown`, as judged by
    /// the SoundCloud backend.
    #[serde(default)]
    pub playability: Option<String>,
}

/// One liked track, for [`Command::SetScLikes`](crate::Command::SetScLikes).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScLikeData {
    pub sc_track_id: u64,
    /// SoundCloud's timestamp (ISO 8601).
    pub liked_at: Option<String>,
}

/// The mirror of a SoundCloud playlist or album, with its tracks in order (see
/// [`Command::SetScPlaylists`](crate::Command::SetScPlaylists)).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScPlaylistData {
    pub sc_playlist_id: u64,
    pub title: String,
    pub owner: Option<String>,
    pub artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    /// `album`, `ep`, … ; `None` for plain playlists.
    pub set_type: Option<String>,
    /// Needed to load a private playlist shared by link.
    pub secret_token: Option<String>,
    pub is_private: bool,
    pub is_own: bool,
    pub is_liked: bool,
    pub liked_at: Option<String>,
    pub track_count: u64,
    pub last_modified: Option<String>,
    /// Position in SoundCloud's list (own and liked playlists counted separately).
    pub sort: i64,
    /// The playlist's tracks in order (they must be in the library).
    pub sc_track_ids: Vec<u64>,
}

/// How a track came into the feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeedSource {
    /// Posted (uploaded) by an account the user follows.
    Following,
    /// Reposted by an account the user follows.
    Repost,
}

/// As stored in `feed_item.source`.
impl ToSql for FeedSource {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self {
            Self::Following => "following",
            Self::Repost => "repost",
        }
        .into())
    }
}

impl FromSql for FeedSource {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "following" => Ok(Self::Following),
            "repost" => Ok(Self::Repost),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

/// A track that came into the feed, for
/// [`Command::AddFeedItems`](crate::Command::AddFeedItems).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedItemData {
    /// The track (it must be in the library).
    pub sc_track_id: u64,
    pub source: FeedSource,
    /// When it was posted or reposted (SoundCloud's time, ISO 8601).
    pub sc_created_at: Option<String>,
    /// Who posted or reposted it (SoundCloud username).
    pub by: Option<String>,
}

/// What the feed knows about one of its tracks.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedEntry {
    /// When it was (last) posted or reposted (SoundCloud's time, ISO 8601).
    pub posted_at: Option<String>,
    /// Set when it's only in the feed because someone reposted it.
    pub reposted_by: Option<String>,
    pub seen: bool,
}

/// The SoundCloud account a library belongs to (set by the first import).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LinkedAccount {
    pub sc_user_id: u64,
    pub username: String,
    pub permalink_url: Option<String>,
}

/// The account of the saved SoundCloud login, remembered on this device so the app can
/// show who's logged in while SoundCloud can't be reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "Account")]
pub struct SessionAccount {
    pub sc_user_id: u64,
    pub username: String,
    pub permalink_url: Option<String>,
    pub avatar_url: Option<String>,
    pub likes_count: Option<u64>,
    pub playlist_count: Option<u64>,
}

impl From<&ScUser> for SessionAccount {
    fn from(user: &ScUser) -> Self {
        Self {
            sc_user_id: user.id,
            username: user.username.clone(),
            permalink_url: user.permalink_url.clone(),
            avatar_url: user.avatar_url.clone(),
            likes_count: user.likes_count,
            playlist_count: user.playlist_count,
        }
    }
}

/// A track in the library: SoundCloud's data plus the user's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub created_at: i64,
    pub updated_at: i64,

    pub sc_track_id: Option<u64>,
    pub sc_available: bool,
    pub sc_permalink_url: Option<String>,
    pub sc_user_name: Option<String>,
    pub sc_title: Option<String>,
    pub sc_artist: Option<String>,
    pub sc_artwork_url: Option<String>,
    pub sc_genre: Option<String>,
    pub sc_label_name: Option<String>,
    pub sc_bpm: Option<f64>,
    pub sc_duration_ms: Option<u64>,
    pub sc_policy: Option<String>,
    pub sc_downloadable: Option<bool>,
    pub sc_purchase_url: Option<String>,
    pub sc_purchase_title: Option<String>,
    /// See [`ScTrackData::playability`].
    pub sc_playability: Option<String>,
    /// What trying to play it showed: `Some(true)` DRM-only, `Some(false)` playable.
    pub sc_drm_only: Option<bool>,
    /// Listed in the library; `false` for tracks only seen in the feed.
    pub in_library: bool,

    pub title_override: Option<String>,
    pub artist_override: Option<String>,
    pub remixer: Option<String>,
    pub bpm: Option<f64>,
    pub musical_key: Option<String>,
    pub energy: Option<i64>,
    pub rating: Option<i64>,
    pub color: Option<String>,
    pub comment: Option<String>,
    pub play_count: i64,
    pub last_played_at: Option<i64>,
    /// Ids of the user's tags (not SoundCloud's), in creation order (the UI sorts them for display).
    pub tag_ids: Vec<String>,
    /// When it was liked (SoundCloud's time), if it's liked (not unliked since).
    pub liked_at: Option<String>,
    /// The local file linked to the track on this machine, if any.
    pub local_file: Option<LocalFile>,
}

/// What a track list needs to know about a track's local file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LocalFile {
    /// Lowercase file type: `flac`, `wav`, `aiff`, `mp3`, `m4a`, ...
    pub format: String,
    /// `None` when the format alone doesn't tell.
    pub lossless: Option<bool>,
    /// The `AudioProvider` id that made the file (`soundcloud-download`, `soundcloud-stream`,
    /// `youtube`).
    pub source: String,
}

/// The local audio file linked to a track (see [`Command::SetTrackFile`](crate::Command)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackFileInfo {
    pub path: String,
    /// Lowercase file type: `flac`, `wav`, `aiff`, `mp3`, `m4a`, ...
    pub format: String,
    pub lossless: Option<bool>,
    pub size: u64,
    /// BLAKE3 of the file, hex.
    pub content_hash: String,
    /// The `AudioProvider` id that made the file.
    pub source: String,
    /// For lossy streams.
    pub bitrate_kbps: Option<u32>,
}

/// Whether a crate-tree item holds tracks or other items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CrateKind {
    Folder,
    Crate,
}

impl CrateKind {
    /// The value stored in `crate.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            CrateKind::Folder => "folder",
            CrateKind::Crate => "crate",
        }
    }
}

impl ToSql for CrateKind {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(self.as_str().into())
    }
}

impl FromSql for CrateKind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "folder" => Ok(Self::Folder),
            "crate" => Ok(Self::Crate),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

/// A crate (a local playlist of the user's own) or a folder of crates (PLAN.md P4.7).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Crate {
    pub id: String,
    /// The folder it is in; `None` at the top level.
    pub parent_id: Option<String>,
    pub name: String,
    pub kind: CrateKind,
    /// Live tracks in it (0 for a folder).
    pub track_count: u64,
}

/// The list a saved export copies: a view of the app whose tracks can be listed again later
/// (named like the `View` in packages/ui/src/types.ts). Its JSON is part of a unique key in
/// `saved_export`, so it must stay the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum ExportSource {
    Library,
    Likes,
    NotHeard,
    Untagged,
    /// Tracks with the tag or any tag below it.
    Tag {
        id: String,
    },
    Crate {
        id: String,
    },
    /// The mirror of a SoundCloud playlist (by its id there).
    Playlist {
        id: u64,
    },
}

impl FromSql for ExportSource {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?).map_err(|e| FromSqlError::Other(e.into()))
    }
}

/// What kind of device an export goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DeviceKind {
    Computer,
    Removable,
    Network,
}

impl From<VolumeKind> for DeviceKind {
    fn from(kind: VolumeKind) -> Self {
        match kind {
            VolumeKind::Computer => Self::Computer,
            VolumeKind::Removable => Self::Removable,
            VolumeKind::Network => Self::Network,
        }
    }
}

/// As stored in `saved_export.device_kind`.
impl ToSql for DeviceKind {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self {
            Self::Computer => "computer",
            Self::Removable => "removable",
            Self::Network => "network",
        }
        .into())
    }
}

impl FromSql for DeviceKind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "computer" => Ok(Self::Computer),
            "removable" => Ok(Self::Removable),
            "network" => Ok(Self::Network),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

/// An export to remember (see [`SavedExport`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSavedExport {
    pub source: ExportSource,
    pub name: String,
    pub device_key: String,
    pub device_name: String,
    pub device_kind: DeviceKind,
    pub folder: String,
    pub mount_point: String,
    pub mount_root: String,
}

/// A list copied into a folder, remembered so the songs new in it can be copied later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedExport {
    pub id: String,
    pub source: ExportSource,
    /// What the list was called when it was saved.
    pub name: String,
    /// The `Volume` (scdj-platform) it goes to.
    pub device_key: String,
    pub device_name: String,
    pub device_kind: DeviceKind,
    /// Relative to the root of the device's file system; absolute on this computer.
    pub folder: String,
    /// Where the device was mounted when last seen, and which folder of its file system
    /// showed there.
    pub mount_point: String,
    pub mount_root: String,
    pub created_at: i64,
    /// When it last finished; `None` if it never did.
    pub last_synced_at: Option<i64>,
}

/// A user tag. Tags form a tree (`Techno > Hard Techno > Industrial`); a parent is a
/// normal tag that can be put on tracks too.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Tag {
    pub id: String,
    /// The tag it is under; `None` at the top level.
    pub parent_id: Option<String>,
    pub name: String,
    /// `#rrggbb`.
    pub color: Option<String>,
    /// A track gets at most one of its direct children.
    pub children_exclusive: bool,
    /// `"1"` to `"9"`: the key that toggles it while its parent is the active one
    /// (unique among its siblings; top-level tags have none).
    pub hotkey: Option<String>,
    /// Library tracks that have it or any tag below it.
    pub track_count: u64,
}

/// Which tracks a library listing shows (on top of the text filter). Always limited to
/// tracks in the library.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, rename = "LibraryScope")]
pub enum TrackScope {
    /// Every library track.
    #[default]
    All,
    /// Library tracks never played. With `as_of: None`, by the live play count. With a
    /// mark from `Library::play_history_mark`, as the history was at that mark: tracks
    /// played since still count as not heard, so a paged list doesn't shift while it is
    /// listened to.
    NotHeard { as_of: Option<i64> },
    /// Library tracks without any user tag. With a mark (unix ms, from
    /// `Library::tag_mark`), only tags put on up to then count: tracks tagged since still
    /// count as untagged, so a paged list doesn't shift while it is tagged.
    Untagged { as_of: Option<i64> },
    /// Library tracks with the (live) tag or any tag below it.
    Tag { tag_id: String },
}

/// Which tags a library listing is limited to (on top of the scope and the text filter).
/// Empty `tag_ids` means no filter.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagFilter {
    /// Each id stands for that tag or any tag below it.
    pub tag_ids: Vec<String>,
    /// Tracks need every one of the tags, not just any (deleted tags never match).
    pub match_all: bool,
}

/// Limits on a library listing's BPM, key, energy and rating. An unset bound, or empty
/// `keys`, means no limit on that field; a set bound excludes tracks with no value for
/// it. Reversed bounds are swapped.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ValueFilter {
    /// On the effective BPM (the user's, else SoundCloud's).
    pub bpm_min: Option<f64>,
    pub bpm_max: Option<f64>,
    /// Camelot keys ("8A") or anything `music_key::parse_key` reads; any of them matches.
    /// Keys given but none valid match nothing.
    pub keys: Vec<String>,
    pub energy_min: Option<u8>,
    pub energy_max: Option<u8>,
    pub rating_min: Option<u8>,
    pub rating_max: Option<u8>,
}

/// Which of the library's tracks a listing shows; the default is all of them.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, optional_fields)]
pub struct LibraryQuery {
    /// Only tracks matching every word (full-text: title, artist, uploader, label, genre,
    /// tags, comment).
    pub text: Option<String>,
    #[ts(as = "Option<TrackScope>", optional)]
    pub scope: TrackScope,
    /// Only tracks with any or all of these tags.
    #[ts(as = "Option<TagFilter>", optional)]
    pub tag_filter: TagFilter,
    /// Only tracks within these BPM, key, energy and rating limits.
    #[ts(as = "Option<ValueFilter>", optional)]
    pub value_filter: ValueFilter,
}

/// What a track listing is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SortColumn {
    Title,
    Artist,
    /// The user's BPM, else SoundCloud's.
    Bpm,
    /// By Camelot number, then letter.
    Key,
    Energy,
    Rating,
    Color,
    Genre,
    Duration,
    PlayCount,
    LastPlayed,
    Liked,
    Comment,
}

/// A sort order for a library listing. Empty values always come last, in both directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackSort {
    pub column: SortColumn,
    pub descending: bool,
}

/// A track's play statistics after a play was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayStats {
    pub play_count: i64,
    pub last_played_at: i64,
}

impl Track {
    /// The user's title if set, otherwise SoundCloud's.
    pub fn title(&self) -> &str {
        self.title_override
            .as_deref()
            .or(self.sc_title.as_deref())
            .unwrap_or_default()
    }

    /// The user's artist if set, otherwise the credited artist, otherwise the uploader.
    pub fn artist(&self) -> &str {
        self.artist_override
            .as_deref()
            .or(self.sc_artist.as_deref().filter(|a| !a.trim().is_empty()))
            .or(self.sc_user_name.as_deref())
            .unwrap_or_default()
    }

    /// The user's BPM if set, otherwise SoundCloud's.
    pub fn effective_bpm(&self) -> Option<f64> {
        self.bpm.or(self.sc_bpm)
    }
}

/// One entry of the change log.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub seq: i64,
    pub hlc: String,
    pub device_id: String,
    pub op: String,
    pub entity: String,
    pub entity_id: Option<String>,
    pub data_json: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serde ignores names it doesn't know, so a renamed field would list too much.
    #[test]
    fn reads_the_listing_queries_of_the_ui() {
        let query: LibraryQuery = serde_json::from_str(
            r#"{"text":"a","scope":{"kind":"notHeard","asOf":5},"valueFilter":{"bpmMin":120}}"#,
        )
        .unwrap();
        let expected = LibraryQuery {
            text: Some("a".into()),
            scope: TrackScope::NotHeard { as_of: Some(5) },
            value_filter: ValueFilter {
                bpm_min: Some(120.0),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(query, expected);
        let tag: TrackScope = serde_json::from_str(r#"{"kind":"tag","tagId":"t"}"#).unwrap();
        assert_eq!(tag, TrackScope::Tag { tag_id: "t".into() });
    }

    #[test]
    fn user_values_win_over_soundcloud() {
        let mut t = Track {
            sc_user_name: Some("uploader".into()),
            sc_title: Some("SoundCloud title".into()),
            sc_bpm: Some(124.0),
            ..Track::default()
        };
        assert_eq!(
            (t.title(), t.artist(), t.effective_bpm()),
            ("SoundCloud title", "uploader", Some(124.0))
        );
        t.sc_artist = Some("Credited".into());
        assert_eq!(t.artist(), "Credited");
        t.title_override = Some("My title".into());
        t.artist_override = Some("My artist".into());
        t.bpm = Some(126.0);
        assert_eq!(
            (t.title(), t.artist(), t.effective_bpm()),
            ("My title", "My artist", Some(126.0))
        );
    }
}
