//! Automatic backups of the library file (PLAN.md P4.8).
//!
//! A backup is a consistent copy made with `VACUUM INTO` on its own read connection, so
//! it never waits for the app's library connection. Files live in a `backups` folder next
//! to the library, named `<library stem>-<UTC YYYYMMDD-HHMMSS>-<reason>.db`. Only files
//! with that shape and the library's stem belong to it.
//!
//! The desktop app makes one at startup and then daily ([`needs_daily_backup`]) and keeps
//! the newest [`KEEP_STARTUP_BACKUPS`] startup ones plus the newest of each of the last
//! [`KEEP_BACKUP_DAYS`] days with a backup ([`prune_backups`]); [`crate::db::open`] makes
//! one before every schema upgrade, and those are never removed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::{Error, Result};
use crate::hlc::wall_clock_ms;

/// How many of the newest startup backups are kept.
pub const KEEP_STARTUP_BACKUPS: usize = 5;

/// For how many UTC days (counting only days that have a startup or daily backup) the
/// newest startup or daily backup of the day is kept.
pub const KEEP_BACKUP_DAYS: usize = 14;

/// A new daily backup is due when the newest startup or daily one is older than this.
const DAILY_MS: i64 = 24 * 60 * 60 * 1000;

/// An unfinished backup this old was interrupted.
const STALE_PART: Duration = Duration::from_secs(24 * 60 * 60);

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

