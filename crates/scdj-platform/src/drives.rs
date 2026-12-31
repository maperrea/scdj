//! Which drive a folder is on: this computer, a removable drive (USB stick, SD card) or a
//! network share, and which of the last two are connected now.
//!
//! Linux only for now, from `/proc/self/mountinfo`, `/sys/class/block` and the links in
//! `/dev/disk`. Where these don't exist, everything is on this computer.

use std::path::{Path, PathBuf};

/// The key of [`VolumeKind::Computer`], which is always connected.
pub const COMPUTER_KEY: &str = "computer";

/// File systems whose mount source is a share on another machine.
const NETWORK_TYPES: &[&str] = &[
    "cifs",
    "smb3",
    "nfs",
    "nfs4",
    "fuse.sshfs",
    "fuse.rclone",
    "davfs",
];

/// How deep device-mapper layers (LUKS on LVM on …) are followed.
const MAX_LAYERS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeKind {
    /// Every disk built into this machine.
    Computer,
    Removable,
    Network,
}

/// A place files can be on, where it is mounted now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Recognizes it the next time it is connected: `uuid:<file system UUID>`,
    /// `mount:<mount point>` for a drive without one, `net:<share>`, or [`COMPUTER_KEY`].
    pub key: String,
    /// For people: the drive's label or model, or the share.
    pub name: String,
    pub kind: VolumeKind,
    pub mount_point: PathBuf,
    /// The folder of the file system that shows at the mount point: `/`, or below it for a
    /// btrfs subvolume or a bind mount.
    pub root: PathBuf,
}

impl Volume {
    fn computer(mount_point: PathBuf, root: PathBuf) -> Self {
        Self {
            key: COMPUTER_KEY.into(),
            name: "This computer".into(),
            kind: VolumeKind::Computer,
            mount_point,
            root,
        }
    }

    /// The folder `path` (with its links resolved) as it is called on the volume, however
    /// that is mounted: relative to the root of the file system, but absolute on this
    /// computer. `None` if it isn't below the mount point.
    pub fn folder_of(&self, path: &Path) -> Option<PathBuf> {
        if self.kind == VolumeKind::Computer {
            return Some(path.to_path_buf());
        }
        let folder = join(&self.root, path.strip_prefix(&self.mount_point).ok()?);
        Some(folder.strip_prefix("/").unwrap_or(&folder).to_path_buf())
    }

    /// Where a folder ([`Self::folder_of`]) is in this mount; `None` if the mount doesn't
    /// show that part of the file system.
    pub fn path_of(&self, folder: &Path) -> Option<PathBuf> {
        if self.kind == VolumeKind::Computer {
            return Some(Path::new("/").join(folder));
        }
        let folder = Path::new("/").join(folder);
        Some(join(
            &self.mount_point,
            folder.strip_prefix(&self.root).ok()?,
        ))
    }
}

/// Like [`Path::join`], but an empty path adds no trailing slash.
fn join(base: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() {
        base.to_path_buf()
    } else {
        base.join(rest)
    }
}

/// What is mounted at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mounts {
    /// Every mount, this computer's own included.
    pub volumes: Vec<Volume>,
    /// Mount points of automounted file systems that aren't mounted now: accessing one
    /// ([`wake`]) mounts it.
    pub idle: Vec<PathBuf>,
}

impl Mounts {
    /// Reads the mount table. Never touches the mount points themselves: a network share
    /// that is gone would hang.
    pub fn read() -> Self {
        System::current().mounts()
    }

    /// The removable drives and network shares.
    pub fn devices(&self) -> impl Iterator<Item = &Volume> {
        let volumes = self.volumes.iter();
        volumes.filter(|v| v.kind != VolumeKind::Computer)
    }

    /// The volume a path is (or would be created) on. Resolves its links, so it touches the
    /// file system.
    pub fn volume_of(&self, path: &Path) -> Volume {
        self.volume_at(&canonical(path))
    }

    /// Like [`Self::volume_of`] without touching the file system; `path` must have its links
    /// resolved.
    pub fn volume_at(&self, path: &Path) -> Volume {
        self.volumes
            .iter()
            .filter(|v| path.starts_with(&v.mount_point))
            .max_by_key(|v| v.mount_point.components().count())
            .cloned()
            .unwrap_or_else(|| Volume::computer("/".into(), "/".into()))
    }

