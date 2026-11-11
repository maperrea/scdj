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
use crate::export::{self, ImportSummary, LibraryExport};
use crate::ids::{playlist_id_for_soundcloud, track_id_for_soundcloud};
use crate::model::{
    CrateKind, FeedItemData, ScLikeData, ScPlaylistData, ScTrackData, TrackFileInfo,
};
use crate::repo;
use crate::settings::{self, Scope};
use crate::track_fields::TrackField;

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

    /// Links a local audio file to a track (SoundCloud id), replacing an earlier link, and
    /// puts the track into the library. The track must be stored. Paths are per machine,
    /// so syncing must not apply this on other devices (PLAN.md P6.2).
    #[serde(rename_all = "camelCase")]
    SetTrackFile {
        sc_track_id: u64,
        file: TrackFileInfo,
    },

    /// Sets a library setting (one that syncs between devices); `None` resets it to
    /// its default. Device settings don't use commands (see `settings.rs`).
    #[serde(rename_all = "camelCase")]
    SetLibrarySetting {
        name: String,
        value: Option<serde_json::Value>,
    },

    /// Creates a tag under `parent_id` (`None`: top level). `color` is `#rrggbb`.
    /// `hotkey` is `"1"` to `"9"` (it is taken from the sibling that has it); top-level
    /// tags have none.
    #[serde(rename_all = "camelCase")]
    CreateTag {
        id: String,
        parent_id: Option<String>,
        name: String,
        color: Option<String>,
        hotkey: Option<String>,
    },

    #[serde(rename_all = "camelCase")]
    RenameTag { id: String, name: String },

    #[serde(rename_all = "camelCase")]
    SetTagColor { id: String, color: Option<String> },

    /// Gives a tag a hotkey (`"1"` to `"9"`), taking it from the sibling that has it;
    /// `None` removes it. Top-level tags can't have one.
    #[serde(rename_all = "camelCase")]
    SetTagHotkey { id: String, hotkey: Option<String> },

    /// With it on, a track gets at most one direct child of the tag. Refused while a
    /// track already has several.
    #[serde(rename_all = "camelCase")]
    SetTagChildrenExclusive {
        id: String,
        children_exclusive: bool,
    },

    /// Moves a tag (with everything below it) under `parent_id` (`None`: top level).
    #[serde(rename_all = "camelCase")]
    MoveTag {
        id: String,
        parent_id: Option<String>,
    },

    /// Moves the tracks of `source_id` to `target_id`, puts the tags below `source_id`
    /// under `target_id`, and removes `source_id`.
    #[serde(rename_all = "camelCase")]
    MergeTags {
        source_id: String,
        target_id: String,
    },

    /// Removes a tag, every tag below it, and their use on tracks.
    #[serde(rename_all = "camelCase")]
    DeleteTag { id: String },

    /// Tags tracks (internal ids) and puts them into the library. Under a parent with
    /// exclusive children, their other children of it are removed.
    #[serde(rename_all = "camelCase")]
    TagTracks {
        tag_id: String,
        track_ids: Vec<String>,
    },

    /// Removes a tag from tracks (internal ids). They stay in the library.
    #[serde(rename_all = "camelCase")]
    UntagTracks {
        tag_id: String,
        track_ids: Vec<String>,
    },

    /// Creates a crate or a folder (`parent_id` must be a folder, `None` is the top level).
    #[serde(rename_all = "camelCase")]
    CreateCrate {
        id: String,
        parent_id: Option<String>,
        name: String,
        kind: CrateKind,
    },

    #[serde(rename_all = "camelCase")]
    RenameCrate { id: String, name: String },

    /// Moves a crate or folder into another folder (`None`: the top level).
    #[serde(rename_all = "camelCase")]
    MoveCrate {
        id: String,
        parent_id: Option<String>,
    },

    /// Removes a crate or folder with everything in it. The tracks stay in the library.
    #[serde(rename_all = "camelCase")]
    DeleteCrate { id: String },

    /// Adds tracks (internal ids) to a crate at the given positions (see `position.rs`)
    /// and puts them into the library. Tracks already in it are left as they are.
    #[serde(rename_all = "camelCase")]
    AddToCrate {
        crate_id: String,
        entries: Vec<CrateEntry>,
    },

    /// Removes tracks (internal ids) from a crate. They stay in the library.
    #[serde(rename_all = "camelCase")]
    RemoveFromCrate {
        crate_id: String,
        track_ids: Vec<String>,
    },

    /// Gives tracks of a crate new positions.
    #[serde(rename_all = "camelCase")]
    MoveInCrate {
        crate_id: String,
        entries: Vec<CrateEntry>,
    },

    /// Sets one of the user's own fields (title or artist override, BPM, key, energy,
    /// rating, colour, comment) on tracks (internal ids), or clears it, and puts them
    /// into the library. The value is canonical (see `Library::set_track_field`).
    #[serde(rename_all = "camelCase")]
    SetTrackField {
        track_ids: Vec<String>,
        field: TrackField,
    },

    /// Merges an export (`export.rs`) into the library: nothing local is deleted.
    ImportLibraryData(Box<LibraryExport>),
}

