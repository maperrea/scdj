//! Crates and folders of crates, and the tracks in them (PLAN.md P4.7).

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::tags::clean_name;
use super::{track_columns, track_from_row};
use crate::command::CrateEntry;
use crate::error::{Error, Result};
use crate::model::{Crate, CrateKind, Track};

/// A live crate-tree item's (parent id, kind, name).
fn live_item(conn: &Connection, id: &str) -> Result<(Option<String>, CrateKind, String)> {
    conn.query_row(
        "SELECT parent_id, kind, name FROM crate WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| {
            let kind: String = r.get(1)?;
            Ok((
                r.get(0)?,
                if kind == "folder" {
                    CrateKind::Folder
                } else {
                    CrateKind::Crate
                },
                r.get(2)?,
            ))
        },
    )
    .optional()?
    .ok_or_else(|| Error::Invalid(format!("unknown crate {id}")))
}

/// Checks that `id` is a live item of the given kind.
fn require_kind(conn: &Connection, id: &str, wanted: CrateKind) -> Result<()> {
    let (_, kind, name) = live_item(conn, id)?;
    if kind != wanted {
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
    let lower = name.to_lowercase();
    let mut statement = conn.prepare(
        "SELECT name FROM crate WHERE parent_id IS ?1 AND deleted_at IS NULL AND id != ?2",
    )?;
    for other in statement.query_map(params![parent_id, except_id], |r| r.get::<_, String>(0))? {
        if other?.to_lowercase() == lower {
            return Err(Error::Invalid(format!(
                "there is already a crate or folder named {name:?} here"
            )));
        }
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
    let name = clean_name(name, "crate")?;
    if let Some(parent_id) = parent_id {
        require_kind(tx, parent_id, CrateKind::Folder)?;
    }
    check_name_free(tx, parent_id, &name, id)?;
    tx.execute(
        "INSERT INTO crate (id, parent_id, name, kind, sort, created_at)
         VALUES (?1, ?2, ?3, ?4, ?1, ?5)",
        params![id, parent_id, name, kind.as_str(), now],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn rename_crate(tx: &Transaction, id: &str, name: &str) -> Result<Vec<String>> {
    let name = clean_name(name, "crate")?;
    let (parent_id, _, _) = live_item(tx, id)?;
    check_name_free(tx, parent_id.as_deref(), &name, id)?;
    tx.execute(
        "UPDATE crate SET name = ?1 WHERE id = ?2",
        params![name, id],
    )?;
    Ok(vec![id.to_string()])
}

/// `id` and every live item below it.
fn subtree(conn: &Connection, id: &str) -> Result<Vec<String>> {
    let ids = conn
        .prepare(
            "WITH RECURSIVE sub (id) AS (
                 SELECT id FROM crate WHERE id = ?1
                 UNION
                 SELECT c.id FROM crate c JOIN sub ON c.parent_id = sub.id
                 WHERE c.deleted_at IS NULL)
             SELECT id FROM sub",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

pub(crate) fn move_crate(
    tx: &Transaction,
    id: &str,
    parent_id: Option<&str>,
) -> Result<Vec<String>> {
    let (_, _, name) = live_item(tx, id)?;
    if let Some(parent_id) = parent_id {
        require_kind(tx, parent_id, CrateKind::Folder)?;
        if subtree(tx, id)?.iter().any(|i| i == parent_id) {
            return Err(Error::Invalid(format!(
                "can't move {name:?} into itself or something inside it"
            )));
        }
    }
    check_name_free(tx, parent_id, &name, id)?;
    tx.execute(
        "UPDATE crate SET parent_id = ?1 WHERE id = ?2",
        params![parent_id, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn delete_crate(tx: &Transaction, id: &str, now: i64) -> Result<Vec<String>> {
    live_item(tx, id)?;
    let ids = subtree(tx, id)?;
    for item in &ids {
        tx.execute("DELETE FROM crate_track WHERE crate_id = ?1", [item])?;
        tx.execute(
            "UPDATE crate SET deleted_at = ?1 WHERE id = ?2",
            params![now, item],
        )?;
    }
    Ok(ids)
}

fn track_exists(tx: &Transaction, track_id: &str) -> Result<bool> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM track WHERE id = ?1 AND deleted_at IS NULL",
            [track_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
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
        if !track_exists(tx, &entry.track_id)? {
            return Err(Error::Invalid(format!("unknown track {}", entry.track_id)));
        }
        tx.execute(
            "UPDATE track SET in_library = 1, updated_at = ?1 WHERE id = ?2 AND in_library = 0",
            params![now, entry.track_id],
        )?;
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

/// The live crates and folders (the tree is built from `parent_id`).
pub(crate) fn list_crates(conn: &Connection) -> Result<Vec<Crate>> {
    let crates = conn
        .prepare(
            "SELECT c.id, c.parent_id, c.name, c.kind,
                    (SELECT count(*) FROM crate_track ct
                     JOIN track t ON t.id = ct.track_id AND t.deleted_at IS NULL
                     WHERE ct.crate_id = c.id)
             FROM crate c WHERE c.deleted_at IS NULL ORDER BY c.sort, c.name, c.id",
        )?
        .query_map([], |r| {
            let kind: String = r.get(3)?;
            Ok(Crate {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                kind: if kind == "folder" {
                    CrateKind::Folder
                } else {
                    CrateKind::Crate
                },
                track_count: r.get::<_, i64>(4)? as u64,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(crates)
}

/// The live tracks of a crate in their order. Fails for an unknown crate or a folder.
pub(crate) fn list_crate_tracks(conn: &Connection, crate_id: &str) -> Result<Vec<Track>> {
    require_kind(conn, crate_id, CrateKind::Crate)?;
    let columns = track_columns("t");
    let tracks = conn
        .prepare(&format!(
            "SELECT {columns} FROM crate_track ct JOIN track t ON t.id = ct.track_id
             WHERE ct.crate_id = ?1 AND t.deleted_at IS NULL
             ORDER BY ct.position, ct.track_id"
        ))?
        .query_map([crate_id], track_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(tracks)
}

/// The ids of the live crates a track is in.
pub(crate) fn crate_ids_for_track(conn: &Connection, track_id: &str) -> Result<Vec<String>> {
    let ids = conn
        .prepare(
            "SELECT c.id FROM crate_track ct JOIN crate c ON c.id = ct.crate_id
             WHERE ct.track_id = ?1 AND c.deleted_at IS NULL ORDER BY c.name, c.id",
        )?
        .query_map([track_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

/// A crate's (track id, position) pairs in order. Fails for an unknown crate or a folder.
pub(crate) fn crate_positions(conn: &Connection, crate_id: &str) -> Result<Vec<(String, String)>> {
    require_kind(conn, crate_id, CrateKind::Crate)?;
    let rows = conn
        .prepare(
            "SELECT track_id, position FROM crate_track WHERE crate_id = ?1
             ORDER BY position, track_id",
        )?
        .query_map([crate_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}
