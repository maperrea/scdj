//! Creating exports in the export manager: several playlists and crates at once, each into
//! its own subfolder of the folder chosen, and each a saved export of its own. The copying is
//! that of a sync (`saved_exports`).

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use icu_normalizer::ComposingNormalizerBorrowed;
use scdj_acquire::file::sanitize_filename;
use scdj_core::{ExportSource, Library, Track};
use scdj_platform::{Mounts, Volume, wake};
use tauri::{AppHandle, Manager, State};

use super::downloads::download_dir;
use super::export_folder::{ALREADY_RUNNING, ExportRun, device_at, export_to_save, picked_target};
use super::export_target::{Activity, NO_ANSWER, Target, check_writable, resolved, responding};
use super::saved_exports::{copyable, plan_sync, start_run};
use super::{CmdResult, FlagGuard, err};
use crate::dto::{NewExportList, NewExportPlan, SyncStarted};
use crate::state::{AppState, lock};

/// A list chosen for an export.
struct ChosenList {
    source: ExportSource,
    /// As the views show it (a crate with the folders it is in).
    name: String,
    own_name: String,
    /// The folder a crate is in.
    parent: Option<String>,
    tracks: Vec<Track>,
}

/// What exporting these playlists and crates into `dest` would do: the subfolder each one
/// gets, and how many tracks there are. Without `dest`, the subfolders are those of a new
/// folder.
#[tauri::command]
pub async fn plan_new_exports(
    app: AppHandle,
    sources: Vec<ExportSource>,
    dest: Option<String>,
) -> CmdResult<NewExportPlan> {
    let dest = dest.map(PathBuf::from);
    let device = dest
        .as_deref()
        .map_or_else(|| "The library".into(), device_at);
    responding(NO_ANSWER, device, move |activity| {
        let state = app.state::<AppState>();
        let library = state.library_mutex()?;
        let lists = read_lists(library, &sources, activity)?;
        let saved = match dest {
            // Found like `create_exports` finds it, links included, so both see the same
            // saved exports.
            Some(dest) => {
                wake(&dest);
                let dest = resolved(&dest);
                saved_below(library, &dest, &Mounts::read().volume_at(&dest))?
            }
            None => Vec::new(),
        };
        Ok(plan(lists, &saved))
    })
    .await?
}

/// Exports playlists and crates into `dest`, each into its own subfolder and remembered as
/// its own saved export, as one job named `title` in the background (see
/// [`super::saved_exports::sync_exports`]). `dest` must exist. A list with a problem of its
/// own is left out, unless there is no other.
#[tauri::command]
pub async fn create_exports(
    app: AppHandle,
    state: State<'_, AppState>,
    dest: String,
    sources: Vec<ExportSource>,
    title: String,
) -> CmdResult<SyncStarted> {
    if dest.trim().is_empty() {
        return Err("Choose a folder to export to".into());
    }
    let running = FlagGuard::acquire(&state.export_running).ok_or(ALREADY_RUNNING)?;
    let picked = PathBuf::from(dest);
    let run = {
        let app = app.clone();
        responding(NO_ANSWER, device_at(&picked), move |activity| {
            let state = app.state::<AppState>();
            let dir = download_dir(&state);
            let library = state.library_mutex()?;
            create(library, &picked, &sources, &Mounts::read, &dir, activity)
        })
        .await??
    };
    Ok(start_run(app, &state, running, title, run))
}

