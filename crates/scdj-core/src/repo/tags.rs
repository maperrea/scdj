//! User tags: the tag tree and its use on tracks (PLAN.md P4.4, P4.4.1).

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::{Error, Result};
use crate::model::Tag;

const MAX_NAME_CHARS: usize = 64;

/// Trims a name and checks it.
pub(super) fn clean_name(name: &str, what: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid(format!("the {what} name is empty")));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(Error::Invalid(format!(
            "the {what} name is longer than {MAX_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_string())
}

fn check_color(color: Option<&str>) -> Result<()> {
    match color {
        Some(c)
            if !(c.len() == 7
                && c.starts_with('#')
                && c[1..].bytes().all(|b| b.is_ascii_hexdigit())) =>
        {
            Err(Error::Invalid(format!(
                "invalid colour {c:?} (expected #rrggbb)"
            )))
        }
        _ => Ok(()),
    }
}

fn check_hotkey(hotkey: Option<&str>) -> Result<()> {
    match hotkey {
        Some(k) if !matches!(k.as_bytes(), [b'1'..=b'9']) => Err(Error::Invalid(format!(
            "invalid tag hotkey {k:?} (expected 1 to 9)"
        ))),
        _ => Ok(()),
    }
}

/// A live tag's (parent id, name).
fn live_tag(conn: &Connection, id: &str) -> Result<(Option<String>, String)> {
    conn.query_row(
        "SELECT parent_id, name FROM tag WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| Error::Invalid(format!("unknown tag {id}")))
}

/// The parent of a live tag (the outer `None`: no such tag; the inner: top level).
pub(crate) fn live_parent_id(conn: &Connection, id: &str) -> Result<Option<Option<String>>> {
    Ok(conn
        .query_row(
            "SELECT parent_id FROM tag WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?)
}

/// `id` and the ids of its live descendants, in no particular order.
fn subtree(conn: &Connection, id: &str) -> Result<Vec<String>> {
    Ok(conn
        .prepare(
            "WITH RECURSIVE sub(id) AS (
                SELECT ?1
                UNION ALL
                SELECT t.id FROM tag t JOIN sub ON t.parent_id = sub.id
                WHERE t.deleted_at IS NULL)
             SELECT id FROM sub",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The live children of `parent_id` (`None`: the top level) as (id, name, hotkey).
fn live_children(
    conn: &Connection,
    parent_id: Option<&str>,
) -> Result<Vec<(String, String, Option<String>)>> {
    Ok(conn
        .prepare(
            "SELECT id, name, hotkey FROM tag
             WHERE parent_id IS ?1 AND deleted_at IS NULL ORDER BY sort, name, id",
        )?
        .query_map([parent_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Fails when a live sibling of the tag `except_id` under `parent_id` has the name
/// (case-insensitive).
fn check_tag_name_free(
    conn: &Connection,
    parent_id: Option<&str>,
    name: &str,
    except_id: &str,
) -> Result<()> {
    let lower = name.to_lowercase();
    for (id, other, _) in live_children(conn, parent_id)? {
        if id != except_id && other.to_lowercase() == lower {
            return Err(Error::Invalid(if parent_id.is_some() {
                format!("there is already a tag named {name:?} under the same tag")
            } else {
                format!("there is already a top-level tag named {name:?}")
            }));
        }
    }
    Ok(())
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
    let name = clean_name(name, "tag")?;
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
    let name = clean_name(name, "tag")?;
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
        if subtree(tx, id)?.iter().any(|t| t == parent_id) {
            return Err(Error::Invalid(format!(
                "can't move {name:?} into itself or something inside it"
            )));
        }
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
    if subtree(tx, source_id)?.iter().any(|t| t == target_id) {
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
        .filter(|(id, _, _)| id != source_id)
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
    for tag in subtree(tx, id)? {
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
        let exists = tx
            .query_row(
                "SELECT 1 FROM track WHERE id = ?1 AND deleted_at IS NULL",
                [track_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !exists {
            return Err(Error::Invalid(format!("unknown track {track_id}")));
        }
        let mut did = tx.execute(
            "UPDATE track SET in_library = 1, updated_at = ?1 WHERE id = ?2 AND in_library = 0",
            params![now, track_id],
        )?;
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

/// The live tags, flat, in creation order (`sort`, name, id). The tree is built from
/// `parent_id`. `track_count` is the number of distinct library tracks with the tag or
/// any live tag below it.
pub(crate) fn list_tags(conn: &Connection) -> Result<Vec<Tag>> {
    let counts: std::collections::HashMap<String, i64> = conn
        .prepare(
            "WITH RECURSIVE sub(root, id) AS (
                SELECT id, id FROM tag WHERE deleted_at IS NULL
                UNION ALL
                SELECT sub.root, c.id FROM tag c JOIN sub ON c.parent_id = sub.id
                WHERE c.deleted_at IS NULL)
             SELECT sub.root, count(DISTINCT tt.track_id) FROM sub
             JOIN track_tag tt ON tt.tag_id = sub.id
             JOIN track t ON t.id = tt.track_id AND t.deleted_at IS NULL AND +t.in_library = 1
             GROUP BY sub.root",
        )?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(conn
        .prepare(
            "SELECT id, parent_id, name, color, children_exclusive, hotkey FROM tag
             WHERE deleted_at IS NULL ORDER BY sort, name, id",
        )?
        .query_map([], |r| {
            Ok(Tag {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                color: r.get(3)?,
                children_exclusive: r.get(4)?,
                hotkey: r.get(5)?,
                track_count: 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|mut tag| {
            tag.track_count = counts.get(&tag.id).copied().unwrap_or(0) as u64;
            tag
        })
        .collect())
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

/// The live tag ids of each of the given tracks (internal ids), in creation order. Tracks
/// without tags are left out.
pub(crate) fn tag_ids_for(
    conn: &Connection,
    track_ids: &[String],
) -> Result<std::collections::HashMap<String, Vec<String>>> {
    let mut out: std::collections::HashMap<String, Vec<String>> = Default::default();
    let mut stmt = conn.prepare(
        "SELECT g.id FROM track_tag tt
         JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
         WHERE tt.track_id = ?1
         ORDER BY g.sort, g.name",
    )?;
    for track_id in track_ids {
        let ids = stmt
            .query_map([track_id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !ids.is_empty() {
            out.insert(track_id.clone(), ids);
        }
    }
    Ok(out)
}
