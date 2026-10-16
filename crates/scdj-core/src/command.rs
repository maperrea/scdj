//! The command layer: every change to the library is a [`Command`]. Executing one
//! applies it and appends it to the change log in the same transaction (PLAN.md §3), so
//! the log always matches the data: the basis for undo (Phase 5) and sync (Phase 9).
//!
//! Commands are plain serializable data. Ids of new things are chosen when the command
//! is created, not when it's applied, so applying the same command on another device
//! gives the same result.

use std::collections::HashSet;

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::ids::{playlist_id_for_soundcloud, track_id_for_soundcloud};
use crate::model::{FeedItemData, ScLikeData, ScPlaylistData, ScTrackData};
use crate::repo;
use crate::settings::{self, Scope};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    /// Adds tracks from SoundCloud or updates their SoundCloud data. The user's own
    /// data (overrides, BPM, key, rating, …) is never changed.
    #[serde(rename_all = "camelCase")]
    UpsertScTracks { tracks: Vec<ScTrackData> },

    /// Like [`Command::UpsertScTracks`], for tracks seen in the feed: new ones are kept
    /// out of the library (the "Library" view) until added.
    #[serde(rename_all = "camelCase")]
    UpsertFeedTracks { tracks: Vec<ScTrackData> },

    /// Puts stored tracks (SoundCloud ids), e.g. from the feed, into the library.
    #[serde(rename_all = "camelCase")]
    AddToLibrary { sc_track_ids: Vec<u64> },

    /// Marks tracks liked (they must be in the library) and the `unliked` ones (SoundCloud
    /// ids) unliked. With `complete`, `likes` is the whole like history: every other liked
    /// track is marked unliked too.
    #[serde(rename_all = "camelCase")]
    SetScLikes {
        likes: Vec<ScLikeData>,
        #[serde(default)]
        unliked: Vec<u64>,
        #[serde(default)]
        complete: bool,
    },

    /// Adds or updates mirrors of SoundCloud playlists, replacing their track lists
    /// (the tracks must be in the library), and removes the mirrors of the `removed` ones
    /// (SoundCloud ids). With `complete`, mirrors of playlists not in the list are removed
    /// too.
    #[serde(rename_all = "camelCase")]
    SetScPlaylists {
        playlists: Vec<ScPlaylistData>,
        #[serde(default)]
        removed: Vec<u64>,
        #[serde(default)]
        complete: bool,
    },

    /// Adds tracks to the feed (they must be stored, see [`Command::UpsertFeedTracks`]).
    /// Items already there are left as they are; a track the user has seen arrives seen.
    #[serde(rename_all = "camelCase")]
    AddFeedItems { items: Vec<FeedItemData> },

    /// Marks feed tracks (SoundCloud ids) seen, or new again.
    #[serde(rename_all = "camelCase")]
    SetFeedSeen { sc_track_ids: Vec<u64>, seen: bool },

    /// Records one listen to a track (SoundCloud id): when it started (unix ms) and how
    /// long it was heard. Applying the same `id` again changes nothing.
    #[serde(rename_all = "camelCase")]
    RecordPlay {
        id: String,
        sc_track_id: u64,
        started_at: i64,
        listened_ms: i64,
    },

    /// Records what trying to play a track showed: only available DRM-protected, or not.
    #[serde(rename_all = "camelCase")]
    SetDrmOnly { sc_track_id: u64, drm_only: bool },

    /// Sets a library setting (one that syncs between devices); `None` resets it to
    /// its default. Device settings don't use commands (see `settings.rs`).
    #[serde(rename_all = "camelCase")]
    SetLibrarySetting {
        name: String,
        value: Option<serde_json::Value>,
    },
}

/// What a command did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// Change-log sequence number of this command.
    pub seq: i64,
    /// Ids of the things the command created or changed.
    pub ids: Vec<String>,
}

