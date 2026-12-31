//! The library's data as a user interface shows it: list rows, a track's details, and the
//! results of edits. Shared by the desktop app and later the server (PLAN.md Phase 10).

use scdj_soundcloud::{Playability, ScPlaylist, ScTrack, parse_tag_list};
use serde::Serialize;
use ts_rs::TS;

use crate::error::Result;
use crate::ids::track_id_for_soundcloud;
use crate::library::Library;
use crate::model::{Crate, FeedEntry, LinkedAccount, LocalFile, ScPlaylistData, Track};

/// The service a track, person or playlist in a list comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Source {
    #[default]
    SoundCloud,
    /// Only in search results: the library holds SoundCloud tracks.
    YouTube,
}

/// A track as shown in a list.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackRow {
    /// SoundCloud id; for other sources a number that is only valid in this session.
    pub id: u64,
    pub source: Source,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub genre: Option<String>,
    /// The record label (searchable).
    pub label: Option<String>,
    /// The uploader's name and the remixer (searchable).
    pub uploader: Option<String>,
    pub remixer: Option<String>,
    pub artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    pub playability: Playability,
    /// The uploader allows downloading the original file.
    pub downloadable: bool,
    pub purchase_url: Option<String>,
    pub purchase_title: Option<String>,
    /// When it was liked (for like lists).
    pub liked_at: Option<String>,
    /// Can't be played, edited, tagged or put in crates: deleted or private on SoundCloud
    /// (only the id is known), or not from SoundCloud.
    pub unavailable: bool,
    /// Listed in the library (`false` for tracks only seen in the feed).
    pub in_library: bool,
    /// Set for tracks in the feed list.
    pub feed: Option<FeedEntry>,
    /// How often it was played (0 for tracks not stored in the library).
    pub play_count: i64,
    /// When it was last played (unix ms).
    pub last_played_at: Option<i64>,
    /// Ids of the user's tags on it (empty for tracks not stored in the library).
    pub tag_ids: Vec<String>,
    /// `title` is the user's own, not SoundCloud's.
    pub title_overridden: bool,
    pub artist_overridden: bool,
    /// SoundCloud's title and artist, when the user's own are shown instead.
    pub original_title: Option<String>,
    pub original_artist: Option<String>,
    /// The user's BPM (SoundCloud's is `sc_bpm`).
    pub bpm: Option<f64>,
    pub sc_bpm: Option<f64>,
    /// The key as a Camelot code (`8A`).
    pub key: Option<String>,
    /// 1 to 10.
    pub energy: Option<u8>,
    /// 1 to 5.
    pub rating: Option<u8>,
    /// `#rrggbb`.
    pub color: Option<String>,
    pub comment: Option<String>,
    /// The audio file saved for it on this machine, if any.
    pub local_file: Option<LocalFile>,
}

/// What adding tracks to a crate did.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AddToCrateResult {
    /// Tracks that were not in the crate yet.
    pub added: u32,
    /// Of the tracks given (SoundCloud ids), those that are in the library now.
    pub in_library: Vec<u64>,
}

/// A crate a track is in: its name and where it sits ("Folder › Sub › Crate").
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CrateRef {
    pub id: String,
    pub name: String,
    pub path: String,
}

/// A track's tags after tagging, so the UI can update its rows in place.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackTags {
    /// SoundCloud id, like [`TrackRow::id`].
    pub id: u64,
    pub tag_ids: Vec<String>,
    pub in_library: bool,
}

/// A track's own fields after an edit, so the UI can update its rows in place.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackFields {
    /// SoundCloud id, like [`TrackRow::id`].
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub title_overridden: bool,
    pub artist_overridden: bool,
    pub original_title: Option<String>,
    pub original_artist: Option<String>,
    pub bpm: Option<f64>,
    pub sc_bpm: Option<f64>,
    pub key: Option<String>,
    pub energy: Option<u8>,
    pub rating: Option<u8>,
    pub color: Option<String>,
    pub comment: Option<String>,
    pub in_library: bool,
}

