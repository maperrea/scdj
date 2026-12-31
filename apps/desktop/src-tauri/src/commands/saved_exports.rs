//! The export manager: the exports remembered, by device, and syncing them for new songs.
//!
//! A sync only adds: it copies tracks that are in the list now and not at the destination
//! yet. Nothing there is ever deleted or overwritten, also not a track taken out of the list.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use scdj_core::{DeviceKind, Library, SavedExport, Track};
use scdj_platform::{COMPUTER_KEY, Mounts, Volume, VolumeKind, wake};
use tauri::{AppHandle, Manager, State};

use super::downloads::download_dir;
use super::export_folder::{ALREADY_RUNNING, ExportRun, mark_synced, path_text, start_export};
use super::export_target::{
    Activity, NO_ANSWER, Target, check_writable, missing_folder, resolved, responding,
};
use super::{CmdResult, FlagGuard, err};
use crate::dto::{SavedExportRow, SyncStarted};
use crate::state::{AppState, lock};

/// The saved exports by device, then name, with how many songs are new in each. Looks only
/// at the library and the mount table, not into the folders.
#[tauri::command]
pub async fn saved_exports(app: AppHandle) -> CmdResult<Vec<SavedExportRow>> {
    tauri::async_runtime::spawn_blocking(move || {
        list_exports(app.state::<AppState>().library_mutex()?, &Mounts::read())
    })
    .await
    .map_err(|e| format!("Listing the exports crashed ({e})"))?
}

fn list_exports(library: &Mutex<Library>, mounts: &Mounts) -> CmdResult<Vec<SavedExportRow>> {
    let exports = lock(library).saved_exports().map_err(err)?;
    let mut rows = Vec::new();
    for export in exports {
        // Locked per export: a big list takes a moment.
        rows.push(row(&lock(library), export, mounts)?);
    }
    rows.sort_by_cached_key(|r| {
        let device = (r.device_name.to_lowercase(), r.device_key.clone());
        (device, r.name.to_lowercase())
    });
    Ok(rows)
}

fn row(library: &Library, export: SavedExport, mounts: &Mounts) -> CmdResult<SavedExportRow> {
    let source = library.export_source_tracks(&export.source).map_err(err)?;
    let files = library.exported_files(&export.id).map_err(err)?;
    let skipped = library.skipped_tracks(&export.id).map_err(err)?;
    let folder = mounts
        .resolve(&export.device_key, Path::new(&export.folder))
        .or_else(|| idle_place(&export, mounts));
    let source_missing = source.is_none();
    let (name, tracks) = source.unwrap_or((export.name, Vec::new()));
    // A playlist can have a track twice.
    let mut seen = HashSet::new();
    let (mut track_count, mut new_count, mut skipped_count) = (0, 0, 0);
    for track in tracks.iter().filter(|t| seen.insert(&t.id)) {
        track_count += 1;
        if files.contains_key(&track.id) {
            continue;
        }
        let couldnt = track.local_file.is_none() && skipped.contains(&track.id);
        if copyable(track).is_some() && !couldnt {
            new_count += 1;
        } else {
            skipped_count += 1;
        }
    }
    Ok(SavedExportRow {
        id: export.id,
        name,
        source: export.source,
        device_name: current_name(&export.device_key, export.device_name, mounts),
        device_key: export.device_key,
        device_kind: export.device_kind,
        connected: folder.is_some(),
        folder: folder.map_or(export.folder, |f| f.display().to_string()),
        source_missing,
        track_count,
        new_count,
        skipped_count,
        last_synced_at: export.last_synced_at,
    })
}

/// What a device is called now if it's connected (its label may have changed), else as saved.
fn current_name(key: &str, saved: String, mounts: &Mounts) -> String {
    let mounted = mounts.devices().find(|v| v.key == key);
    mounted.map_or(saved, |v| v.name.clone())
}

/// Where the folder of an export on an automounted share is once that is mounted; `None` if
/// it isn't one waiting for its first access.
fn idle_place(export: &SavedExport, mounts: &Mounts) -> Option<PathBuf> {
    let mount_point = PathBuf::from(&export.mount_point);
    if export.device_kind != DeviceKind::Network || !mounts.idle.contains(&mount_point) {
        return None;
    }
    let share = Volume {
        key: export.device_key.clone(),
        name: export.device_name.clone(),
        kind: VolumeKind::Network,
        mount_point,
        root: PathBuf::from(&export.mount_root),
    };
    share.path_of(Path::new(&export.folder))
}