/// The lists as they are now, in the order given, each once; those deleted meanwhile are
/// left out.
fn read_lists(
    library: &Mutex<Library>,
    sources: &[ExportSource],
    activity: &Activity,
) -> CmdResult<Vec<ChosenList>> {
    let crates: HashMap<String, _> = {
        let all = lock(library).crates().map_err(err)?;
        all.into_iter().map(|c| (c.id.clone(), c)).collect()
    };
    let mut lists: Vec<ChosenList> = Vec::new();
    for source in sources {
        if lists.iter().any(|list| list.source == *source) {
            continue;
        }
        let item = match source {
            ExportSource::Playlist { .. } => None,
            ExportSource::Crate { id } => crates.get(id),
            _ => return Err("Only playlists and crates can be exported together".into()),
        };
        // Locked per list: a big one takes a moment.
        let found = lock(library).export_source_tracks(source).map_err(err)?;
        activity.answered()?;
        let Some((name, tracks)) = found else {
            continue;
        };
        let parent = item.and_then(|c| crates.get(c.parent_id.as_ref()?));
        lists.push(ChosenList {
            source: source.clone(),
            own_name: item.map_or_else(|| name.clone(), |c| c.name.clone()),
            parent: parent.map(|c| c.name.clone()),
            name,
            tracks,
        });
    }
    Ok(lists)
}

/// The saved exports whose folders are directly in `dest` (on `volume`): their lists and
/// what the folders are called, oldest first.
fn saved_below(
    library: &Mutex<Library>,
    dest: &Path,
    volume: &Volume,
) -> CmdResult<Vec<(ExportSource, String)>> {
    let dest = volume.folder_of(dest);
    let mut exports = lock(library).saved_exports().map_err(err)?;
    exports.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
    let below = exports.into_iter().filter_map(|export| {
        let folder = Path::new(&export.folder);
        if export.device_key != volume.key || folder.parent() != dest.as_deref() {
            return None;
        }
        let name = folder.file_name()?.to_str()?.to_string();
        Some((export.source, name))
    });
    Ok(below.collect())
}

/// A list's name as a folder name for every file system: never empty, never `.` or `..`, and
/// without separators, so it is always one folder below the one chosen.
fn folder_name(name: &str) -> String {
    let nothing_left = |name: &str| name.trim_matches(['.', ' ']).is_empty();
    if nothing_left(name.trim()) {
        return "List".into();
    }
    // Cutting a long name can leave a dot at the end, which FAT drops.
    let safe = sanitize_filename(name);
    safe.trim_end_matches(['.', ' ']).to_string()
}

/// Two folder names with the same key may be one folder on some file system: FAT ignores
/// case, and others also how accents are encoded. Folded per character, so the place in the
/// word doesn't matter (a Greek sigma has another lowercase form at the end).
fn folder_key(name: &str) -> String {
    let composed = ComposingNormalizerBorrowed::new_nfc().normalize(name);
    let upper = composed.chars().flat_map(char::to_uppercase);
    upper.flat_map(char::to_lowercase).collect()
}

/// The subfolder of each list, in order. `saved`: the saved exports already in the folder.
/// A list exported there before keeps its subfolder; no list gets the one of another. Lists
/// with the same name (ignoring case, like FAT) are told apart: crates by the folder they
/// are in, then all by a number.
fn subfolders(lists: &[ChosenList], saved: &[(ExportSource, String)]) -> Vec<String> {
    let mut wanted: HashMap<String, u32> = HashMap::new();
    for list in lists {
        *wanted
            .entry(folder_key(&folder_name(&list.own_name)))
            .or_default() += 1;
    }
    let mut taken: HashSet<String> = saved.iter().map(|(_, name)| folder_key(name)).collect();
    let mut names = Vec::new();
    for list in lists {
        if let Some((_, name)) = saved.iter().find(|(source, _)| *source == list.source) {
            names.push(name.clone());
            continue;
        }
        let mut name = folder_name(&list.own_name);
        if let Some(parent) = &list.parent
            && wanted[&folder_key(&name)] > 1
        {
            name = folder_name(&format!("{parent} - {}", list.own_name));
        }
        let numbered = (2..).map(|n| format!("{name} ({n})"));
        let free = std::iter::once(name.clone())
            .chain(numbered)
            .find(|name| !taken.contains(&folder_key(name)))
            .expect("some number is free");
        taken.insert(folder_key(&free));
        names.push(free);
    }
    names
}