    /// Where a folder ([`Volume::folder_of`]) of a volume is now: once per mount that shows
    /// it. They all lead to the same folder. None if the volume isn't mounted, or only other
    /// parts of it are.
    pub fn places<'a>(
        &'a self,
        volume_key: &'a str,
        folder: &'a Path,
    ) -> impl Iterator<Item = PathBuf> + 'a {
        let computer = (volume_key == COMPUTER_KEY).then(|| Path::new("/").join(folder));
        let mounted = self
            .devices()
            .filter(move |v| v.key == volume_key)
            .filter_map(move |v| v.path_of(folder));
        computer.into_iter().chain(mounted)
    }

    /// The first of [`Self::places`].
    pub fn resolve(&self, volume_key: &str, folder: &Path) -> Option<PathBuf> {
        self.places(volume_key, folder).next()
    }
}

/// Accesses a folder, which mounts an automounted file system it is on. Can hang while a
/// network share doesn't answer.
pub fn wake(path: &Path) {
    // Opened, not just looked at: that wouldn't mount one at `path` itself.
    let _ = std::fs::read_dir(path);
}

/// Tells mounted file systems apart (the device number), to notice when another one is at a
/// path. Not a lasting id: it can change when the same one is mounted again.
pub fn file_system_id(path: &Path) -> std::io::Result<u64> {
    let meta = std::fs::metadata(path)?;
    #[cfg(unix)]
    return Ok(std::os::unix::fs::MetadataExt::dev(&meta));
    #[cfg(not(unix))]
    {
        let _ = meta;
        Ok(0)
    }
}

/// One line of `mountinfo`.
#[derive(Debug, PartialEq, Eq)]
struct Mount {
    root: PathBuf,
    mount_point: PathBuf,
    fs_type: String,
    source: String,
}

/// What the kernel and udev say about the drives (tests bring their own).
struct System {
    table: Vec<Mount>,
    sys: PathBuf,
    dev: PathBuf,
}

impl System {
    fn current() -> Self {
        let mountinfo = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
        Self::new(&String::from_utf8_lossy(&mountinfo), "/sys", "/dev")
    }

    fn new(mountinfo: &str, sys: impl Into<PathBuf>, dev: impl Into<PathBuf>) -> Self {
        Self {
            table: parse_mountinfo(mountinfo),
            sys: sys.into(),
            dev: dev.into(),
        }
    }

    fn mounts(&self) -> Mounts {
        let idle = self.table.iter().filter(|m| m.fs_type == "autofs");
        Mounts {
            idle: idle.map(|m| m.mount_point.clone()).collect(),
            volumes: self.table.iter().map(|m| self.classify(m)).collect(),
        }
    }

    fn classify(&self, mount: &Mount) -> Volume {
        if NETWORK_TYPES.contains(&mount.fs_type.as_str()) {
            return Volume {
                key: format!("net:{}", mount.source),
                name: mount.source.clone(),
                kind: VolumeKind::Network,
                mount_point: mount.mount_point.clone(),
                root: mount.root.clone(),
            };
        }
        self.removable(mount)
            .unwrap_or_else(|| Volume::computer(mount.mount_point.clone(), mount.root.clone()))
    }

    /// The volume of a mount on a removable drive.
    fn removable(&self, mount: &Mount) -> Option<Volume> {
        // By the source, not the device number: btrfs mounts have an anonymous one.
        let node = self
            .dev
            .join(mount.source.strip_prefix("/dev/")?)
            .canonicalize()
            .ok()?;
        let block = node.strip_prefix(self.dev.canonicalize().ok()?).ok()?;
        // `/dev/cciss/c0d0` is `cciss!c0d0` in sysfs.
        let block = block.to_str()?.replace('/', "!");
        let disk = self
            .disks(&block, MAX_LAYERS)
            .into_iter()
            .find(|disk| is_removable(disk))?;
        let key = match self.link_name("by-uuid", &node) {
            Some(uuid) => format!("uuid:{uuid}"),
            None => format!("mount:{}", mount.mount_point.display()),
        };
        let name = self
            .link_name("by-label", &node)
            .map(|label| decode_escapes(&label, "\\x", 2, 16))
            .filter(|label| !label.trim().is_empty())
            .or_else(|| model(&disk))
            .unwrap_or_else(|| "USB drive".into());
        Some(Volume {
            key,
            name,
            kind: VolumeKind::Removable,
            mount_point: mount.mount_point.clone(),
            root: mount.root.clone(),
        })
    }