/// The track's SoundCloud id, by which it's copied, if an export can copy it.
pub(super) fn copyable(track: &Track) -> Option<u64> {
    track.sc_track_id.filter(|_| track.is_exportable())
}

/// The keys of the devices connected now, this computer included. Cheap enough to ask every
/// few seconds.
#[tauri::command]
pub async fn connected_export_devices() -> Vec<String> {
    let mounts = Mounts::read();
    let mut keys: Vec<String> = mounts.devices().map(|v| v.key.clone()).collect();
    keys.push(COMPUTER_KEY.into());
    keys.sort();
    keys.dedup();
    keys
}

/// Forgets a saved export; its files stay where they are.
#[tauri::command]
pub async fn delete_saved_export(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.library()?.delete_saved_export(&id).map_err(err)
}

/// Copies what is new in the lists of saved exports into their folders, as one export job
/// named `title` in the background (see [`super::export_folder::export_tracks`]). Fails
/// before anything is written if a device isn't connected. An export whose list was deleted
/// is left out, and so is one with a problem of its own (its folder is gone or can't be
/// written to, …), unless there is no other.
#[tauri::command]
pub async fn sync_exports(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
    title: String,
) -> CmdResult<SyncStarted> {
    let running = FlagGuard::acquire(&state.export_running).ok_or(ALREADY_RUNNING)?;
    let run = {
        let app = app.clone();
        responding(NO_ANSWER, "The library".into(), move |activity| {
            let state = app.state::<AppState>();
            let dir = download_dir(&state);
            plan_sync(state.library_mutex()?, &ids, &Mounts::read, &dir, activity)
        })
        .await??
    };
    Ok(start_run(app, &state, running, title, run))
}

/// Starts the job of planned saved exports; none if there is nothing to copy, which makes
/// them synced.
pub(super) fn start_run(
    app: AppHandle,
    state: &AppState,
    running: FlagGuard,
    title: String,
    mut run: ExportRun,
) -> SyncStarted {
    let problems = std::mem::take(&mut run.problems);
    if run.track_ids.is_empty() {
        mark_synced(state, &run);
        return SyncStarted {
            job_id: None,
            track_ids: Vec::new(),
            problems,
        };
    }
    let track_ids = run.track_ids.clone();
    let mut devices: Vec<&str> = run.targets.iter().map(|t| t.volume_name.as_str()).collect();
    devices.sort_unstable();
    devices.dedup();
    let destination = devices.join(", ");
    SyncStarted {
        job_id: Some(start_export(app, running, title, run, destination)),
        track_ids,
        problems,
    }
}

/// What syncing the exports copies where. Looks at the files at the destinations (and makes
/// sure that a folder something is copied to can be written to), so it can take a moment.
/// `read` reads the mount table, anew before each step that relies on it.
pub(super) fn plan_sync(
    library: &Mutex<Library>,
    ids: &[String],
    read: &dyn Fn() -> Mounts,
    download_dir: &Path,
    activity: &Activity,
) -> CmdResult<ExportRun> {
    // Every device first, before anything is written.
    let mut exports: Vec<SavedExport> = Vec::new();
    let mut seen = HashSet::new();
    for id in ids.iter().filter(|id| seen.insert(*id)) {
        let export = lock(library)
            .saved_export(id)
            .map_err(err)?
            .ok_or("This export isn't saved any more.")?;
        activity.asking(&export.device_name)?;
        locate(&export, read)?;
        exports.push(export);
    }
    let mut lists = Vec::new();
    for export in exports {
        let source = lock(library)
            .export_source_tracks(&export.source)
            .map_err(err)?;
        if let Some((name, tracks)) = source {
            lists.push((export, name, tracks));
        }
    }
    if lists.is_empty() {
        return Err("There is nothing to sync: the list was deleted.".into());
    }
    let mut run = ExportRun::default();
    let mut first_problem = None;
    let all = lists.len();
    for (export, name, tracks) in lists {
        activity.asking(&export.device_name)?;
        if let Err(reason) = plan_export(
            library,
            &export,
            &tracks,
            read,
            download_dir,
            activity,
            &mut run,
        ) {
            // The whole device may be the problem: then no other export on it works either.
            activity.answered()?;
            locate(&export, read)?;
            run.problems.push(format!("{name}: {reason}"));
            first_problem.get_or_insert(reason);
        }
    }
    match first_problem {
        Some(reason) if run.problems.len() == all => Err(reason),
        _ => Ok(run),
    }
}