fn plan(lists: Vec<ChosenList>, saved: &[(ExportSource, String)]) -> NewExportPlan {
    let names = subfolders(&lists, saved);
    let mut all = HashSet::new();
    let mut plan = NewExportPlan {
        lists: Vec::new(),
        track_count: 0,
        to_download: 0,
        unsaveable: 0,
    };
    for (list, subfolder) in lists.into_iter().zip(names) {
        // A playlist can have a track twice.
        let own: HashSet<&String> = list.tracks.iter().map(|t| &t.id).collect();
        plan.lists.push(NewExportList {
            source: list.source,
            name: list.name,
            subfolder,
            track_count: own.len() as u64,
        });
        for track in &list.tracks {
            if !all.insert(track.id.clone()) {
                continue;
            }
            plan.track_count += 1;
            if copyable(track).is_none() {
                plan.unsaveable += 1;
            } else if track.local_file.is_none() {
                plan.to_download += 1;
            }
        }
    }
    plan
}

/// Makes the subfolders of the lists, remembers their exports, and plans what to copy into
/// them. `read` reads the mount table.
fn create(
    library: &Mutex<Library>,
    picked: &Path,
    sources: &[ExportSource],
    read: &dyn Fn() -> Mounts,
    download_dir: &Path,
    activity: &Activity,
) -> CmdResult<ExportRun> {
    let lists = read_lists(library, sources, activity)?;
    if lists.is_empty() {
        return Err("There is nothing to export: no list is chosen, or they were deleted.".into());
    }
    let (dest, volume) = picked_target(picked, download_dir, read, activity)?;
    let saved = saved_below(library, &dest.dest, &volume)?;
    let names = subfolders(&lists, &saved);
    let mut ids = Vec::new();
    let mut problems = Vec::new();
    let mut first_problem = None;
    for (list, subfolder) in lists.into_iter().zip(names) {
        let folder = dest.dest.join(subfolder);
        let there = || dest.is_mounted(&read()) && dest.is_there();
        if !there() {
            return Err(gone(&dest));
        }
        if let Err(reason) = make_subfolder(&folder, &volume, read, download_dir, activity) {
            // The whole device may be the problem.
            activity.answered()?;
            if !there() {
                return Err(gone(&dest));
            }
            problems.push(format!("{}: {reason}", list.name));
            first_problem.get_or_insert(reason);
            continue;
        }
        let export = export_to_save(list.source, list.name, &folder, &volume)?;
        activity.answered()?;
        let id = lock(library).save_export(&export);
        ids.push(id.map_err(|e| format!("Couldn't save the export: {e}"))?);
    }
    if let Some(reason) = first_problem.filter(|_| ids.is_empty()) {
        return Err(reason);
    }
    let mut run = plan_sync(library, &ids, read, download_dir, activity)?;
    problems.append(&mut run.problems);
    run.problems = problems;
    Ok(run)
}

fn gone(dest: &Target) -> String {
    dest.gone().reason().unwrap_or_default().to_string()
}

/// Makes the folder of one list (one level; fine if it is there) and makes sure it can be
/// written to. The caller made sure that the folder it goes into (with its links resolved)
/// is there.
fn make_subfolder(
    folder: &Path,
    volume: &Volume,
    read: &dyn Fn() -> Mounts,
    download_dir: &Path,
    activity: &Activity,
) -> CmdResult<()> {
    if resolved(folder) == resolved(download_dir) {
        return Err(format!(
            "{} is the download folder; nothing can be exported there.",
            folder.display()
        ));
    }
    activity.answered()?;
    match std::fs::create_dir(folder) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists && folder.is_dir() => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            return Err(format!(
                "{} is there already, but it isn't a folder.",
                folder.display()
            ));
        }
        Err(e) => return Err(format!("Can't create {}: {e}", folder.display())),
    }
    if resolved(folder) != folder {
        return Err(format!("{} is a link to another folder.", folder.display()));
    }
    // Another drive can be mounted in its place.
    if read().volume_of(folder).key != volume.key {
        return Err(format!("{} is on another device.", folder.display()));
    }
    check_writable(folder, activity)
}

