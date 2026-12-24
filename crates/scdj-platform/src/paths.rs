//! Where ScDJ keeps its files. On Linux these follow the XDG base directories:
//! config in `~/.config/scdj`, data in `~/.local/share/scdj`, cache in `~/.cache/scdj`.

use std::path::{Path, PathBuf};

const APP_NAME: &str = "scdj";

/// The folders ScDJ uses on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    /// Settings that aren't in the library, e.g. the session-token fallback file.
    pub config_dir: PathBuf,
    /// The library database.
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    /// The user's music folder (XDG `MUSIC` dir, or `~/Music`).
    pub music_dir: PathBuf,
}

impl Paths {
    /// The folders of the current user, or `None` if there's no home directory.
    pub fn detect() -> Option<Self> {
        let base = directories::BaseDirs::new()?;
        let project = directories::ProjectDirs::from("", "", APP_NAME)?;
        let home = base.home_dir().to_path_buf();
        let music_dir = directories::UserDirs::new()
            .and_then(|u| u.audio_dir().map(Path::to_path_buf))
            .unwrap_or_else(|| home.join("Music"));
        Some(Self {
            config_dir: project.config_dir().to_path_buf(),
            data_dir: project.data_dir().to_path_buf(),
            cache_dir: project.cache_dir().to_path_buf(),
            music_dir,
            home,
        })
    }

    /// The library database: `~/.local/share/scdj/library.db`.
    pub fn library_file(&self) -> PathBuf {
        self.data_dir.join("library.db")
    }

    /// Where downloads go unless the user chose a folder: `~/Music/ScDJ`.
    pub fn default_download_dir(&self) -> PathBuf {
        self.music_dir.join("ScDJ")
    }

    /// Cached SoundCloud artwork and avatars: `~/.cache/scdj/artwork`.
    pub fn artwork_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("artwork")
    }

    /// Cached SoundCloud waveform data: `~/.cache/scdj/waveforms`.
    pub fn waveform_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("waveforms")
    }
}

/// Profile folders of Firefox-family browsers (native and Flatpak) in `home`, with the
/// browser's name: where `scdj-session` looks for the SoundCloud login.
pub fn firefox_profile_roots(home: &Path) -> Vec<(&'static str, PathBuf)> {
    #[cfg(target_os = "linux")]
    const ROOTS: &[(&str, &str)] = &[
        ("Firefox", ".config/mozilla/firefox"),
        ("Firefox", ".mozilla/firefox"),
        (
            "Firefox (Flatpak)",
            ".var/app/org.mozilla.firefox/config/mozilla/firefox",
        ),
        (
            "Firefox (Flatpak)",
            ".var/app/org.mozilla.firefox/.mozilla/firefox",
        ),
        ("LibreWolf", ".librewolf"),
        ("LibreWolf", ".config/librewolf/librewolf"),
        (
            "LibreWolf (Flatpak)",
            ".var/app/io.gitlab.librewolf-community/.librewolf",
        ),
        ("Waterfox", ".waterfox"),
        (
            "Waterfox (Flatpak)",
            ".var/app/net.waterfox.waterfox/.waterfox",
        ),
        ("Floorp", ".floorp"),
        ("Zen", ".zen"),
        ("Cachy Browser", ".cachy"),
    ];
    // macOS (~/Library/Application Support/Firefox/Profiles) and Windows
    // (%APPDATA%\Mozilla\Firefox\Profiles) come in Phase 13.
    #[cfg(not(target_os = "linux"))]
    const ROOTS: &[(&str, &str)] = &[];

    ROOTS
        .iter()
        .map(|(browser, relative)| (*browser, home.join(relative)))
        .collect()
}