/// Adds what syncing one export copies to `run`; nothing if it fails.
fn plan_export(
    library: &Mutex<Library>,
    export: &SavedExport,
    tracks: &[Track],
    read: &dyn Fn() -> Mounts,
    download_dir: &Path,
    activity: &Activity,
    run: &mut ExportRun,
) -> CmdResult<()> {
    let (dest, volume) = locate(export, read)?;
    if resolved(&dest) == resolved(download_dir) {
        return Err(format!(
            "{} is the download folder now; nothing can be exported there.",
            dest.display()
        ));
    }
    let files = lock(library).exported_files(&export.id).map_err(err)?;
    let missing = missing_tracks(&dest, tracks, &files, || activity.answered())?;
    if !missing.is_empty() {
        prepare_folder(export, &dest, read, activity)?;
    } else if !dest.is_dir() {
        // An empty list whose folder is gone: nothing to do there.
        run.nothing_for(export.id.clone());
        return Ok(());
    }
    if volume.kind != VolumeKind::Computer {
        let (mount_point, root) = (path_text(&volume.mount_point)?, path_text(&volume.root)?);
        activity.answered()?;
        lock(library)
            .set_export_mount(&export.id, &mount_point, &root)
            .map_err(err)?;
    }
    let target = Target::new(dest, &volume, Some(export.id.clone()))?;
    run.add(target, missing);
    Ok(())
}

/// Where the folder of an export is now, and the volume it is on. Mounts an automounted
/// share first.
fn locate(export: &SavedExport, read: &dyn Fn() -> Mounts) -> CmdResult<(PathBuf, Volume)> {
    let folder = Path::new(&export.folder);
    let mut mounts = read();
    if mounts.resolve(&export.device_key, folder).is_none() && idle_place(export, &mounts).is_some()
    {
        wake(Path::new(&export.mount_point));
        mounts = read();
    }
    let place = mounts.resolve(&export.device_key, folder);
    let dest = place.ok_or_else(|| not_connected(export))?;
    let volume = if export.device_key == COMPUTER_KEY {
        // Its disk may be automounted as well.
        wake(&dest);
        Volume {
            key: COMPUTER_KEY.into(),
            name: export.device_name.clone(),
            kind: VolumeKind::Computer,
            ..read().volume_at(&dest)
        }
    } else {
        let shows = |v: &&Volume| {
            v.key == export.device_key && v.path_of(folder).as_deref() == Some(&*dest)
        };
        let volume = mounts.devices().find(shows).cloned();
        volume.ok_or_else(|| not_connected(export))?
    };
    Ok((dest, volume))
}

fn not_connected(export: &SavedExport) -> String {
    format!("{} isn't connected.", export.device_name)
}

/// Makes sure the folder of an export can be written to and is on the export's device. One
/// deleted from a drive is made again, but never on this computer: there it may belong to a
/// disk that isn't mounted.
fn prepare_folder(
    export: &SavedExport,
    dest: &Path,
    read: &dyn Fn() -> Mounts,
    activity: &Activity,
) -> CmdResult<()> {
    let on_computer = export.device_key == COMPUTER_KEY;
    if !dest.is_dir() {
        if on_computer {
            return Err(missing_folder(dest));
        }
        let folder = Path::new(&export.folder);
        // Right before: otherwise it would be made in the empty mount point.
        if !read().places(&export.device_key, folder).any(|p| p == dest) {
            return Err(not_connected(export));
        }
        activity.answered()?;
        std::fs::create_dir_all(dest)
            .map_err(|e| format!("Can't create {}: {e}", dest.display()))?;
    }
    let volume = read().volume_of(dest);
    if volume.key != export.device_key {
        return Err(if on_computer {
            format!("{} is on another device now.", dest.display())
        } else {
            not_connected(export)
        });
    }
    // The disk it was on was mounted further down: this is the empty folder below it.
    let saved_on = Path::new(&export.mount_point);
    if on_computer && saved_on != volume.mount_point && saved_on.starts_with(&volume.mount_point) {
        return Err(format!("The disk of {} isn't mounted.", dest.display()));
    }
    check_writable(dest, activity)
}

