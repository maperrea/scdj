//! The library: one SQLite database, changed only through [`Command`]s.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior};
use tracing::debug;

use crate::command::{Command, Outcome};
use crate::error::Result;
use crate::hlc::{next_timestamp, wall_clock_ms};
use crate::ids::new_id;
use crate::model::PlayStats;
use crate::settings::{Scope, SettingKey, SettingValue};
use crate::{db, repo};

const DEVICE_ID_KEY: &str = "device_id";

/// Environment variable that overrides where the library is stored.
pub const LIBRARY_ENV: &str = "SCDJ_LIBRARY";

/// A listen shorter than this (ms) isn't recorded, so skipping through tracks quickly
/// doesn't count as hearing them. Previews count.
pub const HEARD_MIN_MS: i64 = 5_000;

pub struct Library {
    conn: Connection,
    device_id: String,
}

impl Library {
    /// Where the library lives by default: `~/.local/share/scdj/library.db` on Linux.
    pub fn default_path() -> Option<PathBuf> {
        scdj_platform::Paths::detect().map(|paths| paths.library_file())
    }

    /// The library to use: `$SCDJ_LIBRARY` if set (e.g. a separate file with fake data),
    /// otherwise [`Self::default_path`]. Shared by the app and the CLI.
    pub fn configured_path() -> Option<PathBuf> {
        std::env::var_os(LIBRARY_ENV)
            .map(PathBuf::from)
            .or_else(Self::default_path)
    }

