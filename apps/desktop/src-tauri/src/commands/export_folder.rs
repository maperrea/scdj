//! "Export to folder": copies a list's files into a folder, downloading missing ones first.
//! Syncing saved exports (`saved_exports`) runs through the same job.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use scdj_acquire::file::{Copied, copy_into_existing_folder, sanitize_filename};
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{
    BatchItem, BatchSummary, ExportSource, ItemError, ItemOk, JobHandle, JobId, JobKind, JobSpec,
    NewSavedExport, Priority, count, run_download_batch, summary_text,
};
use scdj_platform::{Mounts, Volume, VolumeKind, wake};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::warn;

use super::downloads::{Context, attempt, download_dir, final_reason, library_label, saved_file};
use super::export_target::{Activity, NO_ANSWER, Target, check_writable, resolved, responding};
use super::{CmdResult, FlagGuard, err};
use crate::dto::{ExportItem, SaveExport};
use crate::state::{AppState, lock};

pub(super) const ALREADY_RUNNING: &str = "An export is already running";

/// Sets a flag when dropped: the copy running in a blocking thread stops when its item
/// is dropped (a cancelled export).
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// "Copied 120 to /music/set · 15 downloaded first · 5 already there · 3 skipped ·
/// 2 failed" (zero parts left out, except the first). `downloaded_first` counts those of the
/// tracks copied or already there that were downloaded first; `destination` is the folder,
/// or the device's name for a sync.
fn outcome_text(summary: &BatchSummary, downloaded_first: u64, destination: &str) -> String {
    summary_text(
        format!("Copied {} to {}", count(summary.saved), destination),
        &[
            (downloaded_first, "downloaded first"),
            (summary.already_saved, "already there"),
            (summary.skipped, "skipped"),
            (summary.failed, "failed"),
        ],
    )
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

/// What an export job copies where: each track once, with every folder it goes to.
#[derive(Debug, Default)]
pub(super) struct ExportRun {
    pub(super) targets: Vec<Arc<Target>>,
    /// The tracks in the order they were first seen.
    pub(super) track_ids: Vec<u64>,
    /// Indexes into `targets` by track.
    wanted: HashMap<u64, Vec<usize>>,
    /// Saved exports with nothing to copy and no folder to copy to.
    up_to_date: Vec<String>,
    /// Why saved exports were left out of the run, one message for each.
    pub(super) problems: Vec<String>,
    /// The saved exports with a track that failed.
    incomplete: Mutex<HashSet<String>>,
}

impl ExportRun {
    /// Adds a folder and the tracks to copy there.
    pub(super) fn add(&mut self, target: Target, track_ids: impl IntoIterator<Item = u64>) {
        let index = self.targets.len();
        self.targets.push(Arc::new(target));
        for track_id in track_ids {
            let targets = self.wanted.entry(track_id).or_default();
            if targets.is_empty() {
                self.track_ids.push(track_id);
            }
            if targets.last() != Some(&index) {
                targets.push(index);
            }
        }
    }

    /// Adds a saved export that has nothing to copy.
    pub(super) fn nothing_for(&mut self, export_id: String) {
        self.up_to_date.push(export_id);
    }

    pub(super) fn targets_of(&self, track_id: u64) -> impl Iterator<Item = &Arc<Target>> {
        let indexes = self.wanted.get(&track_id).into_iter().flatten();
        indexes.map(|&i| &self.targets[i])
    }

    /// A track failed for this folder, so its export isn't up to date after the run.
    fn note_failure(&self, target: &Target) {
        if let Some(id) = &target.export_id {
            lock(&self.incomplete).insert(id.clone());
        }
    }

    /// The saved exports none of whose tracks failed.
    pub(super) fn complete_exports(&self) -> Vec<&str> {
        let incomplete = lock(&self.incomplete);
        let ids = self.targets.iter().filter_map(|t| t.export_id.as_deref());
        ids.chain(self.up_to_date.iter().map(String::as_str))
            .filter(|id| !incomplete.contains(*id))
            .collect()
    }
}

/// Text that is stored in the library.
pub(super) fn path_text(path: &Path) -> CmdResult<String> {
    let text = path
        .to_str()
        .ok_or("The folder's path is not valid UTF-8")?;
    Ok(text.to_string())
}

/// What a picked folder is on, for [`responding`]. Just by its path: a share may not answer.
pub(super) fn device_at(picked: &Path) -> String {
    let volume = Mounts::read().volume_at(picked);
    match volume.kind {
        VolumeKind::Computer => picked.display().to_string(),
        _ => volume.name,
    }
}

/// The folder picked for an export, once it is checked, and the volume it is on. `read`
/// reads the mount table.
pub(super) fn picked_target(
    picked: &Path,
    download_dir: &Path,
    read: &dyn Fn() -> Mounts,
    activity: &Activity,
) -> CmdResult<(Target, Volume)> {
    // Before the mount table is read: this mounts an automounted share.
    wake(picked);
    let dest = resolved(picked);
    if dest == resolved(download_dir) {
        return Err("Choose a folder other than the download folder.".into());
    }
    check_writable(&dest, activity)?;
    let volume = read().volume_of(&dest);
    Ok((Target::new(dest, &volume, None)?, volume))
}

/// An export of a list into the folder `dest` on `volume`, to remember.
pub(super) fn export_to_save(
    source: ExportSource,
    name: String,
    dest: &Path,
    volume: &Volume,
) -> CmdResult<NewSavedExport> {
    let folder = volume.folder_of(dest);
    Ok(NewSavedExport {
        source,
        name,
        folder: path_text(&folder.unwrap_or_else(|| dest.to_path_buf()))?,
        mount_point: path_text(&volume.mount_point)?,
        mount_root: path_text(&volume.root)?,
        device_key: volume.key.clone(),
        device_name: volume.name.clone(),
        device_kind: volume.kind.into(),
    })
}

/// Copies the files of the tracks, in order, into the folder `dest` as one job (`title`
/// names it, e.g. "Export · Likes") that runs in the background; returns its id once it
/// started. With `save`, the export is remembered, to sync it later (see
/// [`super::saved_exports`]). A track that has a file is copied as it is; any other is
/// downloaded first, into the download folder and linked in the library like in "Download
/// all". Each finished track is sent as an `export-item` event. Only one export runs at a
/// time.
#[tauri::command]
pub async fn export_tracks(
    app: AppHandle,
    state: State<'_, AppState>,
    track_ids: Vec<u64>,
    dest: String,
    title: String,
    save: Option<SaveExport>,
) -> CmdResult<u64> {
    if track_ids.is_empty() {
        return Err("No tracks to export".into());
    }
    if dest.trim().is_empty() {
        return Err("Choose a folder to export to".into());
    }
    let picked = PathBuf::from(dest);
    let destination = picked.display().to_string();
    let device = device_at(&picked);
    let dir = download_dir(&state);
    let (mut target, volume) = responding(NO_ANSWER, device, move |activity| {
        picked_target(&picked, &dir, &Mounts::read, activity)
    })
    .await??;
    let running = FlagGuard::acquire(&state.export_running).ok_or(ALREADY_RUNNING)?;
    if let Some(SaveExport { source, name }) = save {
        let export = export_to_save(source, name, &target.dest, &volume)?;
        let saved = state.library()?.save_export(&export);
        target.export_id = Some(saved.map_err(|e| format!("Couldn't save the export: {e}"))?);
    }
    let mut run = ExportRun::default();
    run.add(target, track_ids);
    Ok(start_export(app, running, title, run, destination))
}

/// Starts the job of an export in the background; returns its id. `running` is held until
/// it ends, `destination` names where the files go in its outcome. The saved exports copied
/// to count as synced if it gets through the list without failures for them.
pub(super) fn start_export(
    app: AppHandle,
    running: FlagGuard,
    title: String,
    run: ExportRun,
    destination: String,
) -> JobId {
    let jobs = app.state::<AppState>().jobs.clone();
    let spec = JobSpec::new(JobKind::Export, title);
    let (id, work) = jobs.prepare(spec, move |job| async move {
        let _running = running;
        let dir = download_dir(&app.state::<AppState>());
        let downloaded_first = AtomicU64::new(0);
        let (app, dir, first) = (&app, &dir, &downloaded_first);
        let batch = run_download_batch(&job, &run.track_ids, |track_id, item| {
            export_item(app, &job, track_id, dir, &run, item, first)
        })
        .await;
        let text = |summary| outcome_text(summary, first.load(Ordering::Relaxed), &destination);
        match batch {
            Ok(summary) => {
                mark_synced(&app.state::<AppState>(), &run);
                job.outcome(text(&summary));
                Ok(())
            }
            Err(stopped) => Err(format!("{stopped} {}", text(&stopped.summary))),
        }
    });
    tauri::async_runtime::spawn(work);
    id
}

/// Notes that the saved exports of a finished run have everything their lists have now
/// (tracks there is no file for aside).
pub(super) fn mark_synced(state: &AppState, run: &ExportRun) {
    for id in run.complete_exports() {
        let marked = state
            .library()
            .and_then(|library| library.mark_export_synced(id).map_err(err));
        if let Err(error) = marked {
            warn!(%error, "could not note that an export is synced");
        }
    }
}

/// One track of an export: copies its file (downloading it first if it has none) into each
/// of its folders, tells the UI how it ended (a rate-limited try is repeated after the
/// pause, so it says nothing).
async fn export_item(
    app: &AppHandle,
    job: &JobHandle,
    track_id: u64,
    download_dir: &Path,
    run: &ExportRun,
    item: BatchItem,
    downloaded_first: &AtomicU64,
) -> Result<ItemOk, ItemError> {
    let job_id = job.id();
    let state = app.state::<AppState>();
    let state: &AppState = &state;
    let emit = |downloaded, copied_to: Option<PathBuf>, error| {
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
    for target in run.targets_of(track_id) {
        target.check_connected().await?;
    }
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
                    for target in run.targets_of(track_id) {
                        match &e {
                            ItemError::Skipped(_) => record_skipped(state, track_id, target),
                            ItemError::Failed(_) => run.note_failure(target),
                            ItemError::RateLimited(_) | ItemError::Stop(_) => {}
                        }
                    }
                    return Err(e);
                }
            }
        }
    };

    let (artist, title) = artist_and_title(state, track_id);
    let name = export_file_name(artist.as_deref(), title.as_deref(), &src);
    let mut first_copy = None;
    let mut outcome = ItemOk::AlreadySaved;
    let mut failed = None;
    for target in run.targets_of(track_id) {
        match copy_to(state, track_id, &src, target, &name).await {
            Ok(copied) => {
                let path = match copied {
                    Copied::New(path) => {
                        outcome = ItemOk::Saved;
                        path
                    }
                    Copied::AlreadyThere(path) => path,
                };
                first_copy.get_or_insert(path);
            }
            Err(e) => {
                let reason = final_reason(app, track_id, &e, "Export");
                if matches!(e, ItemError::Stop(_)) {
                    emit(downloaded, first_copy, reason);
                    return Err(e);
                }
                run.note_failure(target);
                failed.get_or_insert(e);
            }
        }
    }
    match failed {
        None => {
            downloaded_first.fetch_add(downloaded.is_some().into(), Ordering::Relaxed);
            emit(downloaded, first_copy, None);
            Ok(outcome)
        }
        Some(e) => {
            emit(downloaded, first_copy, e.reason().map(str::to_string));
            Err(e)
        }
    }
}