fn file_name(library_path: &Path, reason: BackupReason, now_ms: i64, seq: u32) -> String {
    let base = stem(library_path);
    let (time, reason) = (format_utc(now_ms), reason.label());
    match seq {
        1 => format!("{base}-{time}-{reason}.db"),
        _ => format!("{base}-{time}-{reason}-{seq}.db"),
    }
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
    let mut seq = 1u32;
    let (path, tmp) = loop {
        let name = file_name(library_path, reason, now_ms, seq);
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

/// Removes the startup and daily backups that are neither among the newest
/// [`KEEP_STARTUP_BACKUPS`] startup ones nor the newest of one of the latest
/// [`KEEP_BACKUP_DAYS`] UTC days that have a startup or daily backup; pre-migration ones
/// stay. Returns how many were removed.
///
/// Also cleans up what interrupted backups left behind.
pub fn prune_backups(library_path: &Path) -> Result<usize> {
    remove_stale_parts(library_path);
    let prunable: Vec<BackupInfo> = list_backups(library_path)?
        .into_iter()
        .filter(|b| b.reason.prunable())
        .collect();
    let mut keep = vec![false; prunable.len()];
    let mut startups = 0;
    let mut days = 0;
    let mut last_day = None;
    // Newest first, so the first backup seen on a day is that day's newest.
    for (i, b) in prunable.iter().enumerate() {
        if b.reason == BackupReason::Startup && startups < KEEP_STARTUP_BACKUPS {
            startups += 1;
            keep[i] = true;
        }
        let day = b.created_at.div_euclid(86_400_000);
        if last_day != Some(day) {
            last_day = Some(day);
            if days < KEEP_BACKUP_DAYS {
                days += 1;
                keep[i] = true;
            }
        }
    }
    let mut removed = 0;
    for (old, _) in prunable.iter().zip(&keep).filter(|(_, k)| !**k) {
        std::fs::remove_file(&old.path)
            .map_err(|e| Error::Backup(format!("cannot remove {}: {e}", old.path.display())))?;
        removed += 1;
    }
    Ok(removed)
}

/// Removes the library's unfinished backups (`.db.tmp`, e.g. the app was closed meanwhile)
/// that haven't been written to for a day; a younger one may still be in the making.
fn remove_stale_parts(library_path: &Path) {
    let prefix = format!("{}-", stem(library_path));
    let Ok(entries) = std::fs::read_dir(backup_dir(library_path)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".db.tmp"))
            .is_some_and(|rest| parse_stamp(rest).is_some());
        let age = entry.metadata().and_then(|m| m.modified());
        let stale = age.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > STALE_PART));
        if ours && stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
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
        let count = copy.track_count(&Default::default()).unwrap();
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

    const DAY: i64 = 86_400_000;

    /// An empty file named like a backup: pruning only looks at the names.
    fn fake_backup(library: &Path, reason: BackupReason, now_ms: i64) -> PathBuf {
        let dir = backup_dir(library);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(file_name(library, reason, now_ms, 1));
        std::fs::write(&path, b"").unwrap();
        path
    }

    fn times(path: &Path) -> Vec<i64> {
        list_backups(path)
            .unwrap()
            .iter()
            .filter(|b| b.reason.prunable())
            .map(|b| b.created_at)
            .collect()
    }

    #[test]
    fn prune_keeps_five_startups_of_one_day() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        for i in 0..20 {
            fake_backup(&path, BackupReason::Startup, T0 + i * 1_000);
        }
        assert_eq!(prune_backups(&path).unwrap(), 15);
        let expect: Vec<i64> = (15..20).rev().map(|i| T0 + i * 1_000).collect();
        assert_eq!(times(&path), expect);
        assert_eq!(prune_backups(&path).unwrap(), 0);
    }

    #[test]
    fn prune_keeps_the_newest_of_each_recent_day_and_the_newest_startups() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let day0 = T0.div_euclid(DAY) * DAY;
        // 20 days, three backups each (startup at 01:00, daily at 02:00, startup at 03:00).
        for d in 0..20 {
            let base = day0 + d * DAY;
            fake_backup(&path, BackupReason::Startup, base + 3_600_000);
            fake_backup(&path, BackupReason::Daily, base + 7_200_000);
            fake_backup(&path, BackupReason::Startup, base + 10_800_000);
        }
        // The 14 days' newest (03:00 startups) count once among the 5 newest startups
        // (days 19, 18 at 03:00 and 01:00, day 17 at 03:00); two 01:00 ones come on top.
        assert_eq!(prune_backups(&path).unwrap(), 60 - 16);
        let mut expect: Vec<i64> = (6..20).rev().map(|d| day0 + d * DAY + 10_800_000).collect();
        expect.push(day0 + 19 * DAY + 3_600_000);
        expect.push(day0 + 18 * DAY + 3_600_000);
        expect.sort_by_key(|t| std::cmp::Reverse(*t));
        assert_eq!(times(&path), expect);

        // Newest of the day is a daily one: the 5 newest startups come on top.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        for d in 0..20 {
            let base = day0 + d * DAY;
            fake_backup(&path, BackupReason::Startup, base + 3_600_000);
            fake_backup(&path, BackupReason::Daily, base + 7_200_000);
        }
        // Kept: 14 dailies, plus startups of the 5 newest days (days 15..19 at 01:00).
        assert_eq!(prune_backups(&path).unwrap(), 40 - 19);
        let kept = list_backups(&path).unwrap();
        assert_eq!(kept.len(), 19);
        assert_eq!(
            kept.iter()
                .filter(|b| b.reason == BackupReason::Startup)
                .count(),
            5
        );
        assert_eq!(
            kept.iter()
                .filter(|b| b.reason == BackupReason::Daily)
                .count(),
            14
        );
    }

    #[test]
    fn prune_counts_days_with_backups_not_calendar_days() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let day0 = T0.div_euclid(DAY) * DAY;
        // 10 days of daily backups, a month of nothing, then 10 more days.
        for d in (0..10).chain(40..50) {
            fake_backup(&path, BackupReason::Daily, day0 + d * DAY + 1_000);
        }
        assert_eq!(prune_backups(&path).unwrap(), 6);
        let expect: Vec<i64> = (0..10)
            .chain(40..50)
            .rev()
            .take(14)
            .map(|d| day0 + d * DAY + 1_000)
            .collect();
        assert_eq!(times(&path), expect);
    }

    #[test]
    fn prune_never_removes_pre_migration_backups() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let day0 = T0.div_euclid(DAY) * DAY;
        let mut upgrades = Vec::new();
        for d in 0..30 {
            let backup = fake_backup(
                &path,
                BackupReason::PreMigration { from: d },
                day0 + d * DAY,
            );
            upgrades.push(backup);
            fake_backup(&path, BackupReason::Daily, day0 + d * DAY + 1_000);
        }
        assert_eq!(prune_backups(&path).unwrap(), 16);
        assert!(upgrades.iter().all(|p| p.exists()));
    }

    #[test]
    fn prune_removes_interrupted_backups() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let part = |library: &str, age: Duration| {
            let name = fake_backup(&dir.path().join(library), BackupReason::Startup, T0);
            let part = name.with_extension("db.tmp");
            std::fs::rename(name, &part).unwrap();
            let file = std::fs::File::options().write(true).open(&part).unwrap();
            file.set_modified(std::time::SystemTime::now() - age)
                .unwrap();
            part
        };
        let old = STALE_PART + Duration::from_secs(60);
        let (ours, other) = (part("library.db", old), part("other.db", old));
        assert_eq!(prune_backups(&path).unwrap(), 0);
        assert!(!ours.exists());
        assert!(other.exists(), "another library's");

        let running = part("library.db", Duration::ZERO);
        prune_backups(&path).unwrap();
        assert!(running.exists(), "may still be written");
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
        for from in 1..db::SCHEMA_VERSION {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("library.db");
            {
                let mut conn = Connection::open(&path).unwrap();
                conn.pragma_update(None, "journal_mode", "WAL").unwrap();
                conn.pragma_update(None, "foreign_keys", true).unwrap();
                db::migrate_to(&mut conn, from, None).unwrap();
                conn.execute(
                    "INSERT INTO track (id, sc_track_id, created_at, updated_at)
                     VALUES ('k1', 1, 1, 1)",
                    [],
                )
                .unwrap();
            }
            drop(Library::open(&path).unwrap());
            let listed = list_backups(&path).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].reason, BackupReason::PreMigration { from });
            // The copy is still the old schema.
            let copy = Connection::open(&listed[0].path).unwrap();
            let version: i64 = copy
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap();
            assert_eq!(version, from);
            let upgraded = Connection::open(&path).unwrap();
            let kept: i64 = upgraded
                .query_row("SELECT count(*) FROM track WHERE id = 'k1'", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(kept, 1, "from schema {from}");

            // Opening again (nothing to upgrade) makes no further backup.
            drop(Library::open(&path).unwrap());
            assert_eq!(list_backups(&path).unwrap().len(), 1);
        }
        // A new library gets none.
        let dir = tempfile::tempdir().unwrap();
        let fresh = dir.path().join("fresh.db");
        drop(Library::open(&fresh).unwrap());
        assert!(list_backups(&fresh).unwrap().is_empty());
    }

    #[test]
    fn two_processes_can_upgrade_the_same_library_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        db::migrate_to(&mut conn, 5, None).unwrap();
        drop(conn);
        std::thread::scope(|scope| {
            let open = || Library::open(&path).map(drop);
            let others = [scope.spawn(open), scope.spawn(open)];
            for other in others {
                other.join().unwrap().unwrap();
            }
        });
        assert_eq!(list_backups(&path).unwrap().len(), 1);
    }
}