/// Everything known about one track, for the detail panel (besides its [`TrackRow`]).
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackDetails {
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
    pub plays: Option<u64>,
    pub likes: Option<u64>,
    /// When you liked it (from the library).
    pub liked_at: Option<String>,
    /// Your saved playlists it's in.
    pub playlists: Vec<PlaylistRef>,
    /// Your crates it's in.
    pub crates: Vec<CrateRef>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlaylistRef {
    pub id: u64,
    pub title: String,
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
            label: track.label_name.clone().filter(|l| !l.trim().is_empty()),
            uploader: track.uploader.as_ref().map(|u| u.username.clone()),
            remixer: None,
            artwork_url: track
                .artwork_url
                .clone()
                .or_else(|| track.uploader.as_ref().and_then(|u| u.avatar_url.clone())),
            permalink_url: track.permalink_url.clone(),
            playability: track.playability,
            downloadable: track.is_downloadable(),
            purchase_url: track.purchase_url.clone(),
            purchase_title: track.purchase_title.clone(),
            liked_at,
            unavailable: track.stub,
            ..Self::default()
        }
    }

    /// A track of the library.
    pub fn from_library(track: &Track) -> Self {
        let mut row = Self {
            // Playing and downloading go by SoundCloud id; every library track comes
            // from SoundCloud so far.
            id: track.sc_track_id.unwrap_or_default(),
            title: track.title().to_string(),
            artist: track.artist().to_string(),
            duration_ms: track.sc_duration_ms.unwrap_or_default(),
            genre: track.sc_genre.clone().filter(|g| !g.trim().is_empty()),
            label: track.sc_label_name.clone().filter(|l| !l.trim().is_empty()),
            uploader: track.sc_user_name.clone(),
            remixer: track.remixer.clone(),
            artwork_url: track.sc_artwork_url.clone(),
            permalink_url: track.sc_permalink_url.clone(),
            playability: library_playability(track),
            downloadable: track.sc_downloadable == Some(true),
            purchase_url: track.sc_purchase_url.clone().filter(|u| !u.is_empty()),
            purchase_title: track.sc_purchase_title.clone().filter(|t| !t.is_empty()),
            liked_at: track.liked_at.clone(),
            unavailable: !track.sc_available,
            ..Self::default()
        };
        row.set_user_fields(track);
        row
    }

    /// Takes the user's own data (overrides, BPM, key, rating, …, tags, plays) and whether
    /// it is in the library from the stored copy of the track.
    pub fn set_user_fields(&mut self, track: &Track) {
        let fields = TrackFields::new(self.id, track);
        if fields.title_overridden {
            self.title = fields.title;
        }
        if fields.artist_overridden {
            self.artist = fields.artist;
        }
        self.title_overridden = fields.title_overridden;
        self.artist_overridden = fields.artist_overridden;
        self.original_title = fields.original_title;
        self.original_artist = fields.original_artist;
        self.bpm = fields.bpm;
        self.sc_bpm = fields.sc_bpm;
        self.key = fields.key;
        self.energy = fields.energy;
        self.rating = fields.rating;
        self.color = fields.color;
        self.comment = fields.comment;
        self.in_library = fields.in_library;
        self.play_count = track.play_count;
        self.last_played_at = track.last_played_at;
        self.tag_ids = track.tag_ids.clone();
        self.local_file = track.local_file.clone();
    }
}