#[cfg(test)]
mod tests {
    use scdj_acquire::file::{Copied, copy_into_existing_folder};
    use scdj_core::CrateKind;
    use scdj_core::ids::track_id_for_soundcloud;

    use super::super::saved_exports::tests::Setup;
    use super::*;

    fn crate_source(id: &str) -> ExportSource {
        ExportSource::Crate { id: id.into() }
    }

    /// A list by its name, or `Parent/Name` for a crate in a folder.
    fn named(id: &str, name: &str) -> ChosenList {
        let (parent, own_name) = match name.split_once('/') {
            Some((parent, own)) => (Some(parent.to_string()), own),
            None => (None, name),
        };
        ChosenList {
            source: crate_source(id),
            name: name.into(),
            own_name: own_name.into(),
            parent,
            tracks: Vec::new(),
        }
    }

    /// The subfolders of new lists with these names.
    fn folders(names: &[&str]) -> Vec<String> {
        let lists = names.iter().enumerate();
        let lists: Vec<_> = lists.map(|(i, name)| named(&i.to_string(), name)).collect();
        subfolders(&lists, &[])
    }

    #[test]
    fn a_folder_name_is_always_one_safe_folder() {
        for (name, folder) in [
            ("Peak time", "Peak time"),
            ("AC/DC: live?", "AC_DC_ live_"),
            ("../../etc", ".._.._etc"),
            ("..", "List"),
            (".", "List"),
            (" . . ", "List"),
            ("", "List"),
            ("Vol. 1.", "Vol. 1"),
            ("CON", "_CON"),
        ] {
            assert_eq!(folder_name(name), folder, "{name:?}");
        }
        // Cut in front of a dot.
        let long = folder_name(&format!("{}.. and more", "x".repeat(199)));
        assert!(!long.ends_with('.') && long.len() <= 200, "{long}");
        for name in ["/", "\\", "..\\..", "a/../../b", "\0", "...x..."] {
            let folder = folder_name(name);
            let parts: Vec<_> = Path::new(&folder).components().collect();
            assert!(
                matches!(parts[..], [std::path::Component::Normal(_)]),
                "{name:?} gave {folder:?}"
            );
        }
    }

    #[test]
    fn lists_with_the_same_name_are_told_apart() {
        assert_eq!(folders(&["A/Set", "B/Other"]), ["Set", "Other"]);
        // Ignoring case; crates by the folder they are in.
        assert_eq!(folders(&["A/Set", "B/set"]), ["A - Set", "B - set"]);
        // A playlist or a top-level crate has none.
        assert_eq!(
            folders(&["Set", "Set", "A/Set"]),
            ["Set", "Set (2)", "A - Set"]
        );
        // Folders of the same name in different places.
        assert_eq!(folders(&["A/Set", "A/Set"]), ["A - Set", "A - Set (2)"]);
        // A name that is really called that.
        assert_eq!(
            folders(&["Set", "Set", "Set (2)"]),
            ["Set", "Set (2)", "Set (2) (2)"]
        );
        // The same once the names are made safe.
        assert_eq!(folders(&["a:b", "a?b"]), ["a_b", "a_b (2)"]);
        assert_eq!(folders(&["ÉTÉ", "été"]), ["ÉTÉ", "été (2)"]);
        // However accents are encoded, and wherever a sigma is; the names stay as they are.
        assert_eq!(
            folders(&["Caf\u{e9}", "Cafe\u{301}"]),
            ["Caf\u{e9}", "Cafe\u{301} (2)"]
        );
        assert_eq!(
            folders(&["ΣΑΣ", "σας", "σασ"]),
            ["ΣΑΣ", "σας (2)", "σασ (3)"]
        );
    }

