//! Crates and folders of crates, and the tracks in them (PLAN.md P4.7).

use rusqlite::{Connection, Transaction, params};

use super::tree::{check_not_inside, clean_name, find_by_name, live_item, subtree};
use super::{put_in_library, query_all, track_columns, track_from_row};
use crate::command::CrateEntry;
use crate::error::{Error, Result};
use crate::library::Library;
use crate::model::{Crate, CrateKind, Track};

pub(crate) fn crate_kind(conn: &Connection, id: &str) -> Result<CrateKind> {
    Ok(conn.query_row("SELECT kind FROM crate WHERE id = ?1", [id], |r| r.get(0))?)
}

/// Checks that `id` is a live item of the given kind.
fn require_kind(conn: &Connection, id: &str, wanted: CrateKind) -> Result<()> {
    let (_, name) = live_item(conn, "crate", id)?;
    if crate_kind(conn, id)? != wanted {
        return Err(Error::Invalid(match wanted {
            CrateKind::Folder => format!("{name:?} is a crate, not a folder"),
            CrateKind::Crate => format!("{name:?} is a folder, not a crate"),
        }));
    }
    Ok(())
}

fn check_name_free(
    conn: &Connection,
    parent_id: Option<&str>,
    name: &str,
    except_id: &str,
) -> Result<()> {
    if find_by_name(conn, "crate", parent_id, name, except_id)?.is_some() {
        return Err(Error::Invalid(format!(
            "there is already a crate or folder named {name:?} here"
        )));
    }
    Ok(())
}