    /// Opens (or creates) the library at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(db::open(path)?)
    }

    /// A library that only lives in memory (tests, tools).
    pub fn open_in_memory() -> Result<Self> {
        Self::init(db::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // Each database gets its own device id on first use; it marks this device's
        // entries in the change log.
        let device_id = match repo::get_setting::<String>(&conn, DEVICE_ID_KEY)? {
            Some(id) => id,
            None => {
                let id = new_id();
                repo::set_setting(&conn, DEVICE_ID_KEY, &id)?;
                id
            }
        };
        Ok(Self { conn, device_id })
    }

    /// For the reads in `repo` and other modules of this crate.
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// Applies a command and records it in the change log, atomically: either both
    /// happen or neither does.
    pub fn execute(&mut self, command: Command) -> Result<Outcome> {
        self.execute_built(|_| Ok(Some(command)))
    }

    /// Like [`Self::execute`] for a command that depends on what the library holds: `build`
    /// reads inside the same transaction that applies the command, so nothing can change in
    /// between. `None` means there is nothing to do (no change-log entry).
    pub(crate) fn execute_built(
        &mut self,
        build: impl FnOnce(&rusqlite::Transaction) -> Result<Option<Command>>,
    ) -> Result<Outcome> {
        // Immediate: a transaction that starts by reading can't wait for another process's
        // write lock later on; SQLite fails it at once.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = wall_clock_ms();
        let hlc = next_timestamp(repo::last_hlc(&tx)?.as_deref(), now, &self.device_id);
        let now = now as i64;
        let Some(command) = build(&tx)? else {
            return Ok(Outcome::default());
        };
        command.validate()?;
        let data_json = serde_json::to_string(&command)?;
        let (ids, import) = command.apply(&tx, now)?;
        if import.as_ref().is_some_and(|summary| summary.is_noop()) {
            // Nothing changed: no change-log entry (the dropped transaction rolls back).
            return Ok(Outcome {
                import,
                ..Outcome::default()
            });
        }
        let (op, entity) = command.log_entry();
        let entity_id = (ids.len() == 1).then(|| ids[0].as_str());
        let seq = repo::append_change(
            &tx,
            &repo::NewChange {
                hlc: &hlc,
                device_id: &self.device_id,
                op,
                entity,
                entity_id,
                data_json: &data_json,
            },
        )?;
        tx.commit()?;
        debug!(op, seq, changed = ids.len(), "command executed");
        Ok(Outcome { seq, ids, import })
    }

    // ---- Settings ----

    /// A setting's value, or `None` if it was never set (use the setting's default).
    pub fn setting<T: SettingValue>(&self, key: &SettingKey<T>) -> Result<Option<T>> {
        repo::get_setting(&self.conn, &key.storage_key())
    }

    /// Changes a setting; `None` resets it to its default. Library settings go through
    /// the command layer (and the change log); device settings are written directly,
    /// since they never leave this device.
    pub fn set_setting<T: SettingValue>(
        &mut self,
        key: &SettingKey<T>,
        value: Option<&T>,
    ) -> Result<()> {
        match key.scope {
            Scope::Device => match value {
                Some(value) => repo::set_setting(&self.conn, &key.storage_key(), value),
                None => repo::delete_setting(&self.conn, &key.storage_key()),
            },
            Scope::Library => {
                let value = value.map(serde_json::to_value).transpose()?;
                self.execute(Command::SetLibrarySetting {
                    name: key.name.to_string(),
                    value,
                })
                .map(|_| ())
            }
        }
    }

    /// A mark of the time now (unix ms), for [`TrackScope::Untagged`]'s `as_of`.
    pub fn tag_mark(&self) -> i64 {
        wall_clock_ms() as i64
    }

    /// Records that a track (SoundCloud id) was listened to, for `listened_ms` from
    /// `started_at` (unix ms). Returns the track's new statistics, or `None` without
    /// writing anything when the listen was too short ([`HEARD_MIN_MS`]) or the track
    /// isn't stored (e.g. a search result never kept).
    pub fn record_play(
        &mut self,
        sc_track_id: u64,
        started_at: i64,
        listened_ms: i64,
    ) -> Result<Option<PlayStats>> {
        if listened_ms < HEARD_MIN_MS || repo::play_stats(&self.conn, sc_track_id)?.is_none() {
            return Ok(None);
        }
        self.execute(Command::RecordPlay {
            id: new_id(),
            sc_track_id,
            started_at,
            listened_ms,
        })?;
        repo::play_stats(&self.conn, sc_track_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::track_id_for_soundcloud;
    use crate::{ScTrackData, TrackScope};

    fn sc_track(id: u64, title: &str) -> ScTrackData {
        ScTrackData {
            sc_track_id: id,
            available: true,
            title: Some(title.into()),
            user_name: Some("uploader".into()),
            bpm: Some(124.0),
            ..ScTrackData::default()
        }
    }

    #[test]
    fn reimports_never_touch_the_users_own_data() {
        let mut lib = Library::open_in_memory().unwrap();
        lib.execute(Command::UpsertScTracks {
            tracks: vec![sc_track(7, "Old title")],
        })
        .unwrap();
        let id = track_id_for_soundcloud(7);
        // The user's own edits (commands for these come in Phase 4).
        lib.conn
            .execute(
                "UPDATE track SET title_override = 'My title', bpm = 126, rating = 4 WHERE id = ?1",
                [&id],
            )
            .unwrap();

        lib.execute(Command::UpsertScTracks {
            tracks: vec![ScTrackData {
                bpm: Some(125.0),
                ..sc_track(7, "New title")
            }],
        })
        .unwrap();
        let track = lib.track(&id).unwrap().unwrap();
        assert_eq!(track.sc_title.as_deref(), Some("New title"));
        assert_eq!(track.sc_bpm, Some(125.0));
        assert_eq!(track.title(), "My title");
        assert_eq!(track.effective_bpm(), Some(126.0));
        assert_eq!(track.rating, Some(4));
    }

    #[test]
    fn a_failing_command_leaves_no_trace() {
        let mut lib = Library::open_in_memory().unwrap();
        // Make the second insert fail after the first one went through.
        lib.conn
            .execute_batch(
                "CREATE TRIGGER fail BEFORE INSERT ON track WHEN NEW.sc_track_id = 2
                 BEGIN SELECT RAISE(ABORT, 'boom'); END;",
            )
            .unwrap();
        let result = lib.execute(Command::UpsertScTracks {
            tracks: vec![sc_track(1, "one"), sc_track(2, "two")],
        });
        assert!(result.is_err());
        assert_eq!(
            lib.track_count(None, TrackScope::All, &Default::default())
                .unwrap(),
            0
        );
        assert!(lib.changes_since(0, 10).unwrap().is_empty());
    }
}