    #[test]
    fn a_list_keeps_its_folder_and_never_gets_that_of_another() {
        let saved = [
            (crate_source("mine"), "Old name".to_string()),
            (crate_source("other"), "SET".to_string()),
        ];
        let lists = [
            named("mine", "Renamed"),
            named("new", "A/Set"),
            named("too", "old name"),
        ];
        assert_eq!(
            subfolders(&lists, &saved),
            ["Old name", "Set (2)", "old name (2)"]
        );
        // The other way round it is the same list's again.
        assert_eq!(subfolders(&[named("other", "A/Set")], &saved), ["SET"]);
    }

    impl Setup {
        fn new_crate(&self, parent: Option<&str>, name: &str, tracks: &[u64]) -> ExportSource {
            let id = lock(&self.library)
                .create_crate(parent, name, CrateKind::Crate)
                .unwrap();
            self.fill(&id, tracks);
            crate_source(&id)
        }

        fn create_in(&self, dest: &Path, sources: &[ExportSource]) -> CmdResult<ExportRun> {
            let activity = Activity::new("STICK".into());
            let read = || self.mounted();
            let downloads = self.dir.path().join("dl");
            create(&self.library, dest, sources, &read, &downloads, &activity)
        }

        fn planned(&self, dest: &Path, sources: &[ExportSource]) -> NewExportPlan {
            let activity = Activity::new("STICK".into());
            let lists = read_lists(&self.library, sources, &activity).unwrap();
            let volume = self.mounted().volume_of(dest);
            plan(lists, &saved_below(&self.library, dest, &volume).unwrap())
        }

        /// The folders of the saved exports, sorted.
        fn saved_folders(&self) -> Vec<String> {
            let exports = lock(&self.library).saved_exports().unwrap();
            let mut folders: Vec<_> = exports.into_iter().map(|e| e.folder).collect();
            folders.sort();
            folders
        }
    }

    fn planned_folders(plan: &NewExportPlan) -> Vec<&str> {
        plan.lists.iter().map(|l| l.subfolder.as_str()).collect()
    }

    #[test]
    fn two_crates_with_a_track_in_common_get_a_folder_each() {
        let setup = Setup::new();
        let [a, b, c] = setup.track_ids[..] else {
            panic!("three tracks")
        };
        let first = crate_source(&setup.crate_id); // "Set", with all three
        let second = setup.new_crate(None, "Warm-up", &[c]);
        let empty = setup.new_crate(None, "Empty", &[]);
        let sources = [first.clone(), second, empty, first];

        let plan = setup.planned(&setup.stick(), &sources);
        assert_eq!(planned_folders(&plan), ["Set", "Warm-up", "Empty"]);
        assert_eq!(
            plan.lists.iter().map(|l| l.track_count).collect::<Vec<_>>(),
            [3, 1, 0]
        );
        assert_eq!(
            (plan.track_count, plan.to_download, plan.unsaveable),
            (3, 3, 0)
        );

        let run = setup.create_in(&setup.stick(), &sources).unwrap();
        assert!(run.problems.is_empty());
        assert_eq!(setup.saved_folders(), ["Empty", "Set", "Warm-up"]);
        assert!(setup.stick().join("Empty").is_dir());
        // Downloaded once, copied twice.
        assert_eq!(run.track_ids, [a, b, c]);
        let src = setup.dir.path().join("c.mp3");
        std::fs::write(&src, "audio").unwrap();
        for target in run.targets_of(c) {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let copied = copy_into_existing_folder(&src, &target.dest, "c.mp3", &cancel);
            assert!(matches!(copied, Ok(Copied::New(_))));
            let id = target.export_id.as_ref().unwrap();
            lock(&setup.library)
                .record_exported_file(id, &track_id_for_soundcloud(c), "c.mp3")
                .unwrap();
        }
        assert!(setup.stick().join("Set/c.mp3").is_file());
        assert!(setup.stick().join("Warm-up/c.mp3").is_file());

        // Again: the same exports, and only what is missing.
        let run = setup.create_in(&setup.stick(), &sources).unwrap();
        assert_eq!(run.track_ids, [a, b]);
        assert_eq!(setup.saved_folders().len(), 3);
    }