pub(crate) fn create_crate(
    tx: &Transaction,
    id: &str,
    parent_id: Option<&str>,
    name: &str,
    kind: CrateKind,
    now: i64,
) -> Result<Vec<String>> {
    let name = clean_name("crate", name)?;
    if let Some(parent_id) = parent_id {
        require_kind(tx, parent_id, CrateKind::Folder)?;
    }
    check_name_free(tx, parent_id, &name, id)?;
    tx.execute(
        "INSERT INTO crate (id, parent_id, name, kind, sort, created_at)
         VALUES (?1, ?2, ?3, ?4, ?1, ?5)",
        params![id, parent_id, name, kind, now],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn rename_crate(tx: &Transaction, id: &str, name: &str) -> Result<Vec<String>> {
    let name = clean_name("crate", name)?;
    let (parent_id, _) = live_item(tx, "crate", id)?;
    check_name_free(tx, parent_id.as_deref(), &name, id)?;
    tx.execute(
        "UPDATE crate SET name = ?1 WHERE id = ?2",
        params![name, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn move_crate(
    tx: &Transaction,
    id: &str,
    parent_id: Option<&str>,
) -> Result<Vec<String>> {
    let (_, name) = live_item(tx, "crate", id)?;
    if let Some(parent_id) = parent_id {
        require_kind(tx, parent_id, CrateKind::Folder)?;
        check_not_inside(tx, "crate", id, parent_id)?;
    }
    check_name_free(tx, parent_id, &name, id)?;
    tx.execute(
        "UPDATE crate SET parent_id = ?1 WHERE id = ?2",
        params![parent_id, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn delete_crate(tx: &Transaction, id: &str, now: i64) -> Result<Vec<String>> {
    live_item(tx, "crate", id)?;
    let ids = subtree(tx, "crate", id)?;
    for item in &ids {
        tx.execute("DELETE FROM crate_track WHERE crate_id = ?1", [item])?;
        tx.execute(
            "UPDATE crate SET deleted_at = ?1 WHERE id = ?2",
            params![now, item],
        )?;
    }
    Ok(ids)
}

/// Adds tracks to a crate and puts them into the library. Returns the tracks added.
pub(crate) fn add_to_crate(
    tx: &Transaction,
    crate_id: &str,
    entries: &[CrateEntry],
    now: i64,
) -> Result<Vec<String>> {
    require_kind(tx, crate_id, CrateKind::Crate)?;
    let mut added = Vec::new();
    for entry in entries {
        put_in_library(tx, &entry.track_id, now)?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO crate_track (crate_id, track_id, position, added_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![crate_id, entry.track_id, entry.position, now],
        )?;
        if inserted > 0 {
            added.push(entry.track_id.clone());
        }
    }
    Ok(added)
}

/// Removes tracks from a crate. Returns the tracks that were in it.
pub(crate) fn remove_from_crate(
    tx: &Transaction,
    crate_id: &str,
    track_ids: &[String],
) -> Result<Vec<String>> {
    require_kind(tx, crate_id, CrateKind::Crate)?;
    let mut removed = Vec::new();
    for track_id in track_ids {
        let n = tx.execute(
            "DELETE FROM crate_track WHERE crate_id = ?1 AND track_id = ?2",
            params![crate_id, track_id],
        )?;
        if n > 0 {
            removed.push(track_id.clone());
        }
    }
    Ok(removed)
}

/// Sets new positions for tracks of a crate.
pub(crate) fn move_in_crate(
    tx: &Transaction,
    crate_id: &str,
    entries: &[CrateEntry],
) -> Result<Vec<String>> {
    require_kind(tx, crate_id, CrateKind::Crate)?;
    let mut moved = Vec::new();
    for entry in entries {
        let n = tx.execute(
            "UPDATE crate_track SET position = ?1 WHERE crate_id = ?2 AND track_id = ?3",
            params![entry.position, crate_id, entry.track_id],
        )?;
        if n == 0 {
            return Err(Error::Invalid(format!(
                "track {} is not in this crate",
                entry.track_id
            )));
        }
        moved.push(entry.track_id.clone());
    }
    Ok(moved)
}

// ---- Reads --------------------------------------------------------------------

/// A crate's (track id, position) pairs in order. Fails for an unknown crate or a folder.
pub(crate) fn crate_positions(conn: &Connection, crate_id: &str) -> Result<Vec<(String, String)>> {
    require_kind(conn, crate_id, CrateKind::Crate)?;
    query_all(
        conn,
        "SELECT track_id, position FROM crate_track WHERE crate_id = ?1
         ORDER BY position, track_id",
        [crate_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

impl Library {
    /// Every live crate and folder (build the tree from `parent_id`).
    pub fn crates(&self) -> Result<Vec<Crate>> {
        query_all(
            self.conn(),
            "SELECT c.id, c.parent_id, c.name, c.kind,
                    (SELECT count(*) FROM crate_track ct
                     JOIN track t ON t.id = ct.track_id AND t.deleted_at IS NULL
                     WHERE ct.crate_id = c.id)
             FROM crate c WHERE c.deleted_at IS NULL ORDER BY c.sort, c.name, c.id",
            [],
            |r| {
                Ok(Crate {
                    id: r.get(0)?,
                    parent_id: r.get(1)?,
                    name: r.get(2)?,
                    kind: r.get(3)?,
                    track_count: r.get(4)?,
                })
            },
        )
    }

    /// The live tracks of a crate in their order. Fails for an unknown crate or a folder.
    pub fn crate_tracks(&self, crate_id: &str) -> Result<Vec<Track>> {
        require_kind(self.conn(), crate_id, CrateKind::Crate)?;
        let sql = format!(
            "SELECT {} FROM crate_track ct JOIN track t ON t.id = ct.track_id
             WHERE ct.crate_id = ?1 AND t.deleted_at IS NULL
             ORDER BY ct.position, ct.track_id",
            track_columns("t")
        );
        query_all(self.conn(), &sql, [crate_id], track_from_row)
    }

    /// The ids of the live crates a track (internal id) is in.
    pub fn crate_ids_for_track(&self, track_id: &str) -> Result<Vec<String>> {
        query_all(
            self.conn(),
            "SELECT c.id FROM crate_track ct JOIN crate c ON c.id = ct.crate_id
             WHERE ct.track_id = ?1 AND c.deleted_at IS NULL ORDER BY c.name, c.id",
            [track_id],
            |r| r.get(0),
        )
    }
}
