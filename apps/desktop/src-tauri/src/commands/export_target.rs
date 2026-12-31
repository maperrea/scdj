//! The folders exports copy into: making sure that nothing is written while the right drive
//! isn't there (into its empty mount point, or on another drive in its place), and that these
//! checks give up on a network share that doesn't answer. The copy itself has no time limit;
//! the user can cancel it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scdj_core::ItemError;
use scdj_platform::{COMPUTER_KEY, Mounts, Volume, file_system_id, wake};

use super::CmdResult;
use crate::state::lock;

/// How long a device may take to answer.
pub(super) const NO_ANSWER: Duration = Duration::from_secs(30);

/// What a blocking task on a device is doing, for [`responding`].
pub(super) struct Activity(Mutex<Working>);

struct Working {
    device: String,
    since: Instant,
    given_up: bool,
}

impl Activity {
    pub(super) fn new(device: String) -> Self {
        Self(Mutex::new(Working {
            device,
            since: Instant::now(),
            given_up: false,
        }))
    }

    /// The device answered, and `device` is asked next. Fails once nobody waits for the task
    /// any more: it must not go on when the device comes back later.
    pub(super) fn asking(&self, device: &str) -> CmdResult<()> {
        let mut working = lock(&self.0);
        if working.given_up {
            return Err(not_responding(&working.device));
        }
        if working.device != device {
            working.device = device.to_string();
        }
        working.since = Instant::now();
        Ok(())
    }

    /// Like [`Self::asking`] for the same device again. Belongs right before anything is
    /// written.
    pub(super) fn answered(&self) -> CmdResult<()> {
        let device = lock(&self.0).device.clone();
        self.asking(&device)
    }

    /// The error, if the device hasn't answered for `limit`; the task is given up then.
    pub(super) fn give_up_after(&self, limit: Duration) -> Option<String> {
        let mut working = lock(&self.0);
        working.given_up = working.since.elapsed() >= limit;
        working.given_up.then(|| not_responding(&working.device))
    }
}

fn not_responding(device: &str) -> String {
    format!("{device} isn't responding.")
}

/// Runs blocking `work` on a device (named `device`, until the work says otherwise) and waits
/// for it, but not when the device stops answering for `limit`: a dead network share blocks
/// its thread for as long as it likes. Many slow answers are fine.
pub(super) async fn responding<T: Send + 'static>(
    limit: Duration,
    device: String,
    work: impl FnOnce(&Activity) -> T + Send + 'static,
) -> CmdResult<T> {
    let activity = Arc::new(Activity::new(device));
    let watched = activity.clone();
    let mut task = tauri::async_runtime::spawn_blocking(move || work(&watched));
    loop {
        match tokio::time::timeout(limit / 30, &mut task).await {
            Ok(done) => return done.map_err(|e| format!("Checking the folder crashed ({e})")),
            Err(_) => {
                if let Some(reason) = activity.give_up_after(limit) {
                    return Err(reason);
                }
            }
        }
    }
}

