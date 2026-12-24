//! "Export to folder": copies a list's files into a folder, downloading missing ones first.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use scdj_acquire::file::{Copied, copy_into_folder, sanitize_filename};
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{
    BatchItem, BatchSummary, ItemError, ItemOk, JobHandle, JobKind, JobSpec, Priority, count,
    run_download_batch, summary_text,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::warn;

use super::downloads::{
    Context, attempt, download_dir, final_reason, library_label, logged_track, saved_file,
};
use super::{CmdResult, FlagGuard};
use crate::dto::ExportItem;
use crate::state::{AppState, lock};

/// Sets a flag when dropped: the copy running in a blocking thread stops when its item
/// is dropped (a cancelled export).
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Makes sure `dest` exists and can be written to, before anything is downloaded.
fn check_writable(dest: &Path) -> Result<(), String> {
    let probe = || -> std::io::Result<()> {
        std::fs::create_dir_all(dest)?;
        let file = dest.join(format!(".scdj-write-test-{}", std::process::id()));
        std::fs::write(&file, b"")?;
        std::fs::remove_file(&file)
    };
    probe().map_err(|e| format!("Can't write to {}: {e}", dest.display()))
}

/// "Copied 120 to /music/set · 15 downloaded first · 5 already there · 3 skipped ·
/// 2 failed" (zero parts left out, except the first). `downloaded_first` counts those of the
/// tracks copied or already there that were downloaded first.
fn outcome_text(summary: &BatchSummary, downloaded_first: u64, dest: &Path) -> String {
    summary_text(
        format!("Copied {} to {}", count(summary.saved), dest.display()),
        &[
            (downloaded_first, "downloaded first"),
            (summary.already_saved, "already there"),
            (summary.skipped, "skipped"),
            (summary.failed, "failed"),
        ],
    )
}

/// A path for comparing folders: resolved if it exists, else made absolute.
fn resolved(path: &Path) -> PathBuf {
    path.canonicalize()
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// The file name of an exported track: "Artist - Title" plus the source file's extension
/// (the source file's own name if the title is empty).
fn export_file_name(artist: Option<&str>, title: Option<&str>, src: &Path) -> String {
    let own_name = || {
        src.file_name()
            .map_or_else(|| "track".to_string(), |n| n.to_string_lossy().into_owned())
    };
    let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) else {
        return sanitize_filename(&own_name());
    };
    let stem = match artist.map(str::trim).filter(|a| !a.is_empty()) {
        Some(artist) => format!("{artist} - {title}"),
        None => title.to_string(),
    };
    let stem = sanitize_filename(&stem);
    match src.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem,
    }
}

/// A track's artist and title: from the library, else from the SoundCloud track listed.
fn artist_and_title(state: &AppState, track_id: u64) -> (Option<String>, Option<String>) {
    let internal = track_id_for_soundcloud(track_id);
    let stored = state.library().ok().and_then(|library| {
        let tracks = library
            .tracks_by_ids(std::slice::from_ref(&internal))
            .ok()?;
        let track = tracks.get(&internal)?;
        Some((track.sc_artist.clone(), track.sc_title.clone()))
    });
    stored
        .filter(|(_, title)| title.as_deref().is_some_and(|t| !t.is_empty()))
        .or_else(|| {
            lock(&state.tracks)
                .get(&track_id)
                .map(|t| (Some(t.artist.clone()), Some(t.title.clone())))
        })
        .unwrap_or((None, None))
}

/// Copies the files of the tracks, in order, into the folder `dest` as one job (`title`
/// names it, e.g. "Export · Likes") that runs in the background; returns its id once it
/// started. A track that has a file is copied as it is; any other is downloaded first,
/// into the download folder and linked in the library like in "Download all". Each
/// finished track is sent as an `export-item` event. Only one export runs at a time.
#[tauri::command]
pub async fn export_tracks(
    app: AppHandle,
    state: State<'_, AppState>,
    track_ids: Vec<u64>,
    dest: String,
    title: String,
) -> CmdResult<u64> {
    if track_ids.is_empty() {
        return Err("No tracks to export".into());
    }
    if dest.trim().is_empty() {
        return Err("Choose a folder to export to".into());
    }
    let dest = PathBuf::from(dest);
    let dir = download_dir(&state);
    if resolved(&dest) == resolved(&dir) {
        return Err("Choose a folder other than the download folder.".into());
    }
    {
        let dest = dest.clone();
        tauri::async_runtime::spawn_blocking(move || check_writable(&dest))
            .await
            .map_err(|e| format!("The folder check crashed ({e})"))??;
    }
    let running =
        FlagGuard::acquire(&state.export_running).ok_or("An export is already running")?;
    let spec = JobSpec::new(JobKind::Export, title);
    let (id, run) = state.jobs.prepare(spec, move |job| async move {
        let _running = running;
        let downloaded_first = AtomicU64::new(0);
        let (app, dir, dest, first) = (&app, &dir, &dest, &downloaded_first);
        let batch = run_download_batch(&job, &track_ids, |track_id, item| {
            export_item(app, &job, track_id, dir, dest, item, first)
        })
        .await;
        let text = |summary| outcome_text(summary, first.load(Ordering::Relaxed), dest);
        match batch {
            Ok(summary) => {
                job.outcome(text(&summary));
                Ok(())
            }
            Err(stopped) => Err(format!("{stopped} {}", text(&stopped.summary))),
        }
    });
    tauri::async_runtime::spawn(run);
    Ok(id)
}