impl Command {
    /// The name recorded in the change log.
    pub fn name(&self) -> &'static str {
        match self {
            Command::UpsertScTracks { .. } => "upsertScTracks",
            Command::UpsertFeedTracks { .. } => "upsertFeedTracks",
            Command::AddToLibrary { .. } => "addToLibrary",
            Command::SetScLikes { .. } => "setScLikes",
            Command::SetScPlaylists { .. } => "setScPlaylists",
            Command::AddFeedItems { .. } => "addFeedItems",
            Command::SetFeedSeen { .. } => "setFeedSeen",
            Command::RecordPlay { .. } => "recordPlay",
            Command::SetDrmOnly { .. } => "setDrmOnly",
            Command::SetLibrarySetting { .. } => "setLibrarySetting",
        }
    }

    /// The kind of thing the command changes.
    pub fn entity(&self) -> &'static str {
        match self {
            Command::UpsertScTracks { .. }
            | Command::UpsertFeedTracks { .. }
            | Command::AddToLibrary { .. }
            | Command::SetDrmOnly { .. } => "track",
            Command::SetScLikes { .. } => "sc_like",
            Command::SetScPlaylists { .. } => "sc_playlist",
            Command::AddFeedItems { .. } | Command::SetFeedSeen { .. } => "feed_item",
            Command::RecordPlay { .. } => "play_history",
            Command::SetLibrarySetting { .. } => "setting",
        }
    }

    /// Rejects commands that can't be applied, before anything is written.
    pub(crate) fn validate(&self) -> Result<()> {
        match self {
            Command::UpsertScTracks { tracks } | Command::UpsertFeedTracks { tracks } => {
                if tracks.is_empty() {
                    return Err(Error::Invalid("no tracks given".into()));
                }
                if let Some(bad) = tracks.iter().find(|t| t.sc_track_id == 0) {
                    return Err(Error::Invalid(format!("invalid SoundCloud id in {bad:?}")));
                }
                Ok(())
            }
            Command::SetScLikes { likes, .. } => match likes.iter().find(|l| l.sc_track_id == 0) {
                Some(bad) => Err(Error::Invalid(format!("invalid SoundCloud id in {bad:?}"))),
                None => Ok(()),
            },
            Command::SetScPlaylists { playlists, .. } => {
                match playlists
                    .iter()
                    .find(|p| p.sc_playlist_id == 0 || p.sc_track_ids.contains(&0))
                {
                    Some(bad) => Err(Error::Invalid(format!(
                        "invalid SoundCloud id in playlist {:?}",
                        bad.title
                    ))),
                    None => Ok(()),
                }
            }
            Command::AddFeedItems { items } => {
                if items.is_empty() {
                    return Err(Error::Invalid("no feed items given".into()));
                }
                match items.iter().find(|i| i.sc_track_id == 0) {
                    Some(bad) => Err(Error::Invalid(format!("invalid SoundCloud id in {bad:?}"))),
                    None => Ok(()),
                }
            }
            Command::SetFeedSeen { sc_track_ids, .. } | Command::AddToLibrary { sc_track_ids } => {
                if sc_track_ids.is_empty() || sc_track_ids.contains(&0) {
                    return Err(Error::Invalid("invalid SoundCloud ids".into()));
                }
                Ok(())
            }
            Command::RecordPlay {
                id,
                sc_track_id,
                started_at,
                listened_ms,
            } => {
                if id.is_empty() || *sc_track_id == 0 || *started_at <= 0 || *listened_ms < 0 {
                    return Err(Error::Invalid(format!("invalid play record {self:?}")));
                }
                Ok(())
            }
            Command::SetDrmOnly { sc_track_id, .. } => {
                if *sc_track_id == 0 {
                    return Err(Error::Invalid("invalid SoundCloud id".into()));
                }
                Ok(())
            }
            Command::SetLibrarySetting { name, .. } => {
                if name.is_empty() || name.contains('.') {
                    return Err(Error::Invalid(format!("invalid setting name {name:?}")));
                }
                Ok(())
            }
        }
    }

    /// Applies the command inside `tx`. Returns the ids it touched.
    pub(crate) fn apply(&self, tx: &Transaction, now: i64) -> Result<Vec<String>> {
        match self {
            Command::UpsertScTracks { tracks } => tracks
                .iter()
                .map(|track| repo::upsert_sc_track(tx, track, now, true))
                .collect(),
            Command::UpsertFeedTracks { tracks } => tracks
                .iter()
                .map(|track| repo::upsert_sc_track(tx, track, now, false))
                .collect(),
            Command::AddToLibrary { sc_track_ids } => sc_track_ids
                .iter()
                .map(|id| repo::add_to_library(tx, *id, now))
                .collect(),
            Command::SetScLikes {
                likes,
                unliked,
                complete,
            } => {
                let mut ids = likes
                    .iter()
                    .map(|like| repo::set_sc_like(tx, like))
                    .collect::<Result<Vec<_>>>()?;
                for sc_track_id in unliked {
                    ids.push(repo::unlike(tx, *sc_track_id, now)?);
                }
                if *complete {
                    let keep: HashSet<String> = likes
                        .iter()
                        .map(|l| track_id_for_soundcloud(l.sc_track_id))
                        .collect();
                    ids.extend(repo::unlike_all_except(tx, &keep, now)?);
                }
                Ok(ids)
            }
            Command::SetScPlaylists {
                playlists,
                removed,
                complete,
            } => {
                let mut ids = playlists
                    .iter()
                    .map(|playlist| repo::upsert_sc_playlist(tx, playlist, now))
                    .collect::<Result<Vec<_>>>()?;
                for sc_playlist_id in removed {
                    ids.push(repo::remove_sc_playlist(tx, *sc_playlist_id)?);
                }
                if *complete {
                    let keep: HashSet<String> = playlists
                        .iter()
                        .map(|p| playlist_id_for_soundcloud(p.sc_playlist_id))
                        .collect();
                    ids.extend(repo::remove_sc_playlists_except(tx, &keep)?);
                }
                Ok(ids)
            }
            Command::AddFeedItems { items } => items
                .iter()
                .map(|item| repo::add_feed_item(tx, item, now))
                .collect(),
            Command::SetFeedSeen { sc_track_ids, seen } => sc_track_ids
                .iter()
                .map(|id| repo::set_feed_seen(tx, *id, *seen))
                .collect(),
            Command::RecordPlay {
                id,
                sc_track_id,
                started_at,
                listened_ms,
            } => Ok(vec![repo::record_play(
                tx,
                id,
                *sc_track_id,
                *started_at,
                *listened_ms,
                now,
            )?]),
            Command::SetDrmOnly {
                sc_track_id,
                drm_only,
            } => Ok(vec![repo::set_drm_only(tx, *sc_track_id, *drm_only, now)?]),
            Command::SetLibrarySetting { name, value } => {
                let key = settings::storage_key(Scope::Library, name);
                match value {
                    Some(value) => repo::set_setting(tx, &key, value)?,
                    None => repo::delete_setting(tx, &key)?,
                }
                Ok(vec![key])
            }
        }
    }
}