/// How the blocking part of a copy ended badly.
enum CopyError {
    /// The folder isn't there any more, or something else is in its place.
    Gone,
    Failed(scdj_acquire::Error),
}

/// Copies a track's file into one folder and notes it for the folder's saved export. Says
/// `Stop` when the folder's drive is gone or full.
async fn copy_to(
    state: &AppState,
    track_id: u64,
    src: &Path,
    target: &Arc<Target>,
    name: &str,
) -> Result<Copied, ItemError> {
    // Again: a download may have taken a while.
    target.check_connected().await?;
    let copy = {
        let cancel = Arc::new(AtomicBool::new(false));
        // Dropping this future (a cancelled export) stops the copy.
        let _stop = CancelOnDrop(cancel.clone());
        let (src, target, name) = (src.to_path_buf(), target.clone(), name.to_string());
        tauri::async_runtime::spawn_blocking(move || copy_now(&src, &target, &name, &cancel)).await
    };
    let failed = |reason: String| ItemError::Failed(format!("Couldn't copy the file: {reason}"));
    let copied = match copy {
        Ok(Ok(copied)) => copied,
        Ok(Err(CopyError::Gone)) => return Err(target.gone()),
        Ok(Err(CopyError::Failed(e))) => {
            target.check_connected().await?;
            return Err(if is_full(&e) {
                target.full()
            } else {
                failed(e.to_string())
            });
        }
        Err(e) => return Err(failed(format!("the copy crashed ({e})"))),
    };
    if let Some(export_id) = &target.export_id {
        let (Copied::New(path) | Copied::AlreadyThere(path)) = &copied;
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        let track = track_id_for_soundcloud(track_id);
        let recorded = state.library().and_then(|library| {
            library
                .record_exported_file(export_id, &track, &file_name)
                .map_err(err)
        });
        // The copy is there; the next sync finds it by its content.
        if let Err(error) = recorded {
            warn!(track_id, %error, "could not note an exported file");
        }
    }
    Ok(copied)
}