/// The tracks (SoundCloud ids) that can be copied and whose copy isn't in the folder: never
/// made, or gone since. Any file with the name noted for the track is its copy (DJ software
/// changes the tags in it, and so its size), unless it is empty. `answered` is called for
/// each file looked at. Fails if the folder can't be read: a share that has trouble must not
/// get everything copied again.
fn missing_tracks(
    dest: &Path,
    tracks: &[Track],
    files: &HashMap<String, String>,
    answered: impl Fn() -> CmdResult<()>,
) -> CmdResult<Vec<u64>> {
    let mut missing = Vec::new();
    for track in tracks {
        let Some(id) = copyable(track) else {
            continue;
        };
        let still_there = match files.get(&track.id) {
            Some(name) => {
                let path = dest.join(name);
                let meta = std::fs::metadata(&path);
                answered()?;
                match meta {
                    Ok(meta) => meta.is_file() && meta.len() > 0,
                    Err(e) if e.kind() == ErrorKind::NotFound => false,
                    Err(e) => return Err(format!("Can't read {}: {e}", path.display())),
                }
            }
            None => false,
        };
        if !still_there {
            missing.push(id);
        }
    }
    Ok(missing)
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::Cell;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use scdj_core::dev::fake_sc_tracks;
    use scdj_core::ids::track_id_for_soundcloud;
    use scdj_core::{Command, CrateKind, ExportSource, NewSavedExport};

    use super::super::export_target::tests::volume;
    use super::*;

    /// A library with a crate of three tracks, and a stick mounted at `stick`.
    pub(in crate::commands) struct Setup {
        pub(in crate::commands) dir: tempfile::TempDir,
        pub(in crate::commands) library: Mutex<Library>,
        pub(in crate::commands) crate_id: String,
        pub(in crate::commands) track_ids: Vec<u64>,
    }

    impl Setup {
        pub(in crate::commands) fn new() -> Self {
            let mut library = Library::open_in_memory().unwrap();
            let mut tracks = fake_sc_tracks(3, 1);
            for track in &mut tracks {
                track.available = true;
                track.downloadable = Some(true);
            }
            let track_ids: Vec<u64> = tracks.iter().map(|t| t.sc_track_id).collect();
            library.execute(Command::UpsertScTracks { tracks }).unwrap();
            let setup = Self {
                dir: tempfile::tempdir().unwrap(),
                crate_id: library.create_crate(None, "Set", CrateKind::Crate).unwrap(),
                library: Mutex::new(library),
                track_ids,
            };
            setup.fill(&setup.crate_id, &setup.track_ids);
            std::fs::create_dir(setup.stick()).unwrap();
            setup
        }

        pub(in crate::commands) fn fill(&self, crate_id: &str, track_ids: &[u64]) {
            let ids: Vec<_> = track_ids
                .iter()
                .map(|id| track_id_for_soundcloud(*id))
                .collect();
            lock(&self.library).add_to_crate(crate_id, &ids).unwrap();
        }

        pub(in crate::commands) fn stick(&self) -> PathBuf {
            self.dir.path().canonicalize().unwrap().join("stick")
        }

        pub(in crate::commands) fn mounted(&self) -> Mounts {
            Mounts {
                volumes: vec![volume(VolumeKind::Removable, &self.stick())],
                ..Mounts::default()
            }
        }

        fn save_on(&self, volume: &Volume, source: ExportSource, folder: &str) -> String {
            let export = NewSavedExport {
                source,
                name: "Set".into(),
                device_key: volume.key.clone(),
                device_name: "OLD LABEL".into(),
                device_kind: volume.kind.into(),
                folder: folder.into(),
                mount_point: path_text(&volume.mount_point).unwrap(),
                mount_root: "/".into(),
            };
            lock(&self.library).save_export(&export).unwrap()
        }

        fn save_crate(&self, folder: &str) -> String {
            self.save_on(&self.mounted().volumes[0], self.source(), folder)
        }

        fn source(&self) -> ExportSource {
            let id = self.crate_id.clone();
            ExportSource::Crate { id }
        }

        /// Puts a file into a folder of the stick and notes it as the copy of a track.
        fn copy(&self, export_id: &str, folder: &str, track_id: u64, name: &str) -> PathBuf {
            let folder = self.stick().join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(name);
            std::fs::write(&path, "audio").unwrap();
            lock(&self.library)
                .record_exported_file(export_id, &track_id_for_soundcloud(track_id), name)
                .unwrap();
            path
        }

        fn plan(&self, ids: &[&String], read: &dyn Fn() -> Mounts) -> CmdResult<ExportRun> {
            let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
            let activity = Activity::new("The library".into());
            let downloads = self.dir.path().join("dl");
            plan_sync(&self.library, &ids, read, &downloads, &activity)
        }

        fn row(&self, id: &str, mounts: &Mounts) -> SavedExportRow {
            let rows = list_exports(&self.library, mounts).unwrap();
            rows.into_iter().find(|r| r.id == id).unwrap()
        }
    }

    #[test]
    fn a_sync_copies_only_what_is_not_there() {
        let setup = Setup::new();
        let [a, b, c] = setup.track_ids[..] else {
            panic!("three tracks")
        };
        let id = setup.save_crate("Music");
        let read = || setup.mounted();
        assert_eq!(setup.plan(&[&id], &read).unwrap().track_ids, [a, b, c]);

        let first = setup.copy(&id, "Music", a, "a.mp3");
        let second = setup.copy(&id, "Music", b, "b.mp3");
        let third = setup.copy(&id, "Music", c, "c.mp3");
        let run = setup.plan(&[&id], &read).unwrap();
        assert!(run.track_ids.is_empty());
        assert_eq!(run.complete_exports(), [&id]);

        // Deleted, and left empty by something that went wrong. New tags change the size of
        // a file, but it's still the copy.
        std::fs::remove_file(&first).unwrap();
        std::fs::write(&second, "").unwrap();
        std::fs::write(&third, "audio with new tags").unwrap();
        let run = setup.plan(&[&id], &read).unwrap();
        assert_eq!(run.track_ids, [a, b]);
        assert_eq!(run.targets[0].volume_name, "STICK");
        assert_eq!(run.targets[0].dest, setup.stick().join("Music"));
    }

    #[test]
    fn a_track_new_in_two_exports_of_a_device_goes_to_both() {
        let setup = Setup::new();
        let [a, b, c] = setup.track_ids[..] else {
            panic!("three tracks")
        };
        let other = lock(&setup.library)
            .create_crate(None, "Other", CrateKind::Crate)
            .unwrap();
        setup.fill(&other, &[c, a]);
        let first = setup.save_crate("Set");
        let source = ExportSource::Crate { id: other };
        let second = setup.save_on(&setup.mounted().volumes[0], source, "Other");
        setup.copy(&first, "Set", a, "a.mp3");

        let run = setup.plan(&[&first, &second], &|| setup.mounted()).unwrap();
        // Each is downloaded once.
        assert_eq!(run.track_ids, [b, c, a]);
        let folders = |id| -> Vec<_> {
            let dests = run.targets_of(id).map(|t| t.dest.clone());
            dests.map(|d| d.file_name().unwrap().to_owned()).collect()
        };
        assert_eq!(folders(c), ["Set", "Other"]);
        assert_eq!(folders(a), ["Other"]);
        assert_eq!(folders(b), ["Set"]);
    }

    #[test]
    fn a_device_that_is_not_connected_is_named_before_anything_is_created() {
        let setup = Setup::new();
        let id = setup.save_crate("Music");
        let error = "OLD LABEL isn't connected.";
        let away = setup.plan(&[&id], &Mounts::default);
        assert_eq!(away.unwrap_err(), error);
        assert!(!setup.stick().join("Music").exists());

        // Pulled while the sync is planned, after this many looks at the mount table.
        for reads in 1..=3 {
            let left = Cell::new(reads);
            let read = || match left.get() {
                0 => Mounts::default(),
                n => {
                    left.set(n - 1);
                    setup.mounted()
                }
            };
            assert_eq!(setup.plan(&[&id], &read).unwrap_err(), error);
            // The last look is after the folder was made; nothing is copied then either.
            assert_eq!(setup.stick().join("Music").exists(), reads == 3);
        }
        std::fs::remove_dir(setup.stick().join("Music")).unwrap();

        // Back again: a folder deleted meanwhile is made anew.
        setup.plan(&[&id], &|| setup.mounted()).unwrap();
        assert!(setup.stick().join("Music").is_dir());
    }

    #[test]
    fn a_sync_given_up_writes_nothing_when_the_device_comes_back() {
        for folder_exists in [false, true] {
            let setup = Arc::new(Setup::new());
            let id = setup.save_crate("Music");
            let folder = setup.stick().join("Music");
            if folder_exists {
                std::fs::create_dir(&folder).unwrap();
            }
            let changed = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
            let before = folder_exists.then(|| changed(&folder));

            let (resume, blocked) = mpsc::channel::<()>();
            let (tell, told) = mpsc::channel();
            let planning = setup.clone();
            let limit = Duration::from_millis(150);
            let result = responding(limit, "The library".into(), move |activity| {
                // The third look is the last one before something is written.
                let looks = Cell::new(0);
                let read = || {
                    looks.set(looks.get() + 1);
                    if looks.get() == 3 {
                        blocked.recv().unwrap();
                    }
                    planning.mounted()
                };
                let downloads = planning.dir.path().join("dl");
                let ids = [id];
                let plan = plan_sync(&planning.library, &ids, &read, &downloads, activity);
                tell.send(plan.map(|_| ())).unwrap();
            });
            let error = "OLD LABEL isn't responding.".to_string();
            let result = tauri::async_runtime::block_on(result);
            assert_eq!(result, Err(error.clone()));
            resume.send(()).unwrap();
            assert_eq!(told.recv().unwrap(), Err(error));
            assert_eq!(folder.exists(), folder_exists);
            // The write test would show in the folder's time.
            assert_eq!(folder_exists.then(|| changed(&folder)), before);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_cannot_be_read_is_not_missing() {
        let setup = Setup::new();
        let id = setup.save_crate("Music");
        let path = setup.copy(&id, "Music", setup.track_ids[0], "a.mp3");
        std::fs::remove_file(&path).unwrap();
        // A link to itself: any error but "not found".
        std::os::unix::fs::symlink(&path, &path).unwrap();
        let error = setup.plan(&[&id], &|| setup.mounted()).unwrap_err();
        let expected = format!("Can't read {}: ", path.display());
        assert!(error.starts_with(&expected), "{error}");
    }

    #[test]
    fn a_folder_of_this_computer_is_never_made() {
        let setup = Setup::new();
        let computer = volume(VolumeKind::Computer, Path::new("/"));
        let dest = setup.stick().join("Set");
        let id = setup.save_on(&computer, setup.source(), dest.to_str().unwrap());
        let result = setup.plan(&[&id], &Mounts::default);
        assert_eq!(result.unwrap_err(), missing_folder(&dest));
        assert!(!dest.exists());
        std::fs::create_dir(&dest).unwrap();
        setup.plan(&[&id], &Mounts::default).unwrap();
        // A stick is mounted over it.
        assert!(setup.plan(&[&id], &|| setup.mounted()).is_err());
    }

    #[test]
    fn the_empty_mount_point_of_a_disk_of_this_computer_is_not_the_folder() {
        let setup = Setup::new();
        let disk = volume(VolumeKind::Computer, &setup.stick());
        let folder = setup.stick();
        let id = setup.save_on(&disk, setup.source(), folder.to_str().unwrap());
        let mounted = || Mounts {
            volumes: vec![disk.clone()],
            ..Mounts::default()
        };
        setup.plan(&[&id], &mounted).unwrap();
        let error = setup.plan(&[&id], &Mounts::default).unwrap_err();
        assert!(error.ends_with("isn't mounted."), "{error}");
    }

    #[test]
    fn an_idle_share_counts_as_connected_and_is_mounted_by_a_sync() {
        let setup = Setup::new();
        let share = Volume {
            root: "/sub".into(),
            ..volume(VolumeKind::Network, &setup.stick())
        };
        let id = setup.save_on(&share, setup.source(), "sub/Music");
        lock(&setup.library)
            .set_export_mount(&id, share.mount_point.to_str().unwrap(), "/sub")
            .unwrap();
        let idle = Mounts {
            volumes: vec![volume(VolumeKind::Computer, &setup.stick())],
            idle: vec![setup.stick()],
        };
        let row = setup.row(&id, &idle);
        assert!(row.connected);
        let folder = setup.stick().join("Music");
        assert_eq!(row.folder, folder.to_str().unwrap());
        assert!(!setup.row(&id, &Mounts::default()).connected);

        let first = Cell::new(true);
        let read = || {
            if first.replace(false) {
                return idle.clone();
            }
            Mounts {
                volumes: vec![share.clone()],
                ..Mounts::default()
            }
        };
        let run = setup.plan(&[&id], &read).unwrap();
        assert_eq!(run.targets[0].dest, folder);
        // The share didn't come up.
        let result = setup.plan(&[&id], &|| idle.clone());
        assert_eq!(result.unwrap_err(), "OLD LABEL isn't connected.");
    }

    #[test]
    fn exports_of_deleted_lists_are_left_out_unless_alone() {
        let setup = Setup::new();
        let id = setup.save_crate("Music");
        let stick = &setup.mounted().volumes[0];
        let gone = setup.save_on(stick, ExportSource::Tag { id: "gone".into() }, "Gone");
        let read = || setup.mounted();
        let run = setup.plan(&[&gone, &id], &read).unwrap();
        assert_eq!(run.complete_exports(), [&id]);
        assert!(setup.plan(&[&gone], &read).is_err());
        assert!(!setup.stick().join("Gone").exists());
    }

    #[test]
    fn an_export_with_a_problem_of_its_own_does_not_stop_the_others() {
        let setup = Setup::new();
        let computer = volume(VolumeKind::Computer, Path::new("/"));
        let gone = setup.dir.path().join("peak");
        let broken = setup.save_on(&computer, setup.source(), gone.to_str().unwrap());
        let good = setup.save_crate("Music");
        let run = setup.plan(&[&broken, &good], &|| setup.mounted()).unwrap();
        assert_eq!(run.track_ids, setup.track_ids);
        // Not marked synced.
        assert_eq!(run.complete_exports(), [&good]);
        let reason = missing_folder(&gone);
        assert_eq!(run.problems, [format!("Set: {reason}")]);
        assert!(!gone.exists());

        // Alone, or with others that have one too, it is the error.
        let alone = setup.plan(&[&broken], &|| setup.mounted());
        assert_eq!(alone.unwrap_err(), reason);
        let other = setup.dir.path().join("other");
        let other = setup.save_on(&computer, setup.source(), other.to_str().unwrap());
        let both = setup.plan(&[&broken, &other], &|| setup.mounted());
        assert_eq!(both.unwrap_err(), reason);

        // A device that goes away meanwhile stops everything.
        let looks = Cell::new(0);
        let read = || {
            looks.set(looks.get() + 1);
            if looks.get() <= 4 {
                setup.mounted()
            } else {
                Mounts::default()
            }
        };
        let second = setup.save_crate("Other");
        let result = setup.plan(&[&second, &good], &read);
        assert_eq!(result.unwrap_err(), "OLD LABEL isn't connected.");
    }

    #[test]
    fn a_folder_is_only_written_to_if_there_is_something_to_copy() {
        let setup = Setup::new();
        let stick = &setup.mounted().volumes[0];
        // Nothing is liked.
        let id = setup.save_on(stick, ExportSource::Likes, "Music");
        let run = setup.plan(&[&id], &|| setup.mounted()).unwrap();
        assert!(run.track_ids.is_empty());
        assert_eq!(run.complete_exports(), [&id]);
        assert!(!setup.stick().join("Music").exists());
    }

    #[test]
    fn the_download_folder_is_refused() {
        let setup = Setup::new();
        let ids = [setup.save_crate("Music")];
        let dir = setup.stick().join("Music");
        let activity = Activity::new("The library".into());
        let read = || setup.mounted();
        assert!(plan_sync(&setup.library, &ids, &read, &dir, &activity).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn a_row_counts_the_songs_not_copied_yet() {
        let setup = Setup::new();
        let id = setup.save_crate("Music");
        setup.copy(&id, "Music", setup.track_ids[0], "a.mp3");
        let skipped = track_id_for_soundcloud(setup.track_ids[1]);
        lock(&setup.library)
            .record_skipped_track(&id, &skipped)
            .unwrap();
        let connected = setup.row(&id, &setup.mounted());
        assert_eq!(
            (
                connected.track_count,
                connected.new_count,
                connected.skipped_count
            ),
            (3, 1, 1)
        );
        assert_eq!(connected.device_name, "STICK");
        let folder = setup.stick().join("Music");
        assert_eq!(connected.folder, folder.to_str().unwrap());
        // A sync tries the skipped one again.
        let run = setup.plan(&[&id], &|| setup.mounted()).unwrap();
        assert_eq!(run.track_ids, setup.track_ids[1..]);

        let away = setup.row(&id, &Mounts::default());
        assert!(!away.connected);
        assert_eq!(away.folder, "Music");
        assert_eq!(away.device_name, "OLD LABEL");
    }
}
