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
    /// What the change log records: the command's name (its serialized `type`) and the kind
    /// of thing it changes.
    pub(crate) fn log_entry(&self) -> (&'static str, &'static str) {
        match self {
            Command::UpsertScTracks { .. } => ("upsertScTracks", "track"),
            Command::UpsertFeedTracks { .. } => ("upsertFeedTracks", "track"),
            Command::AddToLibrary { .. } => ("addToLibrary", "track"),
            Command::SetScLikes { .. } => ("setScLikes", "sc_like"),
            Command::SetScPlaylists { .. } => ("setScPlaylists", "sc_playlist"),
            Command::AddFeedItems { .. } => ("addFeedItems", "feed_item"),
            Command::SetFeedSeen { .. } => ("setFeedSeen", "feed_item"),
            Command::RecordPlay { .. } => ("recordPlay", "play_history"),
            Command::SetDrmOnly { .. } => ("setDrmOnly", "track"),
            Command::SetTrackFile { .. } => ("setTrackFile", "track"),
            Command::SetLibrarySetting { .. } => ("setLibrarySetting", "setting"),
            Command::CreateTag { .. } => ("createTag", "tag"),
            Command::RenameTag { .. } => ("renameTag", "tag"),
            Command::SetTagColor { .. } => ("setTagColor", "tag"),
            Command::SetTagHotkey { .. } => ("setTagHotkey", "tag"),
            Command::SetTagChildrenExclusive { .. } => ("setTagChildrenExclusive", "tag"),
            Command::MoveTag { .. } => ("moveTag", "tag"),
            Command::MergeTags { .. } => ("mergeTags", "tag"),
            Command::DeleteTag { .. } => ("deleteTag", "tag"),
            Command::TagTracks { .. } => ("tagTracks", "track_tag"),
            Command::UntagTracks { .. } => ("untagTracks", "track_tag"),
            Command::CreateCrate { .. } => ("createCrate", "crate"),
            Command::RenameCrate { .. } => ("renameCrate", "crate"),
            Command::MoveCrate { .. } => ("moveCrate", "crate"),
            Command::DeleteCrate { .. } => ("deleteCrate", "crate"),
            Command::AddToCrate { .. } => ("addToCrate", "crate_track"),
            Command::RemoveFromCrate { .. } => ("removeFromCrate", "crate_track"),
            Command::MoveInCrate { .. } => ("moveInCrate", "crate_track"),
            Command::SetTrackField { .. } => ("setTrackField", "track"),
            Command::ImportLibraryData(_) => ("importLibraryData", "library"),
        }
    }

    /// Rejects commands that can't be applied, before anything is written. What depends on
    /// the library (names, parents, known ids) is checked while applying.
    pub(crate) fn validate(&self) -> Result<()> {
        let refuse_if = |bad: bool, why: &str| match bad {
            true => Err(Error::Invalid(why.into())),
            false => Ok(()),
        };
        const BAD_ID: &str = "invalid SoundCloud id";
        const NO_TRACKS: &str = "no tracks given";
        match self {
            Command::UpsertScTracks { tracks } | Command::UpsertFeedTracks { tracks } => {
                refuse_if(tracks.is_empty(), NO_TRACKS)?;
                refuse_if(tracks.iter().any(|t| t.sc_track_id == 0), BAD_ID)
            }
            Command::SetScLikes { likes, .. } => {
                refuse_if(likes.iter().any(|l| l.sc_track_id == 0), BAD_ID)
            }
            Command::SetScPlaylists { playlists, .. } => refuse_if(
                playlists
                    .iter()
                    .any(|p| p.sc_playlist_id == 0 || p.sc_track_ids.contains(&0)),
                BAD_ID,
            ),
            Command::AddFeedItems { items } => {
                refuse_if(items.is_empty(), "no feed items given")?;
                refuse_if(items.iter().any(|i| i.sc_track_id == 0), BAD_ID)
            }
            Command::SetFeedSeen { sc_track_ids, .. } | Command::AddToLibrary { sc_track_ids } => {
                refuse_if(sc_track_ids.is_empty(), NO_TRACKS)?;
                refuse_if(sc_track_ids.contains(&0), BAD_ID)
            }
            Command::RecordPlay {
                id,
                sc_track_id,
                started_at,
                listened_ms,
            } => refuse_if(
                id.is_empty() || *sc_track_id == 0 || *started_at <= 0 || *listened_ms < 0,
                &format!("invalid play record {self:?}"),
            ),
            Command::SetDrmOnly { sc_track_id, .. } => refuse_if(*sc_track_id == 0, BAD_ID),
            Command::SetTrackFile { sc_track_id, file } => {
                refuse_if(*sc_track_id == 0, BAD_ID)?;
                refuse_if(
                    [&file.path, &file.format, &file.content_hash, &file.source]
                        .iter()
                        .any(|v| v.trim().is_empty()),
                    &format!("incomplete file data {file:?}"),
                )
            }
            Command::SetLibrarySetting { name, .. } => refuse_if(
                name.is_empty() || name.contains('.'),
                &format!("invalid setting name {name:?}"),
            ),
            Command::TagTracks { track_ids, .. }
            | Command::UntagTracks { track_ids, .. }
            | Command::RemoveFromCrate { track_ids, .. } => {
                refuse_if(track_ids.is_empty(), NO_TRACKS)
            }
            Command::AddToCrate { entries, .. } | Command::MoveInCrate { entries, .. } => {
                refuse_if(entries.is_empty(), NO_TRACKS)
            }
            Command::SetTrackField { track_ids, field } => {
                refuse_if(track_ids.is_empty(), NO_TRACKS)?;
                field.validate()
            }
            Command::ImportLibraryData(data) => data.check_header(),
            _ => Ok(()),
        }
    }

    /// Applies the command inside `tx`. Returns the ids it touched, and for an import what
    /// it did.
    pub(crate) fn apply(
        &self,
        tx: &Transaction,
        now: i64,
    ) -> Result<(Vec<String>, Option<ImportSummary>)> {
        let ids: Result<Vec<String>> = match self {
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
                // The import changes too many things to name.
                return Ok((Vec::new(), Some(export::apply_import(tx, data, now)?)));
            }
        };
        Ok((ids?, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command as the change log holds it, with the entity logged for it. Existing
    /// logs contain these, so the JSON of a released command must stay readable.
    const LOGGED: &[(&str, &str)] = &[
        (
            "track",
            r##"{"type":"upsertScTracks","tracks":[{"scTrackId":1,"available":true,
                "permalinkUrl":"u","userId":2,"userName":"n","title":"t","artist":"a",
                "artworkUrl":"w","waveformUrl":"v","genre":"g","tagList":"l","bpm":124.5,
                "labelName":"b","releaseYear":2024,"durationMs":1000,"policy":"ALLOW",
                "streamable":true,"downloadable":false,"purchaseUrl":"p","purchaseTitle":"q",
                "playability":"full"}]}"##,
        ),
        ("track", r##"{"type":"upsertFeedTracks","tracks":[]}"##),
        ("track", r##"{"type":"addToLibrary","scTrackIds":[1,2]}"##),
        (
            "sc_like",
            r##"{"type":"setScLikes","likes":[{"scTrackId":1,"likedAt":"2024-01-01T00:00:00Z"}],
                "unliked":[2],"complete":true}"##,
        ),
        (
            "sc_playlist",
            r##"{"type":"setScPlaylists","playlists":[{"scPlaylistId":3,"title":"t","owner":"o",
                "artworkUrl":null,"permalinkUrl":"u","setType":"album","secretToken":"s",
                "isPrivate":true,"isOwn":true,"isLiked":false,"likedAt":null,"trackCount":2,
                "lastModified":"m","sort":4,"scTrackIds":[1,2]}],"removed":[5],"complete":false}"##,
        ),
        (
            "feed_item",
            r##"{"type":"addFeedItems","items":[{"scTrackId":1,"source":"repost",
                "scCreatedAt":"2024-01-01T00:00:00Z","by":"n"}]}"##,
        ),
        (
            "feed_item",
            r##"{"type":"setFeedSeen","scTrackIds":[1],"seen":true}"##,
        ),
        (
            "play_history",
            r##"{"type":"recordPlay","id":"i","scTrackId":1,"startedAt":5,"listenedMs":6}"##,
        ),
        (
            "track",
            r##"{"type":"setDrmOnly","scTrackId":1,"drmOnly":true}"##,
        ),
        (
            "track",
            r##"{"type":"setTrackFile","scTrackId":1,"file":{"path":"/a.m4a","format":"m4a",
                "lossless":false,"size":7,"contentHash":"h","source":"s","bitrateKbps":160}}"##,
        ),
        (
            "setting",
            r##"{"type":"setLibrarySetting","name":"n","value":[1]}"##,
        ),
        (
            "tag",
            r##"{"type":"createTag","id":"i","parentId":"p","name":"n","color":"#ff0000",
                "hotkey":"1"}"##,
        ),
        ("tag", r##"{"type":"renameTag","id":"i","name":"n"}"##),
        ("tag", r##"{"type":"setTagColor","id":"i","color":null}"##),
        ("tag", r##"{"type":"setTagHotkey","id":"i","hotkey":"2"}"##),
        (
            "tag",
            r##"{"type":"setTagChildrenExclusive","id":"i","childrenExclusive":true}"##,
        ),
        ("tag", r##"{"type":"moveTag","id":"i","parentId":null}"##),
        (
            "tag",
            r##"{"type":"mergeTags","sourceId":"s","targetId":"t"}"##,
        ),
        ("tag", r##"{"type":"deleteTag","id":"i"}"##),
        (
            "track_tag",
            r##"{"type":"tagTracks","tagId":"g","trackIds":["t"]}"##,
        ),
        (
            "track_tag",
            r##"{"type":"untagTracks","tagId":"g","trackIds":["t"]}"##,
        ),
        (
            "crate",
            r##"{"type":"createCrate","id":"i","parentId":null,"name":"n","kind":"folder"}"##,
        ),
        ("crate", r##"{"type":"renameCrate","id":"i","name":"n"}"##),
        ("crate", r##"{"type":"moveCrate","id":"i","parentId":"p"}"##),
        ("crate", r##"{"type":"deleteCrate","id":"i"}"##),
        (
            "crate_track",
            r##"{"type":"addToCrate","crateId":"c","entries":[{"trackId":"t","position":"a0"}]}"##,
        ),
        (
            "crate_track",
            r##"{"type":"removeFromCrate","crateId":"c","trackIds":["t"]}"##,
        ),
        (
            "crate_track",
            r##"{"type":"moveInCrate","crateId":"c","entries":[{"trackId":"t","position":"a1"}]}"##,
        ),
        (
            "track",
            r##"{"type":"setTrackField","trackIds":["t"],"field":{"field":"titleOverride","value":"x"}}"##,
        ),
        (
            "library",
            r##"{"type":"importLibraryData","format":"scdj-library-export","version":1,
                "exportedAt":1,"appVersion":"0.1.0","tracks":[],"tags":[],"crates":[],
                "librarySettings":{}}"##,
        ),
    ];

    #[test]
    fn logged_commands_stay_readable() {
        for (entity, json) in LOGGED {
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            let command: Command = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_value(&command).unwrap(), value);
            assert_eq!(
                command.log_entry(),
                (value["type"].as_str().unwrap(), *entity)
            );
        }
    }

    #[test]
    fn older_log_rows_still_parse() {
        let parse = |json| serde_json::from_str::<Command>(json).unwrap();
        assert_eq!(
            parse(r#"{"type":"setScLikes","likes":[]}"#),
            Command::SetScLikes {
                likes: vec![],
                unliked: vec![],
                complete: false,
            }
        );
        assert_eq!(
            parse(r#"{"type":"setScPlaylists","playlists":[]}"#),
            Command::SetScPlaylists {
                playlists: vec![],
                removed: vec![],
                complete: false,
            }
        );
    }

    #[test]
    fn logged_track_fields_stay_readable() {
        for json in [
            r##"{"field":"titleOverride","value":"x"}"##,
            r##"{"field":"artistOverride","value":"x"}"##,
            r##"{"field":"bpm","value":128.0}"##,
            r##"{"field":"key","value":"8A"}"##,
            r##"{"field":"energy","value":7}"##,
            r##"{"field":"rating","value":null}"##,
            r##"{"field":"color","value":"#e5484d"}"##,
            r##"{"field":"comment","value":"x"}"##,
        ] {
            let field: TrackField = serde_json::from_str(json).unwrap();
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_value(&field).unwrap(), value);
        }
    }
}