    #[test]
    fn an_empty_crate_is_created_and_synced() {
        let setup = Setup::new();
        let empty = setup.new_crate(None, "Empty", &[]);
        let run = setup.create_in(&setup.stick(), &[empty]).unwrap();
        assert!(run.track_ids.is_empty());
        assert_eq!(run.complete_exports().len(), 1);
        assert!(setup.stick().join("Empty").is_dir());
    }

    #[test]
    fn choosing_other_lists_later_mixes_no_folders() {
        let setup = Setup::new();
        let [a, b, _] = setup.track_ids[..] else {
            panic!("three tracks")
        };
        let folder = |name| {
            let mut library = lock(&setup.library);
            library.create_crate(None, name, CrateKind::Folder).unwrap()
        };
        let (gigs, clubs) = (folder("Gigs"), folder("Clubs"));
        let first = setup.new_crate(Some(&gigs), "Friday", &[a]);
        let second = setup.new_crate(Some(&clubs), "Friday", &[b]);
        let stick = setup.stick();

        // Alone it is just "Friday".
        setup
            .create_in(&stick, std::slice::from_ref(&first))
            .unwrap();
        assert_eq!(setup.saved_folders(), ["Friday"]);
        // So is the other one, but that folder is taken.
        let alone = std::slice::from_ref(&second);
        assert_eq!(
            planned_folders(&setup.planned(&stick, alone)),
            ["Friday (2)"]
        );
        // Together the first keeps its folder.
        let both = [first, second];
        let plan = setup.planned(&stick, &both);
        assert_eq!(planned_folders(&plan), ["Friday", "Clubs - Friday"]);
        setup.create_in(&stick, &both).unwrap();
        assert_eq!(setup.saved_folders(), ["Clubs - Friday", "Friday"]);
        // And both do from now on, whatever is chosen.
        let plan = setup.planned(&stick, &both[1..]);
        assert_eq!(planned_folders(&plan), ["Clubs - Friday"]);
        // Another folder has its own names, below its own path.
        std::fs::create_dir(stick.join("Sub")).unwrap();
        let plan = setup.planned(&stick.join("Sub"), &both[1..]);
        assert_eq!(planned_folders(&plan), ["Friday"]);
        setup.create_in(&stick.join("Sub"), &both[1..]).unwrap();
        assert!(setup.saved_folders().contains(&"Sub/Friday".to_string()));
        let name = lock(&setup.library).saved_exports().unwrap().remove(0).name;
        assert!(name.ends_with(" › Friday"), "{name}");
    }