/// A track's place in a crate: `position` is a fractional index key (`position.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrateEntry {
    pub track_id: String,
    pub position: String,
}

/// Most tracks one tagging (or crate) command takes.
pub const MAX_TAGGED_TRACKS: usize = 10_000;

/// What a command did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// Change-log sequence number of this command.
    pub seq: i64,
    /// Ids of the things the command created or changed.
    pub ids: Vec<String>,
    /// What an import did ([`Command::ImportLibraryData`] only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import: Option<ImportSummary>,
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
            Command::SetTrackFile { .. } => "setTrackFile",
            Command::SetLibrarySetting { .. } => "setLibrarySetting",
            Command::CreateTag { .. } => "createTag",
            Command::RenameTag { .. } => "renameTag",
            Command::SetTagColor { .. } => "setTagColor",
            Command::SetTagHotkey { .. } => "setTagHotkey",
            Command::SetTagChildrenExclusive { .. } => "setTagChildrenExclusive",
            Command::MoveTag { .. } => "moveTag",
            Command::MergeTags { .. } => "mergeTags",
            Command::DeleteTag { .. } => "deleteTag",
            Command::TagTracks { .. } => "tagTracks",
            Command::UntagTracks { .. } => "untagTracks",
            Command::CreateCrate { .. } => "createCrate",
            Command::RenameCrate { .. } => "renameCrate",
            Command::MoveCrate { .. } => "moveCrate",
            Command::DeleteCrate { .. } => "deleteCrate",
            Command::AddToCrate { .. } => "addToCrate",
            Command::RemoveFromCrate { .. } => "removeFromCrate",
            Command::MoveInCrate { .. } => "moveInCrate",
            Command::SetTrackField { .. } => "setTrackField",
            Command::ImportLibraryData(_) => "importLibraryData",
        }
    }

    /// The kind of thing the command changes.
    pub fn entity(&self) -> &'static str {
        match self {
            Command::UpsertScTracks { .. }
            | Command::UpsertFeedTracks { .. }
            | Command::AddToLibrary { .. }
            | Command::SetDrmOnly { .. }
            | Command::SetTrackFile { .. }
            | Command::SetTrackField { .. } => "track",
            Command::SetScLikes { .. } => "sc_like",
            Command::SetScPlaylists { .. } => "sc_playlist",
            Command::AddFeedItems { .. } | Command::SetFeedSeen { .. } => "feed_item",
            Command::RecordPlay { .. } => "play_history",
            Command::SetLibrarySetting { .. } => "setting",
            Command::CreateTag { .. }
            | Command::RenameTag { .. }
            | Command::SetTagColor { .. }
            | Command::SetTagHotkey { .. }
            | Command::SetTagChildrenExclusive { .. }
            | Command::MoveTag { .. }
            | Command::MergeTags { .. }
            | Command::DeleteTag { .. } => "tag",
            Command::TagTracks { .. } | Command::UntagTracks { .. } => "track_tag",
            Command::CreateCrate { .. }
            | Command::RenameCrate { .. }
            | Command::MoveCrate { .. }
            | Command::DeleteCrate { .. } => "crate",
            Command::AddToCrate { .. }
            | Command::RemoveFromCrate { .. }
            | Command::MoveInCrate { .. } => "crate_track",
            Command::ImportLibraryData(_) => "library",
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
            Command::SetTrackFile { sc_track_id, file } => {
                if *sc_track_id == 0 {
                    return Err(Error::Invalid("invalid SoundCloud id".into()));
                }
                if [&file.path, &file.format, &file.content_hash, &file.source]
                    .iter()
                    .any(|v| v.trim().is_empty())
                {
                    return Err(Error::Invalid(format!("incomplete file data {file:?}")));
                }
                Ok(())
            }
            Command::SetLibrarySetting { name, .. } => {
                if name.is_empty() || name.contains('.') {
                    return Err(Error::Invalid(format!("invalid setting name {name:?}")));
                }
                Ok(())
            }
            Command::TagTracks { track_ids, .. } | Command::UntagTracks { track_ids, .. } => {
                if track_ids.is_empty() || track_ids.len() > MAX_TAGGED_TRACKS {
                    return Err(Error::Invalid(format!(
                        "tag between 1 and {MAX_TAGGED_TRACKS} tracks at a time"
                    )));
                }
                Ok(())
            }
            Command::MoveInCrate { entries, .. } => {
                // Room for the neighbours re-keyed along with the moved tracks (tied positions).
                let max = 2 * MAX_TAGGED_TRACKS;
                if entries.is_empty() || entries.len() > max {
                    return Err(Error::Invalid(format!(
                        "use between 1 and {max} tracks at a time"
                    )));
                }
                Ok(())
            }
            Command::AddToCrate { entries, .. } => {
                if entries.is_empty() || entries.len() > MAX_TAGGED_TRACKS {
                    return Err(Error::Invalid(format!(
                        "use between 1 and {MAX_TAGGED_TRACKS} tracks at a time"
                    )));
                }
                Ok(())
            }
            Command::RemoveFromCrate { track_ids, .. } => {
                if track_ids.is_empty() || track_ids.len() > MAX_TAGGED_TRACKS {
                    return Err(Error::Invalid(format!(
                        "use between 1 and {MAX_TAGGED_TRACKS} tracks at a time"
                    )));
                }
                Ok(())
            }
            Command::SetTrackField { track_ids, field } => {
                if track_ids.is_empty() || track_ids.len() > MAX_TAGGED_TRACKS {
                    return Err(Error::Invalid(format!(
                        "edit between 1 and {MAX_TAGGED_TRACKS} tracks at a time"
                    )));
                }
                field.validate()
            }
            Command::ImportLibraryData(data) => data.check_header(),
            Command::CreateTag { .. }
            | Command::RenameTag { .. }
            | Command::SetTagColor { .. }
            | Command::SetTagHotkey { .. }
            | Command::SetTagChildrenExclusive { .. }
            | Command::MoveTag { .. }
            | Command::MergeTags { .. }
            | Command::DeleteTag { .. }
            | Command::CreateCrate { .. }
            | Command::RenameCrate { .. }
            | Command::MoveCrate { .. }
            | Command::DeleteCrate { .. } => Ok(()),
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
            Command::SetTrackFile { sc_track_id, file } => {
                Ok(vec![repo::set_track_file(tx, *sc_track_id, file, now)?])
            }
            Command::SetLibrarySetting { name, value } => {
                let key = settings::storage_key(Scope::Library, name);
                match value {
                    Some(value) => repo::set_setting(tx, &key, value)?,
                    None => repo::delete_setting(tx, &key)?,
                }
                Ok(vec![key])
            }
            Command::CreateTag {
                id,
                parent_id,
                name,
                color,
                hotkey,
            } => repo::create_tag(
                tx,
                id,
                parent_id.as_deref(),
                name,
                color.as_deref(),
                hotkey.as_deref(),
                now,
            ),
            Command::RenameTag { id, name } => repo::rename_tag(tx, id, name),
            Command::SetTagColor { id, color } => repo::set_tag_color(tx, id, color.as_deref()),
            Command::SetTagHotkey { id, hotkey } => repo::set_tag_hotkey(tx, id, hotkey.as_deref()),
            Command::SetTagChildrenExclusive {
                id,
                children_exclusive,
            } => repo::set_tag_children_exclusive(tx, id, *children_exclusive),
            Command::MoveTag { id, parent_id } => repo::move_tag(tx, id, parent_id.as_deref()),
            Command::MergeTags {
                source_id,
                target_id,
            } => repo::merge_tags(tx, source_id, target_id, now),
            Command::DeleteTag { id } => repo::delete_tag(tx, id, now),
            Command::TagTracks { tag_id, track_ids } => {
                repo::tag_tracks(tx, tag_id, track_ids, now)
            }
            Command::UntagTracks { tag_id, track_ids } => repo::untag_tracks(tx, tag_id, track_ids),
            Command::CreateCrate {
                id,
                parent_id,
                name,
                kind,
            } => repo::create_crate(tx, id, parent_id.as_deref(), name, *kind, now),
            Command::RenameCrate { id, name } => repo::rename_crate(tx, id, name),
            Command::MoveCrate { id, parent_id } => repo::move_crate(tx, id, parent_id.as_deref()),
            Command::DeleteCrate { id } => repo::delete_crate(tx, id, now),
            Command::AddToCrate { crate_id, entries } => {
                repo::add_to_crate(tx, crate_id, entries, now)
            }
            Command::RemoveFromCrate {
                crate_id,
                track_ids,
            } => repo::remove_from_crate(tx, crate_id, track_ids),
            Command::MoveInCrate { crate_id, entries } => {
                repo::move_in_crate(tx, crate_id, entries)
            }
            Command::SetTrackField { track_ids, field } => {
                repo::set_track_field(tx, track_ids, field, now)
            }
            Command::ImportLibraryData(data) => {
                export::apply_import(tx, data, now).map(|(ids, _)| ids)
            }
        }
    }
}
