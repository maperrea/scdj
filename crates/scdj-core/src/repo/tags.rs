//! User tags: categories, tags, and their use on tracks (PLAN.md P4.4).

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::{Error, Result};
use crate::model::{Tag, TagCategory};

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

/// Whether the live category exists; returns whether it is exclusive.
fn category_exclusive(conn: &Connection, id: &str) -> Result<bool> {
    conn.query_row(
        "SELECT is_exclusive FROM tag_category WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::Invalid(format!("unknown tag category {id}")))
}

/// A live tag's (category id, name).
fn live_tag(conn: &Connection, id: &str) -> Result<(String, String)> {
    conn.query_row(
        "SELECT category_id, name FROM tag WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| Error::Invalid(format!("unknown tag {id}")))
}

fn check_category_name_free(conn: &Connection, name: &str, except_id: &str) -> Result<()> {
    let lower = name.to_lowercase();
    let mut statement =
        conn.prepare("SELECT name FROM tag_category WHERE deleted_at IS NULL AND id != ?1")?;
    for other in statement.query_map([except_id], |r| r.get::<_, String>(0))? {
        if other?.to_lowercase() == lower {
            return Err(Error::Invalid(format!(
                "there is already a category named {name:?}"
            )));
        }
    }
    Ok(())
}

fn check_tag_name_free(
    conn: &Connection,
    category_id: &str,
    name: &str,
    except_id: &str,
) -> Result<()> {
    let lower = name.to_lowercase();
    let mut statement = conn.prepare(
        "SELECT name FROM tag WHERE category_id = ?1 AND deleted_at IS NULL AND id != ?2",
    )?;
    for other in statement.query_map([category_id, except_id], |r| r.get::<_, String>(0))? {
        if other?.to_lowercase() == lower {
            return Err(Error::Invalid(format!(
                "there is already a tag named {name:?} in this category"
            )));
        }
    }
    Ok(())
}

// ---- Categories ---------------------------------------------------------------

pub(crate) fn create_tag_category(
    tx: &Transaction,
    id: &str,
    name: &str,
    color: Option<&str>,
    is_exclusive: bool,
    now: i64,
) -> Result<Vec<String>> {
    let name = clean_name(name, "category")?;
    check_color(color)?;
    check_category_name_free(tx, &name, id)?;
    tx.execute(
        "INSERT INTO tag_category (id, name, color, is_exclusive, sort, created_at)
         VALUES (?1, ?2, ?3, ?4, ?1, ?5)",
        params![id, name, color, is_exclusive, now],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn rename_tag_category(tx: &Transaction, id: &str, name: &str) -> Result<Vec<String>> {
    let name = clean_name(name, "category")?;
    category_exclusive(tx, id)?;
    check_category_name_free(tx, &name, id)?;
    tx.execute(
        "UPDATE tag_category SET name = ?1 WHERE id = ?2",
        params![name, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn set_tag_category_color(
    tx: &Transaction,
    id: &str,
    color: Option<&str>,
) -> Result<Vec<String>> {
    check_color(color)?;
    category_exclusive(tx, id)?;
    tx.execute(
        "UPDATE tag_category SET color = ?1 WHERE id = ?2",
        params![color, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn set_tag_category_exclusive(
    tx: &Transaction,
    id: &str,
    is_exclusive: bool,
) -> Result<Vec<String>> {
    category_exclusive(tx, id)?;
    if is_exclusive {
        let conflicts: i64 = tx.query_row(
            "SELECT count(*) FROM (
                SELECT tt.track_id FROM track_tag tt
                JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
                WHERE g.category_id = ?1
                GROUP BY tt.track_id HAVING count(*) > 1)",
            [id],
            |r| r.get(0),
        )?;
        if conflicts > 0 {
            return Err(Error::Invalid(format!(
                "{conflicts} tracks have more than one tag in this category"
            )));
        }
    }
    tx.execute(
        "UPDATE tag_category SET is_exclusive = ?1 WHERE id = ?2",
        params![is_exclusive, id],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn delete_tag_category(tx: &Transaction, id: &str, now: i64) -> Result<Vec<String>> {
    category_exclusive(tx, id)?;
    tx.execute(
        "DELETE FROM track_tag WHERE tag_id IN (SELECT id FROM tag WHERE category_id = ?1)",
        [id],
    )?;
    tx.execute(
        "UPDATE tag SET deleted_at = ?1 WHERE category_id = ?2 AND deleted_at IS NULL",
        params![now, id],
    )?;
    tx.execute(
        "UPDATE tag_category SET deleted_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    Ok(vec![id.to_string()])
}

// ---- Tags ---------------------------------------------------------------------

/// Takes `hotkey` away from the other tags of the category.
fn free_hotkey(tx: &Transaction, category_id: &str, hotkey: &str, except_id: &str) -> Result<()> {
    tx.execute(
        "UPDATE tag SET hotkey = NULL
         WHERE category_id = ?1 AND hotkey = ?2 AND id != ?3 AND deleted_at IS NULL",
        params![category_id, hotkey, except_id],
    )?;
    Ok(())
}

pub(crate) fn create_tag(
    tx: &Transaction,
    id: &str,
    category_id: &str,
    name: &str,
    color: Option<&str>,
    hotkey: Option<&str>,
    now: i64,
) -> Result<Vec<String>> {
    let name = clean_name(name, "tag")?;
    check_color(color)?;
    check_hotkey(hotkey)?;
    category_exclusive(tx, category_id)?;
    check_tag_name_free(tx, category_id, &name, id)?;
    if let Some(hotkey) = hotkey {
        free_hotkey(tx, category_id, hotkey, id)?;
    }
    tx.execute(
        "INSERT INTO tag (id, category_id, name, color, hotkey, sort, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?1, ?6)",
        params![id, category_id, name, color, hotkey, now],
    )?;
    Ok(vec![id.to_string()])
}

pub(crate) fn rename_tag(tx: &Transaction, id: &str, name: &str) -> Result<Vec<String>> {
    let name = clean_name(name, "tag")?;
    let (category_id, _) = live_tag(tx, id)?;
    check_tag_name_free(tx, &category_id, &name, id)?;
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
    let (category_id, _) = live_tag(tx, id)?;
    if let Some(hotkey) = hotkey {
        free_hotkey(tx, &category_id, hotkey, id)?;
    }
    tx.execute(
        "UPDATE tag SET hotkey = ?1 WHERE id = ?2",
        params![hotkey, id],
    )?;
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
    let (source_category, _) = live_tag(tx, source_id)?;
    let (target_category, _) = live_tag(tx, target_id)?;
    if source_category != target_category && category_exclusive(tx, &target_category)? {
        return Err(Error::Invalid(
            "can't merge into a tag of an exclusive category from another category".into(),
        ));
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
    tx.execute(
        "UPDATE tag SET deleted_at = ?1 WHERE id = ?2",
        params![now, source_id],
    )?;
    Ok(vec![source_id.to_string(), target_id.to_string()])
}

pub(crate) fn delete_tag(tx: &Transaction, id: &str, now: i64) -> Result<Vec<String>> {
    live_tag(tx, id)?;
    tx.execute("DELETE FROM track_tag WHERE tag_id = ?1", [id])?;
    tx.execute(
        "UPDATE tag SET deleted_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    Ok(vec![id.to_string()])
}

// ---- Tagging tracks -----------------------------------------------------------

/// Tags tracks and puts them into the library. Returns the tracks that changed.
pub(crate) fn tag_tracks(
    tx: &Transaction,
    tag_id: &str,
    track_ids: &[String],
    now: i64,
) -> Result<Vec<String>> {
    let (category_id, _) = live_tag(tx, tag_id)?;
    let exclusive = category_exclusive(tx, &category_id)?;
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
        if exclusive {
            did += tx.execute(
                "DELETE FROM track_tag WHERE track_id = ?1 AND tag_id != ?2
                 AND tag_id IN (SELECT id FROM tag WHERE category_id = ?3)",
                params![track_id, tag_id, category_id],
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
/// the tag, or (exclusive category) with another tag of the category. Unknown tracks are
/// kept, so applying the command reports them. Fails for an unknown tag.
pub(crate) fn tracks_to_tag(
    conn: &Connection,
    tag_id: &str,
    track_ids: &[String],
) -> Result<Vec<String>> {
    let (category_id, _) = live_tag(conn, tag_id)?;
    let exclusive = category_exclusive(conn, &category_id)?;
    let mut statement = conn.prepare(
        "SELECT t.in_library,
                EXISTS (SELECT 1 FROM track_tag WHERE track_id = t.id AND tag_id = ?2),
                EXISTS (SELECT 1 FROM track_tag tt JOIN tag g ON g.id = tt.tag_id
                        WHERE tt.track_id = t.id AND tt.tag_id != ?2 AND g.category_id = ?3)
         FROM track t WHERE t.id = ?1 AND t.deleted_at IS NULL",
    )?;
    let mut changing = Vec::new();
    for track_id in track_ids {
        let state = statement
            .query_row(params![track_id, tag_id, category_id], |r| {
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

/// The live categories with their live tags, in display order.
pub(crate) fn list_tag_categories(conn: &Connection) -> Result<Vec<TagCategory>> {
    let mut categories: Vec<TagCategory> = conn
        .prepare(
            "SELECT id, name, color, is_exclusive,
                    (SELECT count(DISTINCT tt.track_id) FROM tag g
                     JOIN track_tag tt ON tt.tag_id = g.id
                     JOIN track t ON t.id = tt.track_id
                          AND t.deleted_at IS NULL AND +t.in_library = 1
                     WHERE g.category_id = tag_category.id AND g.deleted_at IS NULL)
             FROM tag_category
             WHERE deleted_at IS NULL ORDER BY sort, name, id",
        )?
        .query_map([], |r| {
            Ok(TagCategory {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                is_exclusive: r.get(3)?,
                tags: Vec::new(),
                track_count: r.get::<_, i64>(4)? as u64,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let tags = conn
        .prepare(
            "SELECT g.id, g.category_id, g.name, g.color, g.hotkey,
                    (SELECT count(*) FROM track_tag tt
                     JOIN track t ON t.id = tt.track_id AND t.deleted_at IS NULL
                     WHERE tt.tag_id = g.id)
             FROM tag g WHERE g.deleted_at IS NULL ORDER BY g.sort, g.name, g.id",
        )?
        .query_map([], |r| {
            Ok(Tag {
                id: r.get(0)?,
                category_id: r.get(1)?,
                name: r.get(2)?,
                color: r.get(3)?,
                hotkey: r.get(4)?,
                track_count: r.get::<_, i64>(5)? as u64,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for tag in tags {
        if let Some(category) = categories.iter_mut().find(|c| c.id == tag.category_id) {
            category.tags.push(tag);
        }
    }
    Ok(categories)
}

/// The lowest of `"1"`..`"9"` no live tag of the category has.
pub(crate) fn free_tag_hotkey(conn: &Connection, category_id: &str) -> Result<Option<String>> {
    let used: Vec<String> = conn
        .prepare(
            "SELECT hotkey FROM tag
             WHERE category_id = ?1 AND deleted_at IS NULL AND hotkey IS NOT NULL",
        )?
        .query_map([category_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((1..=9).map(|d| d.to_string()).find(|d| !used.contains(d)))
}

/// The live tag ids of each of the given tracks (internal ids), in display order. Tracks
/// without tags are left out.
pub(crate) fn tag_ids_for(
    conn: &Connection,
    track_ids: &[String],
) -> Result<std::collections::HashMap<String, Vec<String>>> {
    let mut out: std::collections::HashMap<String, Vec<String>> = Default::default();
    let mut stmt = conn.prepare(
        "SELECT g.id FROM track_tag tt
         JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
         JOIN tag_category c ON c.id = g.category_id
         WHERE tt.track_id = ?1
         ORDER BY c.sort, c.name, g.sort, g.name",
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
