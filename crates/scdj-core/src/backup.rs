//! Automatic backups of the library file (PLAN.md P4.8).
//!
//! A backup is a consistent copy made with `VACUUM INTO` on its own read connection, so
//! it never waits for the app's library connection. Files live in a `backups` folder next
//! to the library, named `<library stem>-<UTC YYYYMMDD-HHMMSS>-<reason>.db`. Only files
//! with that shape and the library's stem belong to it.
//!
//! The desktop app makes one at startup and then daily ([`needs_daily_backup`]) and keeps
//! the newest [`KEEP_BACKUPS`] of those ([`prune_backups`]); [`crate::db::open`] makes one
//! before every schema upgrade, and those are never removed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::{Error, Result};
use crate::hlc::wall_clock_ms;

/// How many startup and daily backups are kept.
pub const KEEP_BACKUPS: usize = 14;

/// A new daily backup is due when the newest startup or daily one is older than this.
const DAILY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupReason {
    Startup,
    Daily,
    /// Before upgrading the database from schema version `from`.
    PreMigration {
        from: i64,
    },
}

impl BackupReason {
    fn label(self) -> String {
        match self {
            BackupReason::Startup => "startup".into(),
            BackupReason::Daily => "daily".into(),
            BackupReason::PreMigration { from } => format!("pre-migration-v{from}"),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "startup" => Some(BackupReason::Startup),
            "daily" => Some(BackupReason::Daily),
            _ => text
                .strip_prefix("pre-migration-v")
                .and_then(|v| v.parse().ok())
                .map(|from| BackupReason::PreMigration { from }),
        }
    }

