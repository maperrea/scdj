//! What the tag tree and the crate tree have in common. `table` is `tag` or `crate`, which
//! is also what an item is called in messages.

use rusqlite::{Connection, OptionalExtension, params};

use super::query_all;
use crate::error::{Error, Result};

const MAX_NAME_CHARS: usize = 64;

/// Trims a name and checks it.
pub(crate) fn clean_name(table: &str, name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid(format!("the {table} name is empty")));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(Error::Invalid(format!(
            "the {table} name is longer than {MAX_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_string())
}

/// A live item's (parent id, name), if there is one.
pub(super) fn find_live_item(
    conn: &Connection,
    table: &str,
    id: &str,
) -> Result<Option<(Option<String>, String)>> {
    Ok(conn
        .query_row(
            &format!("SELECT parent_id, name FROM {table} WHERE id = ?1 AND deleted_at IS NULL"),
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// A live item's (parent id, name). Fails for an unknown one.
pub(crate) fn live_item(
    conn: &Connection,
    table: &str,
    id: &str,
) -> Result<(Option<String>, String)> {
    find_live_item(conn, table, id)?.ok_or_else(|| Error::Invalid(format!("unknown {table} {id}")))
}

/// `id` and the ids of its live descendants, in no particular order.
pub(super) fn subtree(conn: &Connection, table: &str, id: &str) -> Result<Vec<String>> {
    let sql = format!(
        "WITH RECURSIVE sub(id) AS (
             SELECT ?1
             UNION
             SELECT c.id FROM {table} c JOIN sub ON c.parent_id = sub.id
             WHERE c.deleted_at IS NULL)
         SELECT id FROM sub"
    );
    query_all(conn, &sql, [id], |r| r.get(0))
}

/// Fails when `parent_id` is the item `id` itself or something below it.
pub(super) fn check_not_inside(
    conn: &Connection,
    table: &str,
    id: &str,
    parent_id: &str,
) -> Result<()> {
    if subtree(conn, table, id)?.iter().any(|i| i == parent_id) {
        let (_, name) = live_item(conn, table, id)?;
        return Err(Error::Invalid(format!(
            "can't move {name:?} into itself or something inside it"
        )));
    }
    Ok(())
}

/// The id of the live item under `parent_id` (`None`: the top level) other than `except_id`
/// that has the name, ignoring case.
pub(crate) fn find_by_name(
    conn: &Connection,
    table: &str,
    parent_id: Option<&str>,
    name: &str,
    except_id: &str,
) -> Result<Option<String>> {
    let siblings: Vec<(String, String)> = query_all(
        conn,
        &format!(
            "SELECT id, name FROM {table} WHERE parent_id IS ?1 AND deleted_at IS NULL AND id != ?2"
        ),
        params![parent_id, except_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let lower = name.to_lowercase();
    let mut same = siblings
        .into_iter()
        .filter(|(_, s)| s.to_lowercase() == lower);
    Ok(same.next().map(|(id, _)| id))
}
