//! Saved exports and the files they made (PLAN.md P8.8). They belong to this machine
//! (folders, drives), so they are written directly, like device settings, not through
//! commands and the change log.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::tree::find_live_item;
use super::{crate_kind, query_all};
use crate::error::Result;
use crate::hlc::wall_clock_ms;
use crate::ids::{new_id, playlist_id_for_soundcloud};
use crate::library::Library;
use crate::model::{
    CrateKind, ExportSource, LibraryQuery, NewSavedExport, SavedExport, Track, TrackScope,
};

const COLUMNS: &str = "id, source_json, name, device_key, device_name, device_kind, folder,
    mount_point, mount_root, created_at, last_synced_at";

fn saved_export_from_row(row: &Row) -> rusqlite::Result<SavedExport> {
    Ok(SavedExport {
        id: row.get(0)?,
        source: row.get(1)?,
        name: row.get(2)?,
        device_key: row.get(3)?,
        device_name: row.get(4)?,
        device_kind: row.get(5)?,
        folder: row.get(6)?,
        mount_point: row.get(7)?,
        mount_root: row.get(8)?,
        created_at: row.get(9)?,
        last_synced_at: row.get(10)?,
    })
}

/// "Techno › Hard Techno": a live tag or crate with the names of what it is in, like the UI
/// shows it. `None` if it is gone.
fn live_path(conn: &Connection, table: &str, id: &str) -> Result<Option<String>> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    let mut next = Some(id.to_string());
    // Each item once, in case synced ones ever contain each other.
    while let Some(id) = next.filter(|id| seen.insert(id.clone())) {
        let Some((parent_id, name)) = find_live_item(conn, table, &id)? else {
            break;
        };
        names.push(name);
        next = parent_id;
    }
    names.reverse();
    Ok((!names.is_empty()).then(|| names.join(" › ")))
}

