//! The command layer: every change to the library is a [`Command`]. Executing one
//! applies it and appends it to the change log in the same transaction (PLAN.md §3), so
//! the log always matches the data: the basis for undo (Phase 5) and sync (Phase 9).
//!
//! Commands are plain serializable data. Ids of new things are chosen when the command
//! is created, not when it's applied, so applying the same command on another device
//! gives the same result.

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::model::ScTrackData;
use crate::repo;
use crate::settings::{self, Scope};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    /// Adds tracks from SoundCloud or updates their SoundCloud data. The user's own
    /// data (overrides, BPM, key, rating, …) is never changed.
    #[serde(rename_all = "camelCase")]
    UpsertScTracks { tracks: Vec<ScTrackData> },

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
            Command::SetLibrarySetting { .. } => "setLibrarySetting",
        }
    }

    /// The kind of thing the command changes.
    pub fn entity(&self) -> &'static str {
        match self {
            Command::UpsertScTracks { .. } => "track",
            Command::SetLibrarySetting { .. } => "setting",
        }
    }

    /// Rejects commands that can't be applied, before anything is written.
    pub(crate) fn validate(&self) -> Result<()> {
        match self {
            Command::UpsertScTracks { tracks } => {
                if tracks.is_empty() {
                    return Err(Error::Invalid("no tracks given".into()));
                }
                if let Some(bad) = tracks.iter().find(|t| t.sc_track_id == 0) {
                    return Err(Error::Invalid(format!("invalid SoundCloud id in {bad:?}")));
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
                .map(|track| repo::upsert_sc_track(tx, track, now))
                .collect(),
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
