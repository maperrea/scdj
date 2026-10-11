//! Response types of the SoundCloud web API (api-v2).
//!
//! The API is undocumented, so parsing is deliberately tolerant: unknown fields are
//! ignored, missing fields fall back to defaults, and almost everything is optional.

use serde::{Deserialize, Deserializer, Serialize};

/// Treats an explicit JSON `null` like a missing field.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// One page of a paginated collection. Follow `next_href` until it is `None`.
#[derive(Debug, Clone, Deserialize)]
pub struct Page<T> {
    #[serde(default = "Vec::new")]
    pub collection: Vec<T>,
    #[serde(default)]
    pub next_href: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: u64,
    pub kind: Option<String>,
    pub username: Option<String>,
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

impl User {
    pub fn username(&self) -> &str {
        self.username.as_deref().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublisherMetadata {
    pub artist: Option<String>,
    pub album_title: Option<String>,
    pub release_title: Option<String>,
    pub writer_composer: Option<String>,
    pub isrc: Option<String>,
    pub explicit: Option<bool>,
    pub contains_music: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranscodingFormat {
    /// `hls` or `progressive`.
    pub protocol: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transcoding {
    /// Requesting this URL (with `client_id` and `track_authorization`) returns the real stream URL.
    pub url: String,
    pub preset: Option<String>,
    pub duration: Option<u64>,
    pub snipped: Option<bool>,
    pub quality: Option<String>,
    pub is_legacy_transcoding: Option<bool>,
    pub format: Option<TranscodingFormat>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    #[serde(deserialize_with = "null_as_default")]
    pub transcodings: Vec<Transcoding>,
}

/// Whether a track can be streamed in full, derived from its `policy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    /// `ALLOW` or `MONETIZE`.
    Full,
    /// `SNIP`: only a 30-second preview (e.g. SoundCloud Go+ content).
    Preview,
    /// `BLOCK`: not playable (e.g. geo-blocked).
    Blocked,
    /// Unknown or missing policy (also the case for track stubs).
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: u64,
    pub kind: Option<String>,
    pub urn: Option<String>,
    pub title: Option<String>,
    pub permalink_url: Option<String>,
    /// Playable duration in ms (30 s for previews).
    pub duration: Option<u64>,
    /// Full duration in ms.
    pub full_duration: Option<u64>,
    pub genre: Option<String>,
    pub tag_list: Option<String>,
    pub label_name: Option<String>,
    pub release_date: Option<String>,
    pub created_at: Option<String>,
    pub display_date: Option<String>,
    pub description: Option<String>,
    pub artwork_url: Option<String>,
    pub waveform_url: Option<String>,
    pub purchase_url: Option<String>,
    pub purchase_title: Option<String>,
    pub downloadable: Option<bool>,
    /// `false` once the uploader's download limit is used up.
    pub has_downloads_left: Option<bool>,
    pub streamable: Option<bool>,
    pub public: Option<bool>,
    pub sharing: Option<String>,
    pub policy: Option<String>,
    pub monetization_model: Option<String>,
    pub playback_count: Option<u64>,
    pub likes_count: Option<u64>,
    pub user: Option<User>,
    pub publisher_metadata: Option<PublisherMetadata>,
    pub media: Option<Media>,
    pub track_authorization: Option<String>,
    /// Set on private tracks; needed to stream them when shared by link.
    pub secret_token: Option<String>,
}

impl Track {
    /// Playlists only include full data for their first few tracks; the rest are
    /// stubs with just `id`, `kind`, `policy` and `monetization_model`.
    pub fn is_stub(&self) -> bool {
        self.title.is_none()
    }

    pub fn title(&self) -> &str {
        self.title.as_deref().unwrap_or_default()
    }

    /// The credited artist if the uploader set one, otherwise the uploader's name.
    pub fn artist(&self) -> &str {
        self.publisher_metadata
            .as_ref()
            .and_then(|m| m.artist.as_deref())
            .filter(|a| !a.trim().is_empty())
            .or_else(|| self.user.as_ref().and_then(|u| u.username.as_deref()))
            .unwrap_or_default()
    }

    /// Full length of the track in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        self.full_duration.or(self.duration).unwrap_or_default()
    }

    /// The uploader allows downloading the original file (and the limit isn't used up).
    pub fn is_downloadable(&self) -> bool {
        self.downloadable == Some(true) && self.has_downloads_left != Some(false)
    }

    pub fn availability(&self) -> Availability {
        match self.policy.as_deref() {
            Some("ALLOW" | "MONETIZE") => Availability::Full,
            Some("SNIP") => Availability::Preview,
            Some("BLOCK") => Availability::Blocked,
            _ => Availability::Unknown,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub id: u64,
    pub kind: Option<String>,
    pub title: Option<String>,
    pub permalink_url: Option<String>,
    pub description: Option<String>,
    pub artwork_url: Option<String>,
    pub genre: Option<String>,
    pub tag_list: Option<String>,
    pub created_at: Option<String>,
    pub last_modified: Option<String>,
    pub published_at: Option<String>,
    pub duration: Option<u64>,
    pub track_count: Option<u64>,
    /// e.g. `album`, `ep`, `single`, `compilation`; empty for plain playlists.
    pub set_type: Option<String>,
    pub is_album: Option<bool>,
    pub public: Option<bool>,
    pub sharing: Option<String>,
    pub likes_count: Option<u64>,
    pub user: Option<User>,
    /// Set on private playlists; needed to load their tracks when shared by link.
    pub secret_token: Option<String>,
    /// May contain stubs (see [`Track::is_stub`]) or be empty in compact responses.
    #[serde(deserialize_with = "null_as_default")]
    pub tracks: Vec<Track>,
}

impl Playlist {
    pub fn title(&self) -> &str {
        self.title.as_deref().unwrap_or_default()
    }

    pub fn track_count(&self) -> u64 {
        self.track_count.unwrap_or(self.tracks.len() as u64)
    }

    /// True if some tracks are missing or only stubs.
    pub fn needs_tracks(&self) -> bool {
        (self.tracks.len() as u64) < self.track_count() || self.tracks.iter().any(Track::is_stub)
    }
}

/// An entry of `/users/{id}/track_likes`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackLike {
    /// When the like was made.
    pub created_at: Option<String>,
    pub track: Track,
}

/// An entry of `/users/{id}/likes`, which mixes track and playlist likes.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LikeItem {
    pub created_at: Option<String>,
    pub track: Option<Track>,
    pub playlist: Option<Playlist>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistLike {
    /// When the like was made.
    pub created_at: Option<String>,
    pub playlist: Playlist,
}

/// An entry of the signed-in user's feed (`/stream`): a track or playlist posted or
/// reposted by an account they follow.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StreamItem {
    /// `track`, `track-repost`, `playlist`, or `playlist-repost`.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// When it was posted or reposted.
    pub created_at: Option<String>,
    /// Who posted or reposted it.
    pub user: Option<User>,
    pub track: Option<Track>,
    pub playlist: Option<Playlist>,
}

impl StreamItem {
    pub fn is_repost(&self) -> bool {
        self.kind.as_deref().is_some_and(|k| k.ends_with("-repost"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_items_parse() {
        let item: StreamItem = serde_json::from_str(
            r#"{"type":"track-repost","created_at":"2026-10-01T10:00:00Z","user":{"id":5,"username":"Friend"},
                "track":{"id":1,"title":"x"},"uuid":"abc","caption":null}"#,
        )
        .unwrap();
        assert!(item.is_repost());
        assert_eq!(item.track.unwrap().id, 1);
        let post: StreamItem =
            serde_json::from_str(r#"{"type":"playlist","playlist":{"id":2}}"#).unwrap();
        assert!(!post.is_repost() && post.playlist.is_some());
    }

    #[test]
    fn stub_tracks_parse() {
        let t: Track = serde_json::from_str(
            r#"{"id":17523896,"kind":"track","monetization_model":"NOT_APPLICABLE","policy":"ALLOW"}"#,
        )
        .unwrap();
        assert!(t.is_stub());
        assert_eq!(t.availability(), Availability::Full);
        assert_eq!(t.artist(), "");
    }

    #[test]
    fn nulls_are_tolerated() {
        let t: Track = serde_json::from_str(
            r#"{"id":1,"title":"x","genre":null,"media":{"transcodings":null},"user":null}"#,
        )
        .unwrap();
        assert_eq!(t.genre, None);
        assert!(t.media.unwrap().transcodings.is_empty());
        let p: Playlist = serde_json::from_str(r#"{"id":2,"tracks":null}"#).unwrap();
        assert!(p.tracks.is_empty());
    }

    #[test]
    fn artist_prefers_publisher_metadata() {
        let mut t = Track {
            user: Some(User {
                username: Some("uploader".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(t.artist(), "uploader");
        t.publisher_metadata = Some(PublisherMetadata {
            artist: Some("Real Artist".into()),
            ..Default::default()
        });
        assert_eq!(t.artist(), "Real Artist");
    }

    #[test]
    fn duration_prefers_full_duration() {
        let t = Track {
            duration: Some(30_000),
            full_duration: Some(360_000),
            policy: Some("SNIP".into()),
            ..Default::default()
        };
        assert_eq!(t.duration_ms(), 360_000);
        assert_eq!(t.availability(), Availability::Preview);
    }
}