    #[test]
    fn a_file_in_the_way_is_a_problem_of_its_list_only() {
        let setup = Setup::new();
        let set = crate_source(&setup.crate_id);
        let other = setup.new_crate(None, "Other", &setup.track_ids[..1]);
        let in_the_way = setup.stick().join("Set");
        std::fs::write(&in_the_way, "mine").unwrap();
        let run = setup
            .create_in(&setup.stick(), &[set.clone(), other])
            .unwrap();
        assert_eq!(run.problems.len(), 1);
        assert!(run.problems[0].starts_with("Set: "), "{:?}", run.problems);
        assert_eq!(run.track_ids, setup.track_ids[..1]);
        assert_eq!(setup.saved_folders(), ["Other"]);
        assert_eq!(std::fs::read(&in_the_way).unwrap(), b"mine");
        // Alone it is the error.
        assert!(setup.create_in(&setup.stick(), &[set]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_subfolder_that_cannot_be_used_is_not_saved() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let setup = Setup::new();
        let stick = setup.stick();
        let track = &setup.track_ids[..1];
        let locked = setup.new_crate(None, "Locked", track);
        let linked = setup.new_crate(None, "Linked", track);
        let broken = setup.new_crate(None, "Broken", track);
        let good = setup.new_crate(None, "Good", track);
        let allow = |mode| {
            let permissions = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(stick.join("Locked"), permissions).unwrap();
        };
        std::fs::create_dir(stick.join("Locked")).unwrap();
        std::fs::create_dir(stick.join("Elsewhere")).unwrap();
        symlink("Elsewhere", stick.join("Linked")).unwrap();
        symlink("nowhere", stick.join("Broken")).unwrap();
        allow(0o555);
        // Root may write anywhere.
        let enforced = std::fs::write(stick.join("Locked/x"), "").is_err();

        let result = setup.create_in(&stick, &[locked, linked, broken, good]);
        allow(0o755);
        let problems = result.unwrap().problems;
        let expected = if enforced {
            vec!["Locked", "Linked", "Broken"]
        } else {
            vec!["Linked", "Broken"]
        };
        let lists: Vec<_> = problems
            .iter()
            .map(|p| p.split(':').next().unwrap())
            .collect();
        assert_eq!(lists, expected);
        if enforced {
            assert_eq!(setup.saved_folders(), ["Good"]);
        }
        let elsewhere = std::fs::read_dir(stick.join("Elsewhere")).unwrap();
        assert_eq!(elsewhere.count(), 0);
        assert!(!stick.join("nowhere").exists());
    }

    #[test]
    fn the_chosen_folder_is_never_made() {
        let setup = Setup::new();
        let dest = setup.stick().join("gone");
        let sources = [crate_source(&setup.crate_id)];
        let error = setup.create_in(&dest, &sources).unwrap_err();
        assert!(error.ends_with("doesn't exist any more."), "{error}");
        assert!(!dest.exists());
        assert!(setup.saved_folders().is_empty());
    }

    #[test]
    fn the_download_folder_is_refused_also_as_a_subfolder() {
        let setup = Setup::new();
        let set = crate_source(&setup.crate_id);
        let other = setup.new_crate(None, "Other", &setup.track_ids[..1]);
        let sources = [set, other];
        let activity = Activity::new("STICK".into());
        let read = || setup.mounted();
        let stick = setup.stick();
        let create = |downloads: &Path| {
            create(
                &setup.library,
                &stick,
                &sources,
                &read,
                downloads,
                &activity,
            )
        };
        assert!(create(&stick).is_err());
        assert!(setup.saved_folders().is_empty());
        std::fs::create_dir(stick.join("Set")).unwrap();
        let run = create(&stick.join("Set")).unwrap();
        assert_eq!(run.problems.len(), 1);
        assert_eq!(setup.saved_folders(), ["Other"]);
    }

    #[test]
    fn only_playlists_and_crates_are_exported_and_deleted_ones_left_out() {
        let setup = Setup::new();
        let set = crate_source(&setup.crate_id);
        let stick = setup.stick();
        assert!(setup.create_in(&stick, &[ExportSource::Likes]).is_err());
        assert!(setup.create_in(&stick, &[]).is_err());
        let gone = ExportSource::Playlist { id: 99 };
        assert!(
            setup
                .create_in(&stick, std::slice::from_ref(&gone))
                .is_err()
        );
        setup.create_in(&stick, &[gone, set]).unwrap();
        assert_eq!(setup.saved_folders(), ["Set"]);
    }

    #[test]
    fn a_drive_pulled_meanwhile_gets_no_folder() {
        let setup = Setup::new();
        let looks = std::cell::Cell::new(0);
        let read = || {
            looks.set(looks.get() + 1);
            // Only the look that finds the volume.
            if looks.get() == 1 {
                setup.mounted()
            } else {
                Mounts::default()
            }
        };
        let activity = Activity::new("STICK".into());
        let sources = [crate_source(&setup.crate_id)];
        let downloads = setup.dir.path().join("dl");
        let stick = setup.stick();
        let result = create(
            &setup.library,
            &stick,
            &sources,
            &read,
            &downloads,
            &activity,
        );
        assert_eq!(result.unwrap_err(), "STICK was disconnected.");
        assert!(!stick.join("Set").exists());
        assert!(setup.saved_folders().is_empty());
    }
}
