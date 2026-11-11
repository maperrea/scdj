//! Opening the SQLite database and keeping its schema up to date.
//!
//! Migrations are plain SQL files applied in order; `PRAGMA user_version` records how
//! many have run. Each runs in its own transaction, so a failed migration changes nothing.

use std::path::Path;

use rusqlite::Connection;
use tracing::info;

use crate::backup::BackupReason;
use crate::error::{Error, Result};

/// All migrations, in order. Never edit one that has been released; add a new one.
const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_initial", include_str!("migrations/0001_initial.sql")),
    ("0002_import", include_str!("migrations/0002_import.sql")),
    ("0003_inbox", include_str!("migrations/0003_inbox.sql")),
    ("0004_feed", include_str!("migrations/0004_feed.sql")),
    (
        "0005_tag_tree",
        include_str!("migrations/0005_tag_tree.sql"),
    ),
    (
        "0006_track_search",
        include_str!("migrations/0006_track_search.sql"),
    ),
    (
        "0007_track_file",
        include_str!("migrations/0007_track_file.sql"),
    ),
];

/// The schema version this code expects.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Opens (or creates) the database at `path` and migrates it.
pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| Error::Invalid(format!("cannot create {}: {e}", dir.display())))?;
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    backup_before_migration(&conn, path)?;
    prepare(conn)
}

/// Copies a library that is about to be upgraded (an existing file with an older
/// schema), so a migration never runs without a way back. A new database gets none.
fn backup_before_migration(conn: &Connection, path: &Path) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > 0 && current < SCHEMA_VERSION {
        let backup =
            crate::backup::create_backup(path, BackupReason::PreMigration { from: current })
                .map_err(|e| Error::BackupBeforeMigration(e.to_string()))?;
        info!(
            backup = %backup.path.display(),
            from = current,
            to = SCHEMA_VERSION,
            "backed up the library before upgrading its database"
        );
    }
    Ok(())
}

/// An in-memory database (for tests and tools).
pub fn open_in_memory() -> Result<Connection> {
    prepare(Connection::open_in_memory()?)
}

fn prepare(mut conn: Connection) -> Result<Connection> {
    // WAL: readers don't block the writer, and changes survive crashes.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Applies the migrations that haven't run yet.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(Error::SchemaTooNew {
            found: current,
            known: SCHEMA_VERSION,
        });
    }
    migrate_to(conn, MIGRATIONS.len())
}