impl TrackFields {
    pub fn new(id: u64, track: &Track) -> Self {
        // What shows without the user's own title or artist.
        let sc_artist = track
            .sc_artist
            .clone()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| track.sc_user_name.clone())
            .unwrap_or_default();
        let title_overridden = track.title_override.is_some();
        let artist_overridden = track.artist_override.is_some();
        Self {
            id,
            title: track.title().to_string(),
            artist: track.artist().to_string(),
            title_overridden,
            artist_overridden,
            original_title: title_overridden.then(|| track.sc_title.clone().unwrap_or_default()),
            original_artist: artist_overridden.then_some(sc_artist),
            bpm: track.bpm,
            sc_bpm: track.sc_bpm,
            key: track.musical_key.clone(),
            energy: track.energy.and_then(|v| u8::try_from(v).ok()),
            rating: track.rating.and_then(|v| u8::try_from(v).ok()),
            color: track.color.clone(),
            comment: track.comment.clone(),
            in_library: track.in_library,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlaylistRow {
    /// Like [`TrackRow::id`].
    pub id: u64,
    pub source: Source,
    pub title: String,
    pub owner: Option<String>,
    pub track_count: u64,
    pub artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    /// `album`, `ep`, … or empty for plain playlists.
    pub set_type: Option<String>,
    pub private: bool,
    pub liked_at: Option<String>,
}

impl PlaylistRow {
    pub fn new(playlist: &ScPlaylist, liked_at: Option<String>) -> Self {
        Self {
            id: playlist.id,
            source: Source::SoundCloud,
            title: playlist.title.clone(),
            owner: playlist.owner.as_ref().map(|u| u.username.clone()),
            track_count: playlist.track_count,
            artwork_url: playlist.artwork_url.clone(),
            permalink_url: playlist.permalink_url.clone(),
            set_type: playlist.set_type.clone(),
            private: playlist.public == Some(false),
            liked_at,
        }
    }

    /// A mirror of a SoundCloud playlist in the library (same id as on SoundCloud).
    pub fn from_library(playlist: &ScPlaylistData) -> Self {
        Self {
            id: playlist.sc_playlist_id,
            source: Source::SoundCloud,
            title: playlist.title.clone(),
            owner: playlist.owner.clone(),
            track_count: playlist.track_count,
            artwork_url: playlist.artwork_url.clone(),
            permalink_url: playlist.permalink_url.clone(),
            set_type: playlist.set_type.clone(),
            private: playlist.is_private,
            liked_at: playlist.liked_at.clone(),
        }
    }
}

impl Library {
    /// What the library knows about a track (SoundCloud id) for the detail panel; almost
    /// empty for a track it doesn't have.
    pub fn track_details(&self, sc_track_id: u64) -> Result<TrackDetails> {
        let id = track_id_for_soundcloud(sc_track_id);
        let Some(track) = self.track(&id)? else {
            return Ok(TrackDetails {
                id: sc_track_id,
                ..TrackDetails::default()
            });
        };
        let (tag_list, release_year, playlists) = self.track_extras(&id)?;
        let all = self.crates()?;
        let crates = self.crate_ids_for_track(&id)?;
        Ok(TrackDetails {
            id: sc_track_id,
            uploader: track.sc_user_name,
            tags: tag_list.as_deref().map(parse_tag_list).unwrap_or_default(),
            label: track.sc_label_name,
            released: release_year.map(|y| y.to_string()),
            liked_at: track.liked_at,
            playlists,
            crates: crates.iter().filter_map(|id| crate_ref(&all, id)).collect(),
            ..TrackDetails::default()
        })
    }
}

/// A crate among `all`, with the names of the folders it is in.
fn crate_ref(all: &[Crate], id: &str) -> Option<CrateRef> {
    let find = |id: &str| all.iter().find(|c| c.id == id);
    let found = find(id)?;
    // A limit, in case synced folders ever contain each other.
    let mut names: Vec<&str> =
        std::iter::successors(Some(found), |c| find(c.parent_id.as_deref()?))
            .take(32)
            .map(|c| c.name.as_str())
            .collect();
    names.reverse();
    Some(CrateRef {
        id: found.id.clone(),
        name: found.name.clone(),
        path: names.join(" › "),
    })
}

impl TrackDetails {
    /// Takes over what SoundCloud sent about the track this session: it is fresher and has
    /// more.
    pub fn add_live(&mut self, track: &ScTrack) {
        if let Some(uploader) = &track.uploader {
            self.uploader = Some(uploader.username.clone());
            self.uploader_url = uploader.permalink_url.clone();
        }
        if let Some(tags) = track.tag_list.as_deref() {
            self.tags = parse_tag_list(tags);
        }
        self.label = track.label_name.clone().or(self.label.take());
        self.released = track.release_date.clone().or(self.released.take());
        self.uploaded_at = track.created_at.clone();
        self.description = track.description.clone();
        self.plays = track.playback_count;
        self.likes = track.likes_count;
    }
}

/// What the library holds besides its tracks.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryInfo {
    /// `None` until the first import.
    pub account: Option<LinkedAccount>,
    /// Tracks in the feed not seen yet.
    pub feed_unseen: u64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Playlists {
    pub own: Vec<PlaylistRow>,
    pub liked: Vec<PlaylistRow>,
}

impl Track {
    /// Whether an export can copy the track: it has a file, or one can be downloaded. The
    /// same rule as `planExport` and `canSaveFile` in packages/ui/src/downloadAll.ts.
    pub fn is_exportable(&self) -> bool {
        self.local_file.is_some()
            || (self.sc_available
                && (self.sc_downloadable == Some(true)
                    || !matches!(
                        library_playability(self),
                        Playability::Drm | Playability::Blocked | Playability::Preview
                    )))
    }
}

/// What the library knows about a track's playability: what playing it showed, else
/// the importer's judgement, else (older rows) SoundCloud's policy.
fn library_playability(track: &Track) -> Playability {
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

    /// The same cases as in packages/ui/src/downloadAll.test.ts.
    #[test]
    fn a_track_with_a_file_or_a_full_stream_can_be_exported() {
        let track = |playability: &str| Track {
            sc_available: true,
            sc_playability: Some(playability.into()),
            ..Track::default()
        };
        let file = LocalFile {
            format: "m4a".into(),
            lossless: None,
            source: "soundcloud-stream".into(),
        };
        for (what, track, expected) in [
            ("full", track("full"), true),
            ("unknown", track("unknown"), true),
            ("drm", track("drm"), false),
            ("preview", track("preview"), false),
            ("blocked", track("blocked"), false),
            (
                "played as DRM-only",
                Track {
                    sc_drm_only: Some(true),
                    ..track("full")
                },
                false,
            ),
            (
                "a preview whose original can be downloaded",
                Track {
                    sc_downloadable: Some(true),
                    ..track("preview")
                },
                true,
            ),
            (
                "deleted",
                Track {
                    sc_available: false,
                    sc_downloadable: Some(true),
                    ..track("full")
                },
                false,
            ),
            (
                "deleted, but saved",
                Track {
                    sc_available: false,
                    local_file: Some(file),
                    ..track("drm")
                },
                true,
            ),
        ] {
            assert_eq!(track.is_exportable(), expected, "{what}");
        }
    }

    #[test]
    fn rows_from_soundcloud_take_the_library_state_of_stored_tracks() {
        let mut row = TrackRow::new(&track(&["hls"]), None);
        assert!(!row.in_library);
        row.set_user_fields(&Track {
            in_library: true,
            play_count: 3,
            last_played_at: Some(5),
            ..Default::default()
        });
        assert!(row.in_library);
        assert_eq!((row.play_count, row.last_played_at), (3, Some(5)));
    }
}
