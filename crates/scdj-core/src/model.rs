//! Library data as the rest of the app sees it.

use serde::{Deserialize, Serialize};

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

/// A SoundCloud playlist or album to mirror, with its tracks in order, for
/// [`Command::SetScPlaylists`](crate::Command::SetScPlaylists).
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

impl FeedSource {
    /// As stored in `feed_item.source`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Following => "following",
            Self::Repost => "repost",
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
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedEntry {
    /// When it was (last) posted or reposted (SoundCloud's time, ISO 8601).
    pub posted_at: Option<String>,
    /// Set when it's only in the feed because someone reposted it.
    pub reposted_by: Option<String>,
    pub seen: bool,
}

/// A mirrored SoundCloud playlist, as stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScPlaylist {
    pub id: String,
    pub sc_playlist_id: u64,
    pub title: String,
    pub owner: Option<String>,
    pub artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    pub set_type: Option<String>,
    pub is_private: bool,
    pub is_own: bool,
    pub is_liked: bool,
    pub liked_at: Option<String>,
    pub track_count: u64,
}

/// The SoundCloud account a library belongs to (set by the first import).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedAccount {
    pub sc_user_id: u64,
    pub username: String,
    pub permalink_url: Option<String>,
}

/// The account of the saved SoundCloud login, remembered on this device so the app can
/// show who's logged in while SoundCloud can't be reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAccount {
    pub sc_user_id: u64,
    pub username: String,
    pub permalink_url: Option<String>,
    pub avatar_url: Option<String>,
    pub likes_count: Option<u64>,
    pub playlist_count: Option<u64>,
}

/// What the library knows about a track beyond [`Track`], for the detail panel.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackExtras {
    /// SoundCloud's tags as entered (see `scdj_soundcloud::parse_tag_list`).
    pub sc_tag_list: Option<String>,
    pub sc_label_name: Option<String>,
    pub sc_release_year: Option<i32>,
    /// When it was liked, if it's liked (not unliked since).
    pub liked_at: Option<String>,
    /// The mirrored playlists it's in: (SoundCloud playlist id, title), own ones first.
    pub playlists: Vec<(u64, String)>,
}

/// A track in the library: SoundCloud's data plus the user's own.
#[derive(Debug, Clone, PartialEq, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFile {
    /// Lowercase file type: `flac`, `wav`, `aiff`, `mp3`, `m4a`, ...
    pub format: String,
    /// `None` when the format alone doesn't tell.
    pub lossless: Option<bool>,
    /// The `AudioProvider` id that made the file (`soundcloud-download`, `soundcloud-stream`).
    pub source: String,
}

/// A local audio file to link to a track (the data of [`Command::SetTrackFile`](crate::Command)).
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

/// A track's local file as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackFile {
    pub path: String,
    pub format: String,
    pub lossless: Option<bool>,
    pub size: u64,
    pub content_hash: String,
    pub source: String,
    pub bitrate_kbps: Option<u32>,
    /// When the link was made (unix ms).
    pub added_at: i64,
}

/// Whether a crate-tree item holds tracks or other items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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

/// A crate (a local playlist of the user's own) or a folder of crates (PLAN.md P4.7).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Crate {
    pub id: String,
    /// The folder it is in; `None` at the top level.
    pub parent_id: Option<String>,
    pub name: String,
    pub kind: CrateKind,
    /// Live tracks in it (0 for a folder).
    pub track_count: u64,
}

/// A user tag. Tags form a tree (`Techno > Hard Techno > Industrial`); a parent is a
/// normal tag that can be put on tracks too.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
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
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackScope {
    /// Every library track.
    #[default]
    All,
    /// Library tracks never played. With `as_of: None`, by the live play count. With a
    /// mark from `Library::play_history_mark`, as the history was at that mark: tracks
    /// played since still count as not heard, so a paged list doesn't shift while it is
    /// listened to.
    #[serde(rename_all = "camelCase")]
    NotHeard { as_of: Option<i64> },
    /// Library tracks without any user tag. With a mark (unix ms, from
    /// `Library::tag_mark`), only tags put on up to then count: tracks tagged since still
    /// count as untagged, so a paged list doesn't shift while it is tagged.
    #[serde(rename_all = "camelCase")]
    Untagged { as_of: Option<i64> },
    /// Library tracks with the (live) tag or any tag below it.
    #[serde(rename_all = "camelCase")]
    Tag { tag_id: String },
}

/// Which tags a library listing is limited to (on top of the scope and the text filter).
/// Empty `tag_ids` means no filter.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagFilter {
    /// Each id stands for that tag or any tag below it.
    pub tag_ids: Vec<String>,
    /// Tracks need every one of the tags, not just any (deleted tags never match).
    pub match_all: bool,
}

/// Limits on a library listing's BPM, key, energy and rating. An unset bound, or empty
/// `keys`, means no limit on that field; a set bound excludes tracks with no value for
/// it. Reversed bounds are swapped.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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

/// Everything a library listing is limited to besides the scope and the text query.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackFilter {
    pub tags: TagFilter,
    pub values: ValueFilter,
}

/// What a track listing is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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

    fn track() -> Track {
        Track {
            id: "t".into(),
            created_at: 0,
            updated_at: 0,
            sc_track_id: Some(1),
            sc_available: true,
            sc_permalink_url: None,
            sc_user_name: Some("uploader".into()),
            sc_title: Some("SoundCloud title".into()),
            sc_artist: None,
            sc_artwork_url: None,
            sc_genre: None,
            sc_label_name: None,
            sc_bpm: Some(124.0),
            sc_duration_ms: None,
            sc_policy: None,
            sc_downloadable: None,
            sc_purchase_url: None,
            sc_purchase_title: None,
            sc_playability: None,
            sc_drm_only: None,
            in_library: true,
            title_override: None,
            artist_override: None,
            remixer: None,
            bpm: None,
            musical_key: None,
            energy: None,
            rating: None,
            color: None,
            comment: None,
            play_count: 0,
            last_played_at: None,
            tag_ids: Vec::new(),
            liked_at: None,
            local_file: None,
        }
    }

    #[test]
    fn user_values_win_over_soundcloud() {
        let mut t = track();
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
