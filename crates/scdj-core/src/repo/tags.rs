//! User tags: the tag tree and its use on tracks (PLAN.md P4.4, P4.4.1).

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::tree::{check_not_inside, clean_name, find_by_name, live_item, subtree};
use super::{put_in_library, query_all};
use crate::error::{Error, Result};
use crate::library::Library;
use crate::model::Tag;
use crate::track_fields::check_color;

pub(crate) fn check_hotkey(hotkey: Option<&str>) -> Result<()> {
    match hotkey {
        Some(k) if !matches!(k.as_bytes(), [b'1'..=b'9']) => Err(Error::Invalid(format!(
            "invalid tag hotkey {k:?} (expected 1 to 9)"
        ))),
        _ => Ok(()),
    }
}

/// The live children of `parent_id` (`None`: the top level) as (id, name, hotkey).
pub(crate) fn live_children(
    conn: &Connection,
    parent_id: Option<&str>,
) -> Result<Vec<(String, String, Option<String>)>> {
    query_all(
        conn,
        "SELECT id, name, hotkey FROM tag
         WHERE parent_id IS ?1 AND deleted_at IS NULL ORDER BY sort, name, id",
        [parent_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
}

/// A live tag's (parent id, name).
fn live_tag(conn: &Connection, id: &str) -> Result<(Option<String>, String)> {
    live_item(conn, "tag", id)
}

/// Fails when a live sibling of the tag `except_id` under `parent_id` has the name
/// (case-insensitive).
fn check_tag_name_free(
    conn: &Connection,
    parent_id: Option<&str>,
    name: &str,
    except_id: &str,
) -> Result<()> {
    if find_by_name(conn, "tag", parent_id, name, except_id)?.is_none() {
        return Ok(());
    }
    Err(Error::Invalid(if parent_id.is_some() {
        format!("there is already a tag named {name:?} under the same tag")
    } else {
        format!("there is already a top-level tag named {name:?}")
    }))
}

/// How many tracks have two or more live direct children of the tag.
fn exclusive_conflicts(conn: &Connection, parent_id: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT count(*) FROM (
            SELECT tt.track_id FROM track_tag tt
            JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
            WHERE g.parent_id = ?1
            GROUP BY tt.track_id HAVING count(*) > 1)",
        [parent_id],
        |r| r.get(0),
    )?)
}