/// A path for comparing folders: resolved if it exists, else made absolute.
pub(super) fn resolved(path: &Path) -> PathBuf {
    path.canonicalize()
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

pub(super) fn missing_folder(folder: &Path) -> String {
    format!("{} doesn't exist any more.", folder.display())
}

/// Makes sure the folder is there and can be written to, before anything is downloaded.
/// Never makes it.
pub(super) fn check_writable(dest: &Path, activity: &Activity) -> CmdResult<()> {
    activity.answered()?;
    if !dest.is_dir() {
        return Err(missing_folder(dest));
    }
    activity.answered()?;
    let file = dest.join(format!(".scdj-write-test-{}", std::process::id()));
    std::fs::write(&file, b"")
        .and_then(|()| std::fs::remove_file(&file))
        .map_err(|e| format!("Can't write to {}: {e}", dest.display()))
}

/// A folder an export copies into.
#[derive(Debug)]
pub(super) struct Target {
    /// With its links resolved.
    pub(super) dest: PathBuf,
    /// The saved export that remembers the copies made here.
    pub(super) export_id: Option<String>,
    /// The volume the folder is on ([`Volume::key`]) and what it's called.
    pub(super) volume_key: String,
    pub(super) volume_name: String,
    /// What the folder is called there ([`Volume::folder_of`]).
    folder: PathBuf,
    /// The file system the folder is on ([`file_system_id`]). Another one there means that
    /// the drive is gone.
    file_system: AtomicU64,
}

impl Target {
    /// `dest` must be on `volume` now, which the caller checked.
    pub(super) fn new(
        dest: PathBuf,
        volume: &Volume,
        export_id: Option<String>,
    ) -> CmdResult<Self> {
        let folder = volume
            .folder_of(&dest)
            .ok_or_else(|| format!("{} isn't on {}.", dest.display(), volume.name))?;
        let file_system = file_system_id(&dest).map_err(|_| missing_folder(&dest))?;
        Ok(Self {
            export_id,
            volume_key: volume.key.clone(),
            volume_name: volume.name.clone(),
            folder,
            file_system: AtomicU64::new(file_system),
            dest,
        })
    }

    fn on_computer(&self) -> bool {
        self.volume_key == COMPUTER_KEY
    }

    /// Whether the mount table has the folder's volume at `dest`.
    pub(super) fn is_mounted(&self, mounts: &Mounts) -> bool {
        mounts
            .places(&self.volume_key, &self.folder)
            .any(|place| place == self.dest)
    }

    /// Whether `dest` is still the folder on its own file system. Touches it: blocking.
    pub(super) fn is_there(&self) -> bool {
        let Ok(now) = file_system_id(&self.dest) else {
            return false;
        };
        if now == self.file_system.load(Ordering::Relaxed) {
            return true;
        }
        // An automounted share may have been unmounted and mounted again, which can change
        // the number. This computer's disks have no key to tell them by.
        let mounts = Mounts::read();
        let same = !self.on_computer()
            && mounts.volume_of(&self.dest).key == self.volume_key
            && self.is_mounted(&mounts);
        if same {
            self.file_system.store(now, Ordering::Relaxed);
        }
        same
    }

    /// Stops the export once the folder's drive isn't mounted there any more: the other
    /// tracks would be downloaded for nothing.
    pub(super) async fn check_connected(self: &Arc<Self>) -> Result<(), ItemError> {
        if self.on_computer() || self.is_mounted(&Mounts::read()) {
            return Ok(());
        }
        // An automounted share goes away while it isn't used; asking for it brings it back.
        let target = self.clone();
        let back = responding(NO_ANSWER, self.volume_name.clone(), move |_| {
            wake(&target.dest);
            target.is_mounted(&Mounts::read()) && target.is_there()
        });
        match back.await {
            Ok(true) => Ok(()),
            Ok(false) => Err(self.gone()),
            Err(reason) => Err(ItemError::Stop(reason)),
        }
    }

    /// The folder or its drive is gone.
    pub(super) fn gone(&self) -> ItemError {
        ItemError::Stop(if !self.on_computer() {
            format!("{} was disconnected.", self.volume_name)
        } else if self.dest.is_dir() {
            format!("The disk of {} was disconnected.", self.dest.display())
        } else {
            missing_folder(&self.dest)
        })
    }

    /// There is no room left. This computer can have several disks, so it isn't said to be
    /// full.
    pub(super) fn full(&self) -> ItemError {
        ItemError::Stop(if self.on_computer() {
            format!("The disk of {} is full.", self.dest.display())
        } else {
            format!("{} is full.", self.volume_name)
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use scdj_platform::VolumeKind;

    use super::*;

    pub(in crate::commands) fn volume(kind: VolumeKind, mount_point: &Path) -> Volume {
        let (key, name) = match kind {
            VolumeKind::Computer => (COMPUTER_KEY, "This computer"),
            VolumeKind::Removable => ("uuid:1", "STICK"),
            VolumeKind::Network => ("net://nas/music", "//nas/music"),
        };
        Volume {
            key: key.into(),
            name: name.into(),
            kind,
            mount_point: mount_point.into(),
            root: "/".into(),
        }
    }

    fn stop(reason: String) -> ItemError {
        ItemError::Stop(reason)
    }

    #[test]
    fn a_drive_that_is_not_mounted_stops_the_export() {
        let dir = tempfile::tempdir().unwrap();
        let stick = volume(VolumeKind::Removable, dir.path());
        let target = Arc::new(Target::new(dir.path().into(), &stick, None).unwrap());
        // The folder is still there, like an empty mount point.
        assert!(!target.is_mounted(&Mounts::read()));
        let checked = tauri::async_runtime::block_on(target.check_connected());
        assert_eq!(checked, Err(stop("STICK was disconnected.".into())));
        assert_eq!(target.full(), stop("STICK is full.".into()));

        let mounted = |root: &str| Mounts {
            volumes: vec![Volume {
                root: root.into(),
                ..stick.clone()
            }],
            ..Mounts::default()
        };
        assert!(target.is_mounted(&mounted("/")));
        // Another part of the drive in the same place.
        assert!(!target.is_mounted(&mounted("/other")));
    }

    #[test]
    fn another_file_system_or_no_folder_is_not_the_target() {
        let dir = tempfile::tempdir().unwrap();
        for kind in [VolumeKind::Computer, VolumeKind::Removable] {
            let dest = dir.path().join("Set");
            std::fs::create_dir(&dest).unwrap();
            let target = Target::new(dest.clone(), &volume(kind, dir.path()), None).unwrap();
            assert!(target.is_there());
            let id = target.file_system.fetch_add(1, Ordering::Relaxed);
            assert!(!target.is_there(), "{kind:?}");
            target.file_system.store(id, Ordering::Relaxed);
            std::fs::remove_dir(&dest).unwrap();
            assert!(!target.is_there());
            assert!(!dest.exists());
        }
    }

    #[test]
    fn on_this_computer_the_folder_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().to_path_buf();
        let computer = volume(VolumeKind::Computer, Path::new("/"));
        let target = Target::new(dest.clone(), &computer, None).unwrap();
        let shown = dest.display();
        assert_eq!(target.full(), stop(format!("The disk of {shown} is full.")));
        let gone = format!("The disk of {shown} was disconnected.");
        assert_eq!(target.gone(), stop(gone));
        drop(dir);
        assert_eq!(target.gone(), stop(missing_folder(&dest)));
        assert!(Target::new(dest, &computer, None).is_err());
    }

    #[test]
    fn a_missing_folder_is_not_made() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("gone");
        let activity = Activity::new("A".into());
        assert_eq!(check_writable(&dest, &activity), Err(missing_folder(&dest)));
        assert!(!dest.exists());
        check_writable(dir.path(), &activity).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_device_that_does_not_answer_is_named_and_given_up() {
        let limit = Duration::from_millis(300);
        let (resume, blocked) = std::sync::mpsc::channel::<()>();
        let (tell, told) = std::sync::mpsc::channel();
        let result = tauri::async_runtime::block_on(responding(limit, "A".into(), move |on| {
            on.asking("NAS").unwrap();
            blocked.recv().unwrap();
            // Back too late.
            tell.send(on.asking("NAS")).unwrap();
        }));
        let error = "NAS isn't responding.".to_string();
        assert_eq!(result, Err(error.clone()));
        resume.send(()).unwrap();
        assert_eq!(told.recv().unwrap(), Err(error));

        // Slow in all, but always answering.
        let result = tauri::async_runtime::block_on(responding(limit, "A".into(), |on| {
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(60));
                on.asking("A").unwrap();
            }
            7
        }));
        assert_eq!(result, Ok(7));
    }
}