/// Applies the migrations that haven't run yet, up to the first `target`.
pub(crate) fn migrate_to(conn: &mut Connection, target: usize) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (index, (name, sql)) in MIGRATIONS
        .iter()
        .enumerate()
        .take(target)
        .skip(current as usize)
    {
        let version = index as i64 + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        info!(migration = name, version, "applied database migration");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_the_schema_once() {
        let mut conn = open_in_memory().unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        // Running again changes nothing and doesn't fail.
        migrate(&mut conn).unwrap();
        let tables: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
                 AND name NOT LIKE 'track_fts%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            tables, 13,
            "all §3.1 tables exist (besides the search index)"
        );
    }

    #[test]
    fn refuses_a_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let conn = open(&path).unwrap();
            conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .unwrap();
        }
        assert!(matches!(open(&path), Err(Error::SchemaTooNew { .. })));
    }

    #[test]
    fn foreign_keys_are_enforced() {
        let conn = open_in_memory().unwrap();
        let result = conn.execute(
            "INSERT INTO sc_like (track_id, liked_at) VALUES ('missing', NULL)",
            [],
        );
        assert!(result.is_err());
    }

    #[test]
    fn migration_7_adds_track_files_and_keeps_tracks() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate_to(&mut conn, 6).unwrap();
        conn.execute(
            "INSERT INTO track (id, sc_track_id, created_at, updated_at) VALUES ('k1', 1, 1, 1)",
            [],
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO track_file (track_id, path, format, size, content_hash, source, added_at)
             VALUES ('k1', '/a.mp3', 'mp3', 5, 'h', 'soundcloud-stream', 2)",
            [],
        )
        .unwrap();
        // One file per track, and only for tracks that exist.
        assert!(
            conn.execute(
                "INSERT INTO track_file (track_id, path, format, size, content_hash, source, added_at)
                 VALUES ('k1', '/b.mp3', 'mp3', 5, 'h', 's', 3)",
                [],
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO track_file (track_id, path, format, size, content_hash, source, added_at)
                 VALUES ('nope', '/c.mp3', 'mp3', 5, 'h', 's', 3)",
                [],
            )
            .is_err()
        );
    }

    #[test]
    fn migration_5_turns_categories_into_top_level_tags() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate_to(&mut conn, 4).unwrap();
        conn.execute_batch(
            "INSERT INTO tag_category (id, name, color, is_exclusive, sort, created_at, deleted_at)
               VALUES ('c1', 'Set position', '#112233', 1, 'a', 10, NULL),
                      ('c2', 'Mood', NULL, 0, 'b', 20, NULL),
                      ('c3', 'Old', '#ffffff', 0, 'c', 30, 99);
             INSERT INTO tag (id, category_id, name, color, hotkey, sort, created_at, deleted_at)
               VALUES ('t1', 'c1', 'Opener', '#aa0000', '1', 'x1', 11, NULL),
                      ('t2', 'c1', 'Closer', NULL, '2', 'x2', 12, NULL),
                      ('t3', 'c2', 'Dark', '#000001', NULL, 'x3', 21, NULL),
                      ('t4', 'c3', 'Gone', NULL, '1', 'x4', 31, 99);
             INSERT INTO track (id, sc_track_id, created_at, updated_at)
               VALUES ('k1', 1, 1, 1), ('k2', 2, 1, 1);
             INSERT INTO track_tag (track_id, tag_id, created_at)
               VALUES ('k1', 't1', 5), ('k1', 't3', 6), ('k2', 't2', 7);",
        )
        .unwrap();

        migrate(&mut conn).unwrap();

        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let category_table: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'tag_category'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(category_table, 0);

        type Row = (
            String,
            Option<String>,
            String,
            Option<String>,
            i64,
            Option<String>,
            String,
            i64,
            Option<i64>,
        );
        let rows: Vec<Row> = conn
            .prepare(
                "SELECT id, parent_id, name, color, children_exclusive, hotkey, sort,
                        created_at, deleted_at FROM tag ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let s = |v: &str| Some(v.to_string());
        let row = |id: &str, parent, name: &str, color, excl, hotkey, sort: &str, at, del| -> Row {
            (
                id.to_string(),
                parent,
                name.to_string(),
                color,
                excl,
                hotkey,
                sort.to_string(),
                at,
                del,
            )
        };
        assert_eq!(
            rows,
            vec![
                row(
                    "c1",
                    None,
                    "Set position",
                    s("#112233"),
                    1,
                    None,
                    "a",
                    10,
                    None
                ),
                row("c2", None, "Mood", None, 0, None, "b", 20, None),
                row("c3", None, "Old", s("#ffffff"), 0, None, "c", 30, Some(99)),
                row(
                    "t1",
                    s("c1"),
                    "Opener",
                    s("#aa0000"),
                    0,
                    s("1"),
                    "x1",
                    11,
                    None
                ),
                row("t2", s("c1"), "Closer", None, 0, s("2"), "x2", 12, None),
                row("t3", s("c2"), "Dark", s("#000001"), 0, None, "x3", 21, None),
                row("t4", s("c3"), "Gone", None, 0, s("1"), "x4", 31, Some(99)),
            ]
        );

        let uses: i64 = conn
            .query_row("SELECT count(*) FROM track_tag", [], |r| r.get(0))
            .unwrap();
        assert_eq!(uses, 3);
        let violations: i64 = conn
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(violations, 0);
        // The foreign keys were rewritten to point at the renamed table.
        let schema: String = conn
            .query_row(
                "SELECT group_concat(sql, ' ') FROM sqlite_master WHERE name IN ('tag', 'track_tag')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!schema.contains("tag_new"), "{schema}");
        // The foreign keys still bite after the rebuild.
        assert!(
            conn.execute(
                "INSERT INTO track_tag (track_id, tag_id, created_at) VALUES ('k1', 'nope', 1)",
                []
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO tag (id, parent_id, name, sort, created_at) VALUES ('z', 'nope', 'Z', 'z', 1)",
                []
            )
            .is_err()
        );
    }

    #[test]
    fn migration_6_indexes_existing_tracks() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate_to(&mut conn, 5).unwrap();
        conn.execute_batch(
            "INSERT INTO tag (id, parent_id, name, sort, created_at, deleted_at)
               VALUES ('t1', NULL, 'Dark', 'a', 1, NULL), ('t2', NULL, 'Gone', 'b', 1, 5);
             INSERT INTO track (id, sc_track_id, created_at, updated_at, sc_title, sc_artist,
                                sc_user_name, remixer, sc_genre, sc_label_name, comment)
               VALUES ('k1', 1, 1, 1, 'Strobe', 'deadmau5', 'uploader', NULL, 'House', 'mau5trap', 'big one'),
                      ('k2', 2, 1, 1, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
             UPDATE track SET title_override = 'Strobe (Edit)' WHERE id = 'k2';
             INSERT INTO track_tag (track_id, tag_id, created_at)
               VALUES ('k1', 't1', 5), ('k1', 't2', 6);",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let row: (String, String, String, String, String, String) = conn
            .query_row(
                "SELECT title, artist, genre, label, tags, comment FROM track_fts
                 WHERE rowid = (SELECT rowid FROM track WHERE id = 'k1')",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .unwrap();
        let s = |v: &str| v.to_string();
        assert_eq!(
            row,
            (
                s("Strobe"),
                s("deadmau5 uploader "),
                s("House"),
                s("mau5trap"),
                s("Dark"),
                s("big one")
            )
        );
        let total: i64 = conn
            .query_row("SELECT count(*) FROM track_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 2);
        let hits: i64 = conn
            .query_row(
                "SELECT count(*) FROM track_fts WHERE track_fts MATCH '\"edit\"*'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits, 1, "the backfill uses the override title");
    }
}