    /// Whether [`prune_backups`] may remove backups of this kind.
    fn prunable(self) -> bool {
        !matches!(self, BackupReason::PreMigration { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    pub path: PathBuf,
    /// When it was made (unix ms, from the file name).
    pub created_at: i64,
    pub reason: BackupReason,
    pub size_bytes: u64,
    /// 1, or the number after a dash when several were made in the same second.
    seq: u32,
}

/// Where the backups of the library at `library_path` go.
pub fn backup_dir(library_path: &Path) -> PathBuf {
    library_path
        .parent()
        .unwrap_or(Path::new(""))
        .join("backups")
}

fn stem(library_path: &Path) -> String {
    library_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "library".into())
}

/// Backs up the library now.
pub fn create_backup(library_path: &Path, reason: BackupReason) -> Result<BackupInfo> {
    create_backup_at(library_path, reason, wall_clock_ms() as i64)
}

/// Like [`create_backup`] with the time given (unix ms), for tests.
pub fn create_backup_at(
    library_path: &Path,
    reason: BackupReason,
    now_ms: i64,
) -> Result<BackupInfo> {
    let fail = |what: &str, e: &dyn std::fmt::Display| Error::Backup(format!("{what}: {e}"));
    let dir = backup_dir(library_path);
    std::fs::create_dir_all(&dir)
        .map_err(|e| fail(&format!("cannot create {}", dir.display()), &e))?;
    let base = format!(
        "{}-{}-{}",
        stem(library_path),
        format_utc(now_ms),
        reason.label()
    );
    let mut seq = 1u32;
    let (path, tmp) = loop {
        let name = if seq == 1 {
            format!("{base}.db")
        } else {
            format!("{base}-{seq}.db")
        };
        let path = dir.join(&name);
        let tmp = dir.join(format!("{name}.tmp"));
        if !path.exists() && !tmp.exists() {
            break (path, tmp);
        }
        seq += 1;
    };

    let result = (|| -> Result<()> {
        let source = Connection::open_with_flags(
            library_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        source.busy_timeout(Duration::from_secs(10))?;
        source.execute("VACUUM INTO ?1", [tmp.to_string_lossy().as_ref()])?;
        // Flushed to disk before the rename, so a crash never leaves a named but empty file.
        std::fs::File::open(&tmp)
            .and_then(|f| f.sync_all())
            .map_err(|e| fail("cannot flush the backup to disk", &e))?;
        std::fs::rename(&tmp, &path).map_err(|e| fail("cannot move the backup in place", &e))?;
        sync_dir(&dir);
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(match e {
            Error::Backup(_) => e,
            other => fail(
                &format!("cannot back up {}", library_path.display()),
                &other,
            ),
        });
    }
    let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(BackupInfo {
        path,
        created_at: now_ms,
        reason,
        size_bytes,
        seq,
    })
}

/// Flushes a directory's entries (a rename) to disk. Best effort: not every platform can
/// open a directory.
pub(crate) fn sync_dir(dir: &Path) {
    if let Ok(handle) = std::fs::File::open(dir) {
        let _ = handle.sync_all();
    }
}

/// The library's backups, newest first. Empty when there is no backup folder yet.
pub fn list_backups(library_path: &Path) -> Result<Vec<BackupInfo>> {
    let dir = backup_dir(library_path);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(Error::Backup(format!("cannot read {}: {e}", dir.display())));
        }
    };
    let prefix = format!("{}-", stem(library_path));
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name
            .strip_prefix(&prefix)
            .and_then(|r| r.strip_suffix(".db"))
        else {
            continue;
        };
        let Some((created_at, label)) = parse_stamp(rest) else {
            continue;
        };
        // `startup`, `daily` or `pre-migration-v5`, optionally followed by `-2`, `-3`, ...
        let (reason, seq) = match BackupReason::parse(label) {
            Some(reason) => (reason, 1),
            None => match label.rsplit_once('-') {
                Some((head, n)) => match (BackupReason::parse(head), n.parse::<u32>()) {
                    (Some(reason), Ok(seq)) if seq >= 2 => (reason, seq),
                    _ => continue,
                },
                None => continue,
            },
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        found.push(BackupInfo {
            path: entry.path(),
            created_at,
            reason,
            size_bytes,
            seq,
        });
    }
    found.sort_by_key(|b| std::cmp::Reverse((b.created_at, b.seq)));
    Ok(found)
}

/// Removes the startup and daily backups beyond the newest `keep`; pre-migration ones
/// stay. Returns how many were removed.
pub fn prune_backups(library_path: &Path, keep: usize) -> Result<usize> {
    let mut removed = 0;
    for old in list_backups(library_path)?
        .into_iter()
        .filter(|b| b.reason.prunable())
        .skip(keep)
    {
        std::fs::remove_file(&old.path)
            .map_err(|e| Error::Backup(format!("cannot remove {}: {e}", old.path.display())))?;
        removed += 1;
    }
    Ok(removed)
}

/// Whether a daily backup is due: the newest startup or daily one is more than 24 hours
/// old, or there is none.
pub fn needs_daily_backup(library_path: &Path, now_ms: i64) -> Result<bool> {
    let newest = list_backups(library_path)?
        .into_iter()
        .find(|b| b.reason.prunable());
    Ok(newest.is_none_or(|b| now_ms - b.created_at > DAILY_MS))
}

// ---- UTC timestamps in file names ---------------------------------------------

/// `YYYYMMDD-HHMMSS` in UTC.
fn format_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Splits `YYYYMMDD-HHMMSS-rest` into the time (unix ms) and `rest`.
fn parse_stamp(text: &str) -> Option<(i64, &str)> {
    let b = text.as_bytes();
    if b.len() < 17 || b[8] != b'-' || b[15] != b'-' {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        let part = text.get(from..to)?;
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (y, m, d) = (num(0, 4)?, num(4, 6)?, num(6, 8)?);
    let (h, mi, s) = (num(9, 11)?, num(11, 13)?, num(13, 15)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let secs = days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + s;
    Some((secs * 1000, text.get(16..)?))
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian; Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Library, ScTrackData, db};

    const T0: i64 = 1_794_000_000_000; // 2026-11-06 21:20:00 UTC

    fn library_file(dir: &Path) -> PathBuf {
        let path = dir.join("library.db");
        let mut lib = Library::open(&path).unwrap();
        lib.execute(Command::UpsertScTracks {
            tracks: vec![ScTrackData {
                sc_track_id: 5,
                available: true,
                title: Some("kept".into()),
                ..ScTrackData::default()
            }],
        })
        .unwrap();
        path
    }

    #[test]
    fn timestamps_round_trip() {
        assert_eq!(format_utc(0), "19700101-000000");
        assert_eq!(format_utc(T0), "20261106-212000");
        let (ms, rest) = parse_stamp("20261106-212000-startup").unwrap();
        assert_eq!((ms, rest), (T0, "startup"));
        assert!(parse_stamp("2026110x-032000-startup").is_none());
    }

    #[test]
    fn backups_are_valid_copies_and_listed_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = library_file(dir.path());
        let a = create_backup_at(&path, BackupReason::Startup, T0).unwrap();
        let b = create_backup_at(&path, BackupReason::Daily, T0 + 5_000).unwrap();
        assert!(
            a.path
                .ends_with("backups/library-20261106-212000-startup.db")
        );

        let listed = list_backups(&path).unwrap();
        assert_eq!(
            listed.iter().map(|i| i.path.clone()).collect::<Vec<_>>(),
            vec![b.path.clone(), a.path.clone()]
        );
        assert_eq!(listed[0].reason, BackupReason::Daily);
        assert_eq!(listed[1].created_at, T0);
        assert!(listed[0].size_bytes > 0);
        // No temp files left behind.
        let files = std::fs::read_dir(backup_dir(&path)).unwrap().count();
        assert_eq!(files, 2);

        let copy = Library::open(&a.path).unwrap();
        let count = copy
            .track_count(None, Default::default(), &Default::default())
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn same_second_backups_do_not_overwrite_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = library_file(dir.path());
        let a = create_backup_at(&path, BackupReason::Startup, T0).unwrap();
        let b = create_backup_at(&path, BackupReason::Startup, T0).unwrap();
        assert_ne!(a.path, b.path);
        let listed = list_backups(&path).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].path, b.path);
    }

