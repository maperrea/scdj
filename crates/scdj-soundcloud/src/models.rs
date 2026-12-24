//! Response types of the SoundCloud web API (api-v2).
//!
//! The API is undocumented, so parsing is deliberately tolerant: unknown fields are
//! ignored, missing fields fall back to defaults, and almost everything is optional.

use serde::{Deserialize, Deserializer};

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

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: u64,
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

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PublisherMetadata {
    pub artist: Option<String>,
    pub isrc: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TranscodingFormat {
    /// `hls` or `progressive`.
    pub protocol: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Transcoding {
    /// Requesting this URL (with `client_id` and `track_authorization`) returns the real stream URL.
    pub url: String,
    pub preset: Option<String>,
    pub snipped: Option<bool>,
    pub quality: Option<String>,
    pub format: Option<TranscodingFormat>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Media {
    #[serde(deserialize_with = "null_as_default")]
    pub transcodings: Vec<Transcoding>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: u64,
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
    pub policy: Option<String>,
    pub playback_count: Option<u64>,
    pub likes_count: Option<u64>,
    pub user: Option<User>,
    pub publisher_metadata: Option<PublisherMetadata>,
    pub media: Option<Media>,
    pub track_authorization: Option<String>,
    /// Set on private tracks; needed to stream them when shared by link.
    pub secret_token: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub id: u64,
    pub title: Option<String>,
    pub permalink_url: Option<String>,
    pub description: Option<String>,
    pub artwork_url: Option<String>,
    pub genre: Option<String>,
    pub tag_list: Option<String>,
    pub created_at: Option<String>,
    pub last_modified: Option<String>,
    pub duration: Option<u64>,
    pub track_count: Option<u64>,
    /// e.g. `album`, `ep`, `single`, `compilation`; empty for plain playlists.
    pub set_type: Option<String>,
    pub is_album: Option<bool>,
    pub public: Option<bool>,
    pub likes_count: Option<u64>,
    pub user: Option<User>,
    /// Set on private playlists; needed to load their tracks when shared by link.
    pub secret_token: Option<String>,
    /// May contain stubs or be empty in compact responses.
    #[serde(deserialize_with = "null_as_default")]
    pub tracks: Vec<Track>,
}

/// An entry of `/users/{id}/track_likes`.
#[derive(Debug, Clone, Default, Deserialize)]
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
}