    /// The sysfs folders of the whole disks a block device is on: its own, or that of a
    /// partition's disk; for device-mapper ones (LUKS, LVM) those of the devices below.
    fn disks(&self, block: &str, layers: usize) -> Vec<PathBuf> {
        let Ok(device) = self.sys.join("class/block").join(block).canonicalize() else {
            return Vec::new();
        };
        let below: Vec<String> = file_names(&device.join("slaves"));
        if !below.is_empty() && layers > 0 {
            return below
                .iter()
                .flat_map(|slave| self.disks(slave, layers - 1))
                .collect();
        }
        if device.join("partition").exists() {
            return device.parent().map(Path::to_path_buf).into_iter().collect();
        }
        vec![device]
    }

    /// The name of the link in `/dev/disk/<folder>` that leads to the device `node`.
    fn link_name(&self, folder: &str, node: &Path) -> Option<String> {
        let folder = self.dev.join("disk").join(folder);
        file_names(&folder)
            .into_iter()
            .find(|name| folder.join(name).canonicalize().is_ok_and(|to| to == node))
    }
}

/// The names in a folder, sorted (none if it can't be read).
fn file_names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// A trimmed sysfs attribute, if it is there and not empty.
fn attribute(path: PathBuf) -> Option<String> {
    let value = std::fs::read_to_string(path).ok()?;
    Some(value.trim().to_string()).filter(|v| !v.is_empty())
}

/// Whether a disk (its sysfs folder) can be unplugged. External hard disks don't say they
/// are removable, so anything on USB counts; an SD card is told from built-in eMMC by its
/// type.
fn is_removable(disk: &Path) -> bool {
    let on_usb = disk.components().any(|c| {
        let bus = c.as_os_str().to_str().and_then(|c| c.strip_prefix("usb"));
        bus.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    });
    let on_mmc = disk.components().any(|c| c.as_os_str() == "mmc_host");
    on_usb
        || attribute(disk.join("removable")).as_deref() == Some("1")
        || (on_mmc && attribute(disk.join("device/type")).as_deref() == Some("SD"))
}