    #[test]
    fn prune_keeps_the_newest_and_all_pre_migration_backups() {
        let dir = tempfile::tempdir().unwrap();
        let path = library_file(dir.path());
        let old_upgrade = create_backup_at(
            &path,
            BackupReason::PreMigration { from: 3 },
            T0 - 1_000_000,
        )
        .unwrap();
        for i in 0..5 {
            let reason = if i % 2 == 0 {
                BackupReason::Startup
            } else {
                BackupReason::Daily
            };
            create_backup_at(&path, reason, T0 + i * 1_000_000).unwrap();
        }
        assert_eq!(prune_backups(&path, 3).unwrap(), 2);
        let listed = list_backups(&path).unwrap();
        assert_eq!(listed.len(), 4);
        let times: Vec<i64> = listed
            .iter()
            .filter(|b| b.reason.prunable())
            .map(|b| b.created_at)
            .collect();
        assert_eq!(times, vec![T0 + 4_000_000, T0 + 3_000_000, T0 + 2_000_000]);
        assert!(old_upgrade.path.exists());
        assert_eq!(prune_backups(&path, 3).unwrap(), 0);
    }

    #[test]
    fn a_daily_backup_is_due_after_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let path = library_file(dir.path());
        assert!(needs_daily_backup(&path, T0).unwrap());
        create_backup_at(&path, BackupReason::Startup, T0).unwrap();
        assert!(!needs_daily_backup(&path, T0 + DAILY_MS - 1).unwrap());
        assert!(needs_daily_backup(&path, T0 + DAILY_MS + 1).unwrap());
        // A pre-migration backup doesn't count.
        let other = tempfile::tempdir().unwrap();
        let path = library_file(other.path());
        create_backup_at(&path, BackupReason::PreMigration { from: 1 }, T0).unwrap();
        assert!(needs_daily_backup(&path, T0).unwrap());
    }

    #[test]
    fn other_libraries_and_stray_files_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = library_file(dir.path());
        create_backup_at(&path, BackupReason::Startup, T0).unwrap();
        let folder = backup_dir(&path);
        std::fs::write(folder.join("library-notes.db"), b"x").unwrap();
        std::fs::write(folder.join("other-20261106-212000-startup.db"), b"x").unwrap();
        std::fs::write(folder.join("library-20261106-212000-startup.db.tmp"), b"x").unwrap();
        assert_eq!(list_backups(&path).unwrap().len(), 1);
    }

    #[test]
    fn upgrading_an_old_database_backs_it_up_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            conn.pragma_update(None, "foreign_keys", true).unwrap();
            db::migrate_to(&mut conn, 5).unwrap();
        }
        let lib = Library::open(&path).unwrap();
        drop(lib);
        let listed = list_backups(&path).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].reason, BackupReason::PreMigration { from: 5 });
        // The copy is still the old schema.
        let copy = Connection::open(&listed[0].path).unwrap();
        let version: i64 = copy
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 5);

        // Opening again (nothing to upgrade) makes no further backup; and a new library none.
        drop(Library::open(&path).unwrap());
        assert_eq!(list_backups(&path).unwrap().len(), 1);
        let fresh = dir.path().join("fresh.db");
        drop(Library::open(&fresh).unwrap());
        assert!(list_backups(&fresh).unwrap().is_empty());
    }
}
