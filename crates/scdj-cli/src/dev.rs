//! `scdj dev …`: developer tools.

use std::path::Path;
use std::time::Instant;

use anyhow::{Result, bail};
use scdj_core::dev::fake_sc_tracks;
use scdj_core::{Command, Library, TrackScope};

/// Fills a separate library file with made-up tracks (PLAN.md Phase 1: a library table
/// with 50k rows). Never the real library.
pub fn fake_library(path: &Path, count: usize) -> Result<()> {
    if let Some(real) = Library::default_path()
        && same_file(path, &real)
    {
        bail!(
            "{} is your real library; use another path for fake data",
            path.display()
        );
    }
    let mut library = Library::open(path)?;
    let before = library.track_count(None, TrackScope::All, &Default::default())?;
    let started = Instant::now();
    // In batches, so each change-log entry stays a reasonable size.
    for (i, batch) in fake_sc_tracks(count, 1).chunks(5_000).enumerate() {
        library.execute(Command::UpsertScTracks {
            tracks: batch.to_vec(),
        })?;
        eprint!("\r  {} / {count}", (i * 5_000 + batch.len()).min(count));
    }
    eprintln!();
    let after = library.track_count(None, TrackScope::All, &Default::default())?;
    eprintln!(
        "{} now has {after} tracks ({} new) in {:.1} s. Open it in the app with:\n  SCDJ_LIBRARY={} target/release/scdj-desktop",
        path.display(),
        after - before,
        started.elapsed().as_secs_f64(),
        path.display()
    );
    Ok(())
}

/// Whether two paths lead to the same file, also through links or `..`.
fn same_file(a: &Path, b: &Path) -> bool {
    let resolved = |path: &Path| {
        path.canonicalize()
            .or_else(|_| std::path::absolute(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    resolved(a) == resolved(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn a_library_is_recognized_through_links_and_parent_folders() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("scdj");
        std::fs::create_dir(&folder).unwrap();
        let real = folder.join("library.db");
        std::fs::write(&real, "").unwrap();
        let link = dir.path().join("link.db");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(same_file(&link, &real));
        assert!(same_file(&folder.join("../scdj/library.db"), &real));
        assert!(!same_file(&dir.path().join("fake.db"), &real));
    }
}