impl Library {
    /// Remembers an export. One of the same list into the same folder of the same device is
    /// kept, with the names and mount given now. Returns its id.
    pub fn save_export(&self, export: &NewSavedExport) -> Result<String> {
        Ok(self.conn().query_row(
            "INSERT INTO saved_export
                 (id, source_json, name, device_key, device_name, device_kind, folder,
                  mount_point, mount_root, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (source_json, device_key, folder) DO UPDATE SET
                 name = excluded.name, device_name = excluded.device_name,
                 mount_point = excluded.mount_point, mount_root = excluded.mount_root
             RETURNING id",
            params![
                new_id(),
                serde_json::to_string(&export.source)?,
                export.name,
                export.device_key,
                export.device_name,
                export.device_kind,
                export.folder,
                export.mount_point,
                export.mount_root,
                wall_clock_ms() as i64,
            ],
            |r| r.get(0),
        )?)
    }

    /// Every saved export, by device, then name.
    pub fn saved_exports(&self) -> Result<Vec<SavedExport>> {
        query_all(
            self.conn(),
            &format!(
                "SELECT {COLUMNS} FROM saved_export
                 ORDER BY device_name COLLATE NOCASE, device_key, name COLLATE NOCASE, id"
            ),
            [],
            saved_export_from_row,
        )
    }

    pub fn saved_export(&self, id: &str) -> Result<Option<SavedExport>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM saved_export WHERE id = ?1"),
                [id],
                saved_export_from_row,
            )
            .optional()?)
    }

    /// Notes where the device of an export is mounted now.
    pub fn set_export_mount(&self, id: &str, mount_point: &str, mount_root: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE saved_export SET mount_point = ?1, mount_root = ?2 WHERE id = ?3",
            params![mount_point, mount_root, id],
        )?;
        Ok(())
    }

    /// Forgets a saved export and its files (which stay on disk).
    pub fn delete_saved_export(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM saved_export WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The names of the files an export made, by track (internal id).
    pub fn exported_files(&self, export_id: &str) -> Result<HashMap<String, String>> {
        query_all(
            self.conn(),
            "SELECT track_id, file_name FROM exported_file WHERE export_id = ?1",
            [export_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// The tracks (internal ids) an export couldn't get a file for the last time.
    pub fn skipped_tracks(&self, export_id: &str) -> Result<HashSet<String>> {
        query_all(
            self.conn(),
            "SELECT track_id FROM export_skipped WHERE export_id = ?1",
            [export_id],
            |r| r.get(0),
        )
    }

    /// Notes the file an export made for a track (internal id), in place of an earlier one.
    /// Does nothing if the export was deleted meanwhile.
    pub fn record_exported_file(
        &self,
        export_id: &str,
        track_id: &str,
        file_name: &str,
    ) -> Result<()> {
        let tx = self.conn().unchecked_transaction()?;
        tx.execute(
            "INSERT INTO exported_file (export_id, track_id, file_name, exported_at)
             SELECT id, ?2, ?3, ?4 FROM saved_export WHERE id = ?1
             ON CONFLICT (export_id, track_id) DO UPDATE SET
                 file_name = excluded.file_name, exported_at = excluded.exported_at",
            params![export_id, track_id, file_name, wall_clock_ms() as i64],
        )?;
        tx.execute(
            "DELETE FROM export_skipped WHERE export_id = ?1 AND track_id = ?2",
            [export_id, track_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Notes that there is no file to be had for a track (internal id) of an export. Does
    /// nothing if the export was deleted meanwhile.
    pub fn record_skipped_track(&self, export_id: &str, track_id: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO export_skipped (export_id, track_id, skipped_at)
             SELECT id, ?2, ?3 FROM saved_export WHERE id = ?1
             ON CONFLICT (export_id, track_id) DO UPDATE SET skipped_at = excluded.skipped_at",
            params![export_id, track_id, wall_clock_ms() as i64],
        )?;
        Ok(())
    }

    /// Notes that an export has everything its list has now.
    pub fn mark_export_synced(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE saved_export SET last_synced_at = ?1 WHERE id = ?2",
            params![wall_clock_ms() as i64, id],
        )?;
        Ok(())
    }

    /// What the list of an export is called now, and its tracks now, as its view shows them.
    /// `None` if the tag, crate or playlist is gone.
    pub fn export_source_tracks(
        &self,
        source: &ExportSource,
    ) -> Result<Option<(String, Vec<Track>)>> {
        let listing = |scope: TrackScope| {
            let query = LibraryQuery {
                scope,
                ..LibraryQuery::default()
            };
            self.tracks_by_rowids(&self.track_order(&query, None)?)
        };
        // The names match the headings in packages/ui/src/app/views.svelte.ts.
        let (name, tracks) = match source {
            ExportSource::Library => ("All tracks".to_string(), listing(TrackScope::All)?),
            ExportSource::Likes => ("Likes".to_string(), self.liked_tracks()?),
            ExportSource::NotHeard => (
                "Not heard yet".to_string(),
                listing(TrackScope::NotHeard { as_of: None })?,
            ),
            ExportSource::Untagged => (
                "Untagged".to_string(),
                listing(TrackScope::Untagged { as_of: None })?,
            ),
            ExportSource::Tag { id } => {
                let Some(name) = live_path(self.conn(), "tag", id)? else {
                    return Ok(None);
                };
                let tag_id = id.clone();
                (name, listing(TrackScope::Tag { tag_id })?)
            }
            ExportSource::Crate { id } => {
                let Some(name) = live_path(self.conn(), "crate", id)? else {
                    return Ok(None);
                };
                if crate_kind(self.conn(), id)? != CrateKind::Crate {
                    return Ok(None);
                }
                (name, self.crate_tracks(id)?)
            }
            ExportSource::Playlist { id } => {
                let title = self
                    .conn()
                    .query_row(
                        "SELECT title FROM sc_playlist WHERE id = ?1",
                        [playlist_id_for_soundcloud(*id)],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(title) = title else {
                    return Ok(None);
                };
                (title, self.sc_playlist_tracks(*id)?)
            }
        };
        Ok(Some((name, tracks)))
    }
}
