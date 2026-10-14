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

    /// The Linux layout inside `home`, ignoring the environment (for tests).
    pub fn for_home(home: &Path) -> Self {
        Self {
            config_dir: home.join(".config").join(APP_NAME),
            data_dir: home.join(".local/share").join(APP_NAME),
            cache_dir: home.join(".cache").join(APP_NAME),
            music_dir: home.join("Music"),
            home: home.to_path_buf(),
        }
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

    /// Where versions before the settings store cached SoundCloud's `client_id`.
    pub fn legacy_client_id_file(&self) -> PathBuf {
        self.cache_dir.join("client_id")
    }

    /// Profile folders of Firefox-family browsers (native and Flatpak), with the
    /// browser's name: where `scdj-session` looks for the SoundCloud login.
    pub fn firefox_profile_roots(&self) -> Vec<(&'static str, PathBuf)> {
        firefox_profile_roots(&self.home)
    }
}

/// See [`Paths::firefox_profile_roots`].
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_layout_inside_a_home() {
        let paths = Paths::for_home(Path::new("/home/dj"));
        assert_eq!(
            paths.library_file(),
            Path::new("/home/dj/.local/share/scdj/library.db")
        );
        assert_eq!(
            paths.default_download_dir(),
            Path::new("/home/dj/Music/ScDJ")
        );
        assert_eq!(
            paths.legacy_client_id_file(),
            Path::new("/home/dj/.cache/scdj/client_id")
        );
        assert_eq!(
            paths.artwork_cache_dir(),
            Path::new("/home/dj/.cache/scdj/artwork")
        );
        assert_eq!(paths.config_dir, Path::new("/home/dj/.config/scdj"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn firefox_roots_include_native_and_flatpak() {
        let roots = Paths::for_home(Path::new("/home/dj")).firefox_profile_roots();
        assert!(roots.contains(&("Firefox", PathBuf::from("/home/dj/.config/mozilla/firefox"))));
        assert!(roots.iter().any(|(b, _)| *b == "Firefox (Flatpak)"));
        assert!(roots.iter().all(|(_, p)| p.starts_with("/home/dj")));
    }

    #[test]
    fn detects_the_current_user() {
        // CI and dev machines have a home directory.
        let paths = Paths::detect().expect("a home directory");
        assert!(paths.data_dir.ends_with(APP_NAME));
        assert!(paths.library_file().ends_with("library.db"));
    }
}