/// One track of an export: copies its file (downloading it first if it has none), tells
/// the UI how it ended (a rate-limited try is repeated after the pause, so it says nothing).
async fn export_item(
    app: &AppHandle,
    job: &JobHandle,
    track_id: u64,
    download_dir: &Path,
    dest: &Path,
    item: BatchItem,
    downloaded_first: &AtomicU64,
) -> Result<ItemOk, ItemError> {
    let job_id = job.id();
    let state = app.state::<AppState>();
    let state: &AppState = &state;
    let emit = |downloaded, copied_to: Option<&Path>, error| {
        let _ = app.emit(
            "export-item",
            ExportItem {
                job_id,
                track_id,
                downloaded,
                copied_to: copied_to.map(|p| p.display().to_string()),
                error,
            },
        );
    };
    if let Some(label) = library_label(state, track_id) {
        item.label(&label);
    }

    // The file to copy: the one saved earlier, or what the download saves now.
    let mut downloaded = None;
    let src = match saved_file(state, track_id) {
        Some(file) => PathBuf::from(file.path),
        None => {
            match attempt(
                app,
                job,
                track_id,
                download_dir,
                Priority::Bulk,
                Context::Batch(item),
            )
            .await
            {
                Ok(saved) => {
                    let linked = saved_file(state, track_id);
                    let found = match linked {
                        Some(file) => PathBuf::from(file.path),
                        // Not linked in the library: the downloaded file is still there.
                        None => PathBuf::from(&saved.result.path),
                    };
                    if !saved.result.already_saved {
                        downloaded = Some(saved.result);
                    }
                    found
                }
                Err(e) => {
                    if let Some(reason) = final_reason(app, track_id, &e, "Export") {
                        emit(None, None, Some(reason));
                    }
                    return Err(e);
                }
            }
        }
    };

    let (artist, title) = artist_and_title(state, track_id);
    let name = export_file_name(artist.as_deref(), title.as_deref(), &src);
    let copy = {
        let cancel = Arc::new(AtomicBool::new(false));
        // Dropping this future (a cancelled export) stops the copy.
        let _stop = CancelOnDrop(cancel.clone());
        let (src, dest, name) = (src.clone(), dest.to_path_buf(), name);
        tauri::async_runtime::spawn_blocking(move || copy_into_folder(&src, &dest, &name, &cancel))
            .await
    };
    let copy = match copy {
        Ok(result) => result.map_err(|e| e.to_string()),
        Err(e) => Err(format!("the copy crashed ({e})")),
    };
    match copy {
        Ok(copied) => {
            let (path, outcome) = match &copied {
                Copied::New(path) => (path, ItemOk::Saved),
                Copied::AlreadyThere(path) => (path, ItemOk::AlreadySaved),
            };
            downloaded_first.fetch_add(downloaded.is_some().into(), Ordering::Relaxed);
            emit(downloaded, Some(path), None);
            Ok(outcome)
        }
        Err(reason) => {
            let reason = format!("Couldn't copy the file: {reason}");
            warn!(track = %logged_track(app, track_id), %reason, "copy failed in Export");
            emit(downloaded, None, Some(reason.clone()));
            Err(ItemError::Failed(reason))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_file_after_artist_and_title_with_the_source_extension() {
        let src = Path::new("/dl/12345.m4a");
        assert_eq!(
            export_file_name(Some("AC/DC"), Some("Live: Intro"), src),
            "AC_DC - Live_ Intro.m4a"
        );
        assert_eq!(export_file_name(None, Some("Solo"), src), "Solo.m4a");
        assert_eq!(export_file_name(Some(""), Some("Solo"), src), "Solo.m4a");
        assert_eq!(export_file_name(Some("A"), Some(" "), src), "12345.m4a");
        assert_eq!(
            export_file_name(Some("A"), Some("B"), Path::new("/dl/raw")),
            "A - B"
        );
    }

    #[test]
    fn a_folder_is_recognized_by_its_resolved_path() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(
            resolved(&here),
            resolved(&here.join("..").join(here.file_name().unwrap()))
        );
        assert_ne!(resolved(&here), resolved(&here.join("other-folder")));
    }
}