/// After a change: fails when the live tag `parent_id` has exclusive children and a
/// track has several of them. The caller's transaction then rolls the change back.
fn check_exclusive(tx: &Transaction, parent_id: &str) -> Result<()> {
    let Some((true, name)) = tx
        .query_row(
            "SELECT children_exclusive, name FROM tag WHERE id = ?1 AND deleted_at IS NULL",
            [parent_id],
            |r| Ok((r.get::<_, bool>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(());
    };
    let conflicts = exclusive_conflicts(tx, parent_id)?;
    if conflicts > 0 {
        return Err(Error::Invalid(format!(
            "{conflicts} tracks would have more than one tag under \u{201c}{name}\u{201d}"
        )));
    }
    Ok(())
}

// ---- Tags ---------------------------------------------------------------------

/// Takes `hotkey` away from the other children of `parent_id`.
fn free_hotkey(tx: &Transaction, parent_id: &str, hotkey: &str, except_id: &str) -> Result<()> {
    tx.execute(
        "UPDATE tag SET hotkey = NULL
         WHERE parent_id = ?1 AND hotkey = ?2 AND id != ?3 AND deleted_at IS NULL",
        params![parent_id, hotkey, except_id],
    )?;
    Ok(())
}

pub(crate) fn create_tag(
    tx: &Transaction,
    id: &str,
    parent_id: Option<&str>,
    name: &str,
    color: Option<&str>,
    hotkey: Option<&str>,
    now: i64,
) -> Result<Vec<String>> {
    let name = clean_name("tag", name)?;
    check_color(color)?;
    check_hotkey(hotkey)?;
    if let Some(parent_id) = parent_id {
        live_tag(tx, parent_id)?;
    } else if hotkey.is_some() {
        return Err(Error::Invalid("top-level tags have no tag key".into()));
    }
    check_tag_name_free(tx, parent_id, &name, id)?;
    if let (Some(parent_id), Some(hotkey)) = (parent_id, hotkey) {
        free_hotkey(tx, parent_id, hotkey, id)?;
    }
    tx.execute(
        "INSERT INTO tag (id, parent_id, name, color, hotkey, sort, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?1, ?6)",
        params![id, parent_id, name, color, hotkey, now],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn rename_tag(tx: &Transaction, id: &str, name: &str) -> Result<Vec<String>> {
    let name = clean_name("tag", name)?;
    let (parent_id, _) = live_tag(tx, id)?;
    check_tag_name_free(tx, parent_id.as_deref(), &name, id)?;
    tx.execute("UPDATE tag SET name = ?1 WHERE id = ?2", params![name, id])?;
    Ok(vec![id.to_string()])
}

pub(crate) fn set_tag_color(
    tx: &Transaction,
    id: &str,
    color: Option<&str>,
) -> Result<Vec<String>> {
    check_color(color)?;
    live_tag(tx, id)?;
    tx.execute(
        "UPDATE tag SET color = ?1 WHERE id = ?2",
        params![color, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn set_tag_hotkey(
    tx: &Transaction,
    id: &str,
    hotkey: Option<&str>,
) -> Result<Vec<String>> {
    check_hotkey(hotkey)?;
    let (parent_id, _) = live_tag(tx, id)?;
    let Some(parent_id) = parent_id else {
        return Err(Error::Invalid("top-level tags have no tag key".into()));
    };
    if let Some(hotkey) = hotkey {
        free_hotkey(tx, &parent_id, hotkey, id)?;
    }
    tx.execute(
        "UPDATE tag SET hotkey = ?1 WHERE id = ?2",
        params![hotkey, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn set_tag_children_exclusive(
    tx: &Transaction,
    id: &str,
    children_exclusive: bool,
) -> Result<Vec<String>> {
    live_tag(tx, id)?;
    if children_exclusive {
        let conflicts = exclusive_conflicts(tx, id)?;
        if conflicts > 0 {
            return Err(Error::Invalid(format!(
                "{conflicts} tracks have more than one tag under this tag"
            )));
        }
    }
    tx.execute(
        "UPDATE tag SET children_exclusive = ?1 WHERE id = ?2",
        params![children_exclusive, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn move_tag(tx: &Transaction, id: &str, parent_id: Option<&str>) -> Result<Vec<String>> {
    let (_, name) = live_tag(tx, id)?;
    if let Some(parent_id) = parent_id {
        live_tag(tx, parent_id)?;
        check_not_inside(tx, "tag", id, parent_id)?;
    }
    check_tag_name_free(tx, parent_id, &name, id)?;
    // The tag key stays when it is still free among the new siblings.
    let kept_hotkey: Option<String> = match parent_id {
        Some(parent_id) => {
            let own: Option<String> =
                tx.query_row("SELECT hotkey FROM tag WHERE id = ?1", [id], |r| r.get(0))?;
            let siblings = live_children(tx, Some(parent_id))?;
            own.filter(|key| {
                !siblings
                    .iter()
                    .any(|(s, _, k)| s != id && k.as_deref() == Some(key))
            })
        }
        None => None,
    };
    tx.execute(
        "UPDATE tag SET parent_id = ?1, hotkey = ?2 WHERE id = ?3",
        params![parent_id, kept_hotkey, id],
    )?;
    if let Some(parent_id) = parent_id {
        check_exclusive(tx, parent_id)?;
    }
    Ok(vec![id.to_string()])
}

pub(crate) fn merge_tags(
    tx: &Transaction,
    source_id: &str,
    target_id: &str,
    now: i64,
) -> Result<Vec<String>> {
    if source_id == target_id {
        return Err(Error::Invalid("a tag can't be merged into itself".into()));
    }
    let (_, source_name) = live_tag(tx, source_id)?;
    let (target_parent, _) = live_tag(tx, target_id)?;
    if subtree(tx, "tag", source_id)?
        .iter()
        .any(|t| t == target_id)
    {
        return Err(Error::Invalid(format!(
            "can't merge {source_name:?} into something inside it"
        )));
    }
    // The source goes first: while it is live it still holds its name under its parent
    // (a child of it may be going to that parent).
    tx.execute(
        "UPDATE tag SET deleted_at = ?1 WHERE id = ?2",
        params![now, source_id],
    )?;
    // The children of the source move under the target.
    let mut taken: Vec<(String, Option<String>)> = live_children(tx, Some(target_id))?
        .into_iter()
        .map(|(_, name, key)| (name.to_lowercase(), key))
        .collect();
    let moving = live_children(tx, Some(source_id))?;
    for (_, name, _) in &moving {
        if taken.iter().any(|(other, _)| *other == name.to_lowercase()) {
            return Err(Error::Invalid(format!(
                "both tags have a tag named {name:?} under them"
            )));
        }
    }
    for (child_id, name, hotkey) in moving {
        let hotkey = hotkey.filter(|key| !taken.iter().any(|(_, k)| k.as_ref() == Some(key)));
        taken.push((name.to_lowercase(), hotkey.clone()));
        tx.execute(
            "UPDATE tag SET parent_id = ?1, hotkey = ?2 WHERE id = ?3",
            params![target_id, hotkey, child_id],
        )?;
    }
    // Tracks with both keep the earlier time.
    tx.execute(
        "UPDATE track_tag SET created_at = MIN(created_at,
             (SELECT s.created_at FROM track_tag s
              WHERE s.tag_id = ?1 AND s.track_id = track_tag.track_id))
         WHERE tag_id = ?2 AND track_id IN (SELECT track_id FROM track_tag WHERE tag_id = ?1)",
        params![source_id, target_id],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO track_tag (track_id, tag_id, created_at)
         SELECT track_id, ?2, created_at FROM track_tag WHERE tag_id = ?1",
        params![source_id, target_id],
    )?;
    tx.execute("DELETE FROM track_tag WHERE tag_id = ?1", [source_id])?;
    if let Some(target_parent) = target_parent {
        check_exclusive(tx, &target_parent)?;
    }
    check_exclusive(tx, target_id)?;
    Ok(vec![source_id.to_string(), target_id.to_string()])
}

pub(crate) fn delete_tag(tx: &Transaction, id: &str, now: i64) -> Result<Vec<String>> {
    live_tag(tx, id)?;
    for tag in subtree(tx, "tag", id)? {
        tx.execute("DELETE FROM track_tag WHERE tag_id = ?1", [&tag])?;
        tx.execute(
            "UPDATE tag SET deleted_at = ?1 WHERE id = ?2",
            params![now, tag],
        )?;
    }
    Ok(vec![id.to_string()])
}

// ---- Tagging tracks -----------------------------------------------------------

/// The parent id when it is a live tag with exclusive children.
fn exclusive_parent(conn: &Connection, parent_id: Option<&str>) -> Result<Option<String>> {
    let Some(parent_id) = parent_id else {
        return Ok(None);
    };
    let exclusive: bool = conn
        .query_row(
            "SELECT children_exclusive FROM tag WHERE id = ?1 AND deleted_at IS NULL",
            [parent_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    Ok(exclusive.then(|| parent_id.to_string()))
}

/// Tags tracks and puts them into the library. Returns the tracks that changed.
pub(crate) fn tag_tracks(
    tx: &Transaction,
    tag_id: &str,
    track_ids: &[String],
    now: i64,
) -> Result<Vec<String>> {
    let (parent_id, _) = live_tag(tx, tag_id)?;
    let exclusive_parent = exclusive_parent(tx, parent_id.as_deref())?;
    let mut changed = Vec::new();
    for track_id in track_ids {
        let mut did = usize::from(put_in_library(tx, track_id, now)?);
        if let Some(parent_id) = &exclusive_parent {
            did += tx.execute(
                "DELETE FROM track_tag WHERE track_id = ?1 AND tag_id != ?2
                 AND tag_id IN (SELECT id FROM tag WHERE parent_id = ?3 AND deleted_at IS NULL)",
                params![track_id, tag_id, parent_id],
            )?;
        }
        did += tx.execute(
            "INSERT OR IGNORE INTO track_tag (track_id, tag_id, created_at) VALUES (?1, ?2, ?3)",
            params![track_id, tag_id, now],
        )?;
        if did > 0 {
            changed.push(track_id.clone());
        }
    }
    Ok(changed)
}

/// Removes a tag from tracks. Returns the tracks that had it.
pub(crate) fn untag_tracks(
    tx: &Transaction,
    tag_id: &str,
    track_ids: &[String],
) -> Result<Vec<String>> {
    live_tag(tx, tag_id)?;
    let mut changed = Vec::new();
    for track_id in track_ids {
        let removed = tx.execute(
            "DELETE FROM track_tag WHERE track_id = ?1 AND tag_id = ?2",
            params![track_id, tag_id],
        )?;
        if removed > 0 {
            changed.push(track_id.clone());
        }
    }
    Ok(changed)
}

/// The tracks that tagging with `tag_id` would change: not in the library yet, without
/// the tag, or (parent with exclusive children) with another child of the parent. Unknown tracks are
/// kept, so applying the command reports them. Fails for an unknown tag.
pub(crate) fn tracks_to_tag(
    conn: &Connection,
    tag_id: &str,
    track_ids: &[String],
) -> Result<Vec<String>> {
    let (parent_id, _) = live_tag(conn, tag_id)?;
    let exclusive = exclusive_parent(conn, parent_id.as_deref())?.is_some();
    let mut statement = conn.prepare(
        "SELECT t.in_library,
                EXISTS (SELECT 1 FROM track_tag WHERE track_id = t.id AND tag_id = ?2),
                EXISTS (SELECT 1 FROM track_tag tt JOIN tag g ON g.id = tt.tag_id
                        WHERE tt.track_id = t.id AND tt.tag_id != ?2 AND g.parent_id = ?3
                              AND g.deleted_at IS NULL)
         FROM track t WHERE t.id = ?1 AND t.deleted_at IS NULL",
    )?;
    let mut changing = Vec::new();
    for track_id in track_ids {
        let state = statement
            .query_row(params![track_id, tag_id, parent_id], |r| {
                Ok((
                    r.get::<_, bool>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            })
            .optional()?;
        let no_op = matches!(state, Some((true, true, other)) if !(exclusive && other));
        if !no_op {
            changing.push(track_id.clone());
        }
    }
    Ok(changing)
}

/// The tracks among `track_ids` that have the tag. Fails for an unknown tag.
pub(crate) fn tracks_with_tag(
    conn: &Connection,
    tag_id: &str,
    track_ids: &[String],
) -> Result<Vec<String>> {
    live_tag(conn, tag_id)?;
    let mut statement =
        conn.prepare("SELECT 1 FROM track_tag WHERE track_id = ?1 AND tag_id = ?2")?;
    let mut tagged = Vec::new();
    for track_id in track_ids {
        if statement.exists(params![track_id, tag_id])? {
            tagged.push(track_id.clone());
        }
    }
    Ok(tagged)
}

// ---- Reads --------------------------------------------------------------------

impl Library {
    /// The live tags, flat, in creation order; the tree is built from `parent_id`. A
    /// tag's `track_count` is the number of library tracks with it or any tag below it.
    pub fn tags(&self) -> Result<Vec<Tag>> {
        let counts: HashMap<String, u64> = query_all(
            self.conn(),
            "WITH RECURSIVE sub(root, id) AS (
                SELECT id, id FROM tag WHERE deleted_at IS NULL
                UNION ALL
                SELECT sub.root, c.id FROM tag c JOIN sub ON c.parent_id = sub.id
                WHERE c.deleted_at IS NULL)
             SELECT sub.root, count(DISTINCT tt.track_id) FROM sub
             JOIN track_tag tt ON tt.tag_id = sub.id
             JOIN track t ON t.id = tt.track_id AND t.deleted_at IS NULL AND +t.in_library = 1
             GROUP BY sub.root",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        query_all(
            self.conn(),
            "SELECT id, parent_id, name, color, children_exclusive, hotkey FROM tag
             WHERE deleted_at IS NULL ORDER BY sort, name, id",
            [],
            |r| {
                let id: String = r.get(0)?;
                Ok(Tag {
                    track_count: counts.get(&id).copied().unwrap_or(0),
                    id,
                    parent_id: r.get(1)?,
                    name: r.get(2)?,
                    color: r.get(3)?,
                    children_exclusive: r.get(4)?,
                    hotkey: r.get(5)?,
                })
            },
        )
    }
}

/// The lowest of `"1"`..`"9"` no live child of `parent_id` has. `None` for the top level
/// (digits only act on the active parent's children) or when all nine are taken.
pub(crate) fn free_tag_hotkey(
    conn: &Connection,
    parent_id: Option<&str>,
) -> Result<Option<String>> {
    if parent_id.is_none() {
        return Ok(None);
    }
    let used: Vec<String> = live_children(conn, parent_id)?
        .into_iter()
        .filter_map(|(_, _, key)| key)
        .collect();
    Ok((1..=9).map(|d| d.to_string()).find(|d| !used.contains(d)))
}