/// "SanDisk Ultra".
fn model(disk: &Path) -> Option<String> {
    let parts: Vec<String> = ["vendor", "model"]
        .iter()
        .filter_map(|name| attribute(disk.join("device").join(name)))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The path with its links resolved, as far as it exists.
fn canonical(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for existing in path.ancestors() {
        if let Ok(resolved) = existing.canonicalize() {
            return match path.strip_prefix(existing) {
                Ok(rest) if !rest.as_os_str().is_empty() => resolved.join(rest),
                _ => resolved,
            };
        }
    }
    path
}

/// The mounts of a `mountinfo` file. Of several on the same mount point only the last one
/// is kept: it hides the others.
fn parse_mountinfo(text: &str) -> Vec<Mount> {
    let mut mounts: Vec<Mount> = Vec::new();
    for mount in text.lines().filter_map(parse_mount) {
        mounts.retain(|m| m.mount_point != mount.mount_point);
        mounts.push(mount);
    }
    mounts
}

/// `36 35 98:0 /root /mount/point options [optional…] - type source super-options`.
fn parse_mount(line: &str) -> Option<Mount> {
    let (mount, file_system) = line.split_once(" - ")?;
    let mut mount = mount.split(' ').skip(3);
    let mut file_system = file_system.split(' ');
    let unescape = |field: &str| decode_escapes(field, "\\", 3, 8);
    Some(Mount {
        root: PathBuf::from(unescape(mount.next()?)),
        mount_point: PathBuf::from(unescape(mount.next()?)),
        fs_type: file_system.next()?.to_string(),
        source: unescape(file_system.next()?),
    })
}

/// Decodes bytes written as `prefix` and `digits` digits: `\040` in `mountinfo`, `\x20` in
/// udev's links.
fn decode_escapes(text: &str, prefix: &str, digits: usize, radix: u32) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        out.extend_from_slice(&rest.as_bytes()[..at]);
        let after = &rest[at + prefix.len()..];
        let byte = after
            .get(..digits)
            .and_then(|code| u8::from_str_radix(code, radix).ok());
        match byte {
            Some(byte) => {
                out.push(byte);
                rest = &after[digits..];
            }
            None => {
                out.extend_from_slice(prefix.as_bytes());
                rest = after;
            }
        }
    }
    out.extend_from_slice(rest.as_bytes());
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    /// A made-up /sys and /dev in a temporary folder.
    struct Machine(tempfile::TempDir);

    impl Machine {
        /// An internal NVMe disk, a USB stick `sdb` (label "MY STICK"), a USB disk `sdc`
        /// with a LUKS partition opened as `dm-0`, and an SD card and eMMC.
        fn new() -> Self {
            let machine = Self(tempfile::tempdir().unwrap());
            machine.disk("pci0/nvme/nvme0", "nvme0n1", &["nvme0n1p1"], "0");
            machine.disk("pci0/usb1/1-2/host6", "sdb", &["sdb1"], "1");
            machine.disk("pci0/usb2/2-1/host7", "sdc", &["sdc1"], "0");
            machine.disk("virtual/block", "dm-0", &[], "0");
            machine.disk("mmc_host/mmc0/mmc0:1", "mmcblk0", &["mmcblk0p1"], "0");
            machine.disk("mmc_host/mmc1/mmc1:1", "mmcblk1", &["mmcblk1p1"], "0");
            machine.write(
                "sys/devices/mmc_host/mmc0/mmc0:1/mmcblk0/device/type",
                "SD\n",
            );
            machine.write(
                "sys/devices/mmc_host/mmc1/mmc1:1/mmcblk1/device/type",
                "MMC\n",
            );
            let usb_disk = "sys/devices/pci0/usb2/2-1/host7/sdc/device";
            machine.write(&format!("{usb_disk}/vendor"), "WD      \n");
            machine.write(&format!("{usb_disk}/model"), "Elements 25A2   \n");
            machine.write("sys/devices/virtual/block/dm-0/slaves/sdc1", "");
            machine.link("../dm-0", "dev/mapper/luks-1");
            machine.link("../../nvme0n1p1", "dev/disk/by-uuid/aaaa");
            machine.link("../../sdb1", "dev/disk/by-uuid/1234-ABCD");
            machine.link("../../sdc1", "dev/disk/by-uuid/outer");
            machine.link("../../dm-0", "dev/disk/by-uuid/inner");
            machine.link("../../sdb1", "dev/disk/by-label/MY\\x20STICK");
            machine
        }

        fn write(&self, path: &str, content: &str) {
            let path = self.0.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn link(&self, to: &str, at: &str) {
            let at = self.0.path().join(at);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            symlink(to, at).unwrap();
        }

        fn disk(&self, bus: &str, name: &str, partitions: &[&str], removable: &str) {
            let disk = format!("devices/{bus}/{name}");
            self.write(&format!("sys/{disk}/removable"), removable);
            self.write(&format!("dev/{name}"), "");
            self.link(&format!("../../{disk}"), &format!("sys/class/block/{name}"));
            for part in partitions {
                self.write(&format!("sys/{disk}/{part}/partition"), "1");
                self.write(&format!("dev/{part}"), "");
                let at = format!("sys/class/block/{part}");
                self.link(&format!("../../{disk}/{part}"), &at);
            }
        }

        fn mounts(&self, mounts: &[(&str, &str, &str)]) -> Mounts {
            let whole: Vec<_> = mounts.iter().map(|&(at, t, s)| ("/", at, t, s)).collect();
            self.mounts_of(&whole)
        }

        /// (root, mount point, type, source).
        fn mounts_of(&self, mounts: &[(&str, &str, &str, &str)]) -> Mounts {
            let mut text = String::from("this line is broken\n");
            for (root, mount_point, fs_type, source) in mounts {
                text += &format!(
                    "42 1 0:35 {root} {mount_point} rw,noatime shared:1 - {fs_type} {source} rw\n"
                );
            }
            let (sys, dev) = (self.0.path().join("sys"), self.0.path().join("dev"));
            System::new(&text, sys, dev).mounts()
        }
    }

    fn found(volume: &Volume) -> (&str, &str, VolumeKind) {
        (&volume.key, &volume.name, volume.kind)
    }

    #[test]
    fn tells_removable_drives_and_shares_from_this_computer() {
        use VolumeKind::{Network, Removable};
        let machine = Machine::new();
        let mounts = machine.mounts(&[
            ("/", "btrfs", "/dev/nvme0n1p1"),
            ("/proc", "proc", "proc"),
            ("/tmp", "tmpfs", "tmpfs"),
            ("/run/media/me/MY\\040STICK", "vfat", "/dev/sdb1"),
            ("/mnt/luks", "ext4", "/dev/mapper/luks-1"),
            ("/mnt/sd", "exfat", "/dev/mmcblk0p1"),
            ("/mnt/emmc", "ext4", "/dev/mmcblk1p1"),
            ("/mnt/gone", "vfat", "/dev/sdz1"),
            ("/mnt/nas", "cifs", "//nas/My\\040Music"),
        ]);
        let volumes: Vec<&Volume> = mounts.devices().collect();
        assert_eq!(
            volumes.iter().map(|v| found(v)).collect::<Vec<_>>(),
            [
                ("uuid:1234-ABCD", "MY STICK", Removable),
                // The file system inside the LUKS container, on the disk it is on.
                ("uuid:inner", "WD Elements 25A2", Removable),
                ("mount:/mnt/sd", "USB drive", Removable),
                ("net://nas/My Music", "//nas/My Music", Network),
            ]
        );
        assert_eq!(volumes[0].mount_point, Path::new("/run/media/me/MY STICK"));
        for path in ["/home/me", "/mnt/emmc/x", "/mnt/gone/x"] {
            assert_eq!(mounts.volume_of(Path::new(path)).key, COMPUTER_KEY);
        }
    }

    #[test]
    fn a_path_belongs_to_the_longest_mount_point_and_the_last_mount_on_it() {
        let machine = Machine::new();
        let mounts = machine.mounts(&[
            ("/", "btrfs", "/dev/nvme0n1p1"),
            ("/no-such/stick", "autofs", "systemd-1"),
            ("/no-such/stick", "vfat", "/dev/sdb1"),
            ("/no-such/stick/nas", "nfs4", "nas:/music"),
        ]);
        let key = |path: &str| mounts.volume_of(Path::new(path)).key;
        assert_eq!(key("/no-such/stick"), "uuid:1234-ABCD");
        assert_eq!(key("/no-such/stick/Music/New"), "uuid:1234-ABCD");
        assert_eq!(key("/no-such/stick/nas/x"), "net:nas:/music");
        // Whole path components, not just the same beginning.
        assert_eq!(key("/no-such/stick2"), COMPUTER_KEY);
        assert_eq!(mounts.devices().count(), 2);
        assert!(mounts.idle.is_empty());
        // Hidden by a later mount on the same place.
        let mounts = machine.mounts(&[
            ("/no-such/stick", "vfat", "/dev/sdb1"),
            ("/no-such/stick", "tmpfs", "tmpfs"),
        ]);
        assert_eq!(mounts.devices().count(), 0);
    }

    #[test]
    fn links_in_a_path_are_followed() {
        let machine = Machine::new();
        let root = machine.0.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("stick")).unwrap();
        symlink("stick", root.join("link")).unwrap();
        let mount_point = root.join("stick");
        let mounts = machine.mounts(&[(mount_point.to_str().unwrap(), "vfat", "/dev/sdb1")]);
        let volume = mounts.volume_of(&root.join("link/new/folder"));
        assert_eq!(volume.key, "uuid:1234-ABCD");
    }

    #[test]
    fn without_mount_information_everything_is_on_this_computer() {
        let mounts = System::new("", "/no-such", "/no-such").mounts();
        assert_eq!(mounts, Mounts::default());
        assert_eq!(mounts.volume_of(Path::new("/x")).key, COMPUTER_KEY);
    }

    #[test]
    fn decodes_escapes_and_leaves_what_is_none() {
        let mount = |text: &str| decode_escapes(text, "\\", 3, 8);
        assert_eq!(mount("a\\040b\\134c"), "a b\\c");
        assert_eq!(mount("a\\04"), "a\\04");
        assert_eq!(mount("a\\é9"), "a\\é9");
        assert_eq!(decode_escapes("\\xc3\\xa9", "\\x", 2, 16), "é");
    }

    #[test]
    fn a_folder_is_found_wherever_its_part_of_the_volume_is_mounted() {
        let machine = Machine::new();
        let stick = |mounts: &[(&str, &str)]| {
            let mounts: Vec<_> = mounts
                .iter()
                .map(|&(root, at)| (root, at, "btrfs", "/dev/sdb1"))
                .collect();
            machine.mounts_of(&mounts)
        };
        let key = "uuid:1234-ABCD";
        let saved = |mounts: &Mounts, path: &str| {
            let volume = mounts.volume_at(Path::new(path));
            assert_eq!(volume.key, key);
            volume.folder_of(Path::new(path)).unwrap()
        };
        let found = |mounts: &Mounts, folder: &Path| mounts.resolve(key, folder);

        // Another subvolume of the same drive isn't the folder.
        let folder = saved(&stick(&[("/@music", "/mnt/music")]), "/mnt/music/Set");
        assert_eq!(folder, Path::new("@music/Set"));
        assert_eq!(found(&stick(&[("/@backup", "/mnt/backup")]), &folder), None);
        // Whole names only.
        assert_eq!(found(&stick(&[("/@mus", "/mnt/mus")]), &folder), None);
        let both = stick(&[("/@backup", "/mnt/backup"), ("/@music", "/other")]);
        assert_eq!(found(&both, &folder), Some("/other/Set".into()));

        // Saved through a bind mount that is gone.
        let bind = stick(&[("/", "/mnt/STICK"), ("/Music", "/home/me/Music")]);
        let folder = saved(&bind, "/home/me/Music/Set");
        assert_eq!(folder, Path::new("Music/Set"));
        let plain = stick(&[("/", "/mnt/STICK")]);
        assert_eq!(found(&plain, &folder), Some("/mnt/STICK/Music/Set".into()));
        let places: Vec<_> = bind.places(key, &folder).collect();
        let expected = ["/mnt/STICK/Music/Set", "/home/me/Music/Set"];
        assert_eq!(places, expected.map(PathBuf::from));

        // The top folder, without a trailing slash.
        let folder = saved(&plain, "/mnt/STICK");
        assert_eq!(folder, Path::new(""));
        let top = found(&plain, &folder).unwrap();
        assert_eq!(top.as_os_str(), "/mnt/STICK");

        assert_eq!(found(&Mounts::default(), &folder), None);
        let computer = Mounts::default().resolve(COMPUTER_KEY, Path::new("/x/y"));
        assert_eq!(computer, Some("/x/y".into()));
    }

    #[test]
    fn an_automounted_share_is_idle_until_it_is_mounted() {
        let machine = Machine::new();
        let autofs = ("/mnt/nas", "autofs", "systemd-1");
        let mounts = machine.mounts(&[autofs]);
        assert_eq!(mounts.idle, [Path::new("/mnt/nas")]);
        assert_eq!(mounts.devices().count(), 0);
        let mounts = machine.mounts(&[autofs, ("/mnt/nas", "cifs", "//nas/music")]);
        assert!(mounts.idle.is_empty());
        assert_eq!(mounts.devices().count(), 1);
    }

    #[test]
    fn this_computers_folders_know_which_disk_they_are_on() {
        let machine = Machine::new();
        let mounts = machine.mounts_of(&[
            ("/@", "/", "btrfs", "/dev/nvme0n1p1"),
            ("/", "/mnt/data", "ext4", "/dev/sda1"),
        ]);
        let path = Path::new("/mnt/data/Set");
        let volume = mounts.volume_at(path);
        assert_eq!(volume.kind, VolumeKind::Computer);
        assert_eq!(volume.mount_point, Path::new("/mnt/data"));
        assert_eq!(volume.folder_of(path).unwrap(), path);
    }
}