/// Copies into the target's folder, only if it is still the same one. Never makes the
/// folder.
fn copy_now(
    src: &Path,
    target: &Target,
    name: &str,
    cancel: &AtomicBool,
) -> Result<Copied, CopyError> {
    if !target.is_there() {
        return Err(CopyError::Gone);
    }
    copy_into_existing_folder(src, &target.dest, name, cancel).map_err(|e| {
        if target.is_there() {
            CopyError::Failed(e)
        } else {
            CopyError::Gone
        }
    })
}

/// Remembers that there is no file to be had for a track, so it doesn't count as new.
fn record_skipped(state: &AppState, track_id: u64, target: &Target) {
    let Some(export_id) = &target.export_id else {
        return;
    };
    let track = track_id_for_soundcloud(track_id);
    let recorded = state
        .library()
        .and_then(|library| library.record_skipped_track(export_id, &track).map_err(err));
    if let Err(error) = recorded {
        warn!(track_id, %error, "could not note a skipped track");
    }
}

/// The copy failed because there is no room left.
fn is_full(error: &scdj_acquire::Error) -> bool {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull};
    matches!(error, scdj_acquire::Error::Io(e) if matches!(e.kind(), StorageFull | QuotaExceeded))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::export_target::tests::volume;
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

    fn target(dest: &Path, export_id: &str) -> Target {
        let computer = volume(VolumeKind::Computer, Path::new("/"));
        Target::new(dest.into(), &computer, Some(export_id.into())).unwrap()
    }

    #[test]
    fn a_track_wanted_in_several_folders_is_listed_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = ExportRun::default();
        run.add(target(dir.path(), "a"), [3, 1, 3]);
        run.add(target(dir.path(), "b"), []);
        run.add(target(dir.path(), "c"), [2, 1]);
        assert_eq!(run.track_ids, [3, 1, 2]);
        let exports = |id| -> Vec<_> {
            let targets = run.targets_of(id);
            targets.map(|t| t.export_id.as_deref().unwrap()).collect()
        };
        assert_eq!(exports(1), ["a", "c"]);
        assert_eq!(exports(2), ["c"]);
        assert_eq!(exports(3), ["a"]);

        assert_eq!(run.complete_exports(), ["a", "b", "c"]);
        run.note_failure(&run.targets[0]);
        assert_eq!(run.complete_exports(), ["b", "c"]);
    }

    #[test]
    fn a_picked_folder_must_exist_and_not_be_the_download_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (dest, downloads) = (dir.path().join("Set"), dir.path().join("dl"));
        let activity = Activity::new("A".into());
        let pick = |downloads: &Path| picked_target(&dest, downloads, &Mounts::read, &activity);
        assert!(pick(&downloads).is_err());
        assert!(!dest.exists());
        std::fs::create_dir(&dest).unwrap();
        let (target, volume) = pick(&downloads).unwrap();
        assert_eq!(target.dest, dest.canonicalize().unwrap());
        assert_eq!(target.volume_key, volume.key);
        assert!(pick(&dest).is_err());
        // Answered too late.
        assert!(activity.give_up_after(Duration::ZERO).is_some());
        assert_eq!(pick(&downloads).unwrap_err(), "A isn't responding.");
    }

    #[test]
    fn a_copy_never_makes_the_folder_again() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.m4a");
        std::fs::write(&src, "audio").unwrap();
        let dest = dir.path().join("Set");
        std::fs::create_dir(&dest).unwrap();
        let target = target(&dest, "a");
        let copy = || copy_now(&src, &target, "a.m4a", &AtomicBool::new(false));
        assert!(matches!(copy(), Ok(Copied::New(_))));
        std::fs::remove_dir_all(&dest).unwrap();
        assert!(matches!(copy(), Err(CopyError::Gone)));
        assert!(!dest.exists());
    }

    #[test]
    fn no_room_left_is_told_from_other_errors() {
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert!(is_full(&full.into()));
        let other = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(!is_full(&other.into()));
    }
}
