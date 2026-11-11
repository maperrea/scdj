//! Settings, stored in the library database (`setting` table).
//!
//! Two scopes:
//! - **Device** settings belong to this machine (folders, cached ids, the last view)
//!   and never leave it; they're written directly.
//! - **Library** settings belong to the library and will sync to the user's other
//!   devices (Phase 9), so changing one is a command and goes into the change log.
//!
//! Every setting has a typed key (see [`keys`]); values are stored as JSON.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Device,
    Library,
}

/// A typed setting key.
#[derive(Debug)]
pub struct SettingKey<T> {
    pub name: &'static str,
    pub scope: Scope,
    _type: PhantomData<fn() -> T>,
}

impl<T> SettingKey<T> {
    pub const fn device(name: &'static str) -> Self {
        Self {
            name,
            scope: Scope::Device,
            _type: PhantomData,
        }
    }

    pub const fn library(name: &'static str) -> Self {
        Self {
            name,
            scope: Scope::Library,
            _type: PhantomData,
        }
    }

    /// The row key: scope prefix + name, so the two scopes can never collide.
    pub(crate) fn storage_key(&self) -> String {
        storage_key(self.scope, self.name)
    }
}

pub(crate) fn storage_key(scope: Scope, name: &str) -> String {
    match scope {
        Scope::Device => format!("device.{name}"),
        Scope::Library => format!("library.{name}"),
    }
}

/// All settings. New ones are added with the phase that needs them.
pub mod keys {
    use std::path::PathBuf;

    use super::SettingKey;

    /// Where downloaded originals go (default: [`super::default_download_dir`]).
    pub const DOWNLOAD_DIR: SettingKey<PathBuf> = SettingKey::device("download_dir");

    /// SoundCloud's public `client_id`, cached between runs (shared by app and CLI).
    pub const SOUNDCLOUD_CLIENT_ID: SettingKey<String> = SettingKey::device("soundcloud_client_id");

    /// The view the app showed last, restored on start (e.g. `library`, `likes`, `feed`,
    /// `playlist:123`).
    pub const LAST_VIEW: SettingKey<String> = SettingKey::device("last_view");

    /// The sidebar categories the user collapsed, by key (default: all expanded).
    pub const SIDEBAR_COLLAPSED: SettingKey<Vec<String>> = SettingKey::device("sidebar_collapsed");

    /// The crate (id) tracks were added to last: the target of "add to last-used crate".
    pub const LAST_CRATE: SettingKey<String> = SettingKey::device("last_crate");

    /// The user's keyboard shortcut overrides: action id to binding (`""` = unbound).
    /// Missing = all defaults. Keyboards and layouts differ per machine.
    pub const KEYBINDINGS: SettingKey<std::collections::BTreeMap<String, String>> =
        SettingKey::device("keybindings");

    /// The library table's columns and sort order (default: [`super::TrackTableLayout`]'s).
    pub const TRACK_TABLE: SettingKey<super::TrackTableLayout> = SettingKey::device("track_table");

    /// Playback volume, 0 to 100 (default 100).
    pub const VOLUME: SettingKey<u8> = SettingKey::device("volume");

    /// Playback is muted (default: no).
    pub const MUTED: SettingKey<bool> = SettingKey::device("muted");

    /// How musical keys are shown (default: Camelot). Keys are always stored as Camelot codes.
    pub const KEY_NOTATION: SettingKey<super::KeyNotation> = SettingKey::device("key_notation");

    /// Who the saved SoundCloud login belongs to (never the token itself), for showing
    /// the account while offline. Cleared on logout.
    pub const SOUNDCLOUD_SESSION_ACCOUNT: SettingKey<crate::model::SessionAccount> =
        SettingKey::device("soundcloud_session_account");

    /// Profile mode's place in the rotation through the followed accounts, whose uploads
    /// fill the feed (polling belongs to this machine).
    pub const FEED_FOLLOWINGS_POLL: SettingKey<crate::feed::FollowingsPoll> =
        SettingKey::device("feed_followings_poll");

    /// Put new feed tracks into the library automatically (default: no; they're listed
    /// in the feed only, until added).
    pub const FEED_ADDS_TO_LIBRARY: SettingKey<bool> = SettingKey::library("feed_adds_to_library");

    /// The SoundCloud account this library belongs to; set by the first import, which
    /// then refuses other accounts (their likes would mix with yours).
    pub const SOUNDCLOUD_ACCOUNT: SettingKey<crate::model::LinkedAccount> =
        SettingKey::library("soundcloud_account");
}

/// How musical keys are shown: Camelot codes (`8A`) or musical names (`Am`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyNotation {
    #[default]
    Camelot,
    Musical,
}

/// How the library table looks: only the differences from the defaults are stored, so
/// columns added later show up on their own. Column names are the UI's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackTableLayout {
    /// Columns that are shown by default but hidden.
    pub hidden: Vec<String>,
    /// Columns that are hidden by default but shown.
    pub shown: Vec<String>,
    /// Widths in px of the columns that were resized.
    pub widths: std::collections::BTreeMap<String, u32>,
    /// Column ids in the order the user chose; empty for the default order. Ids missing
    /// here (columns added later) take their default place when the UI reads it.
    pub order: Vec<String>,
    pub sort: Option<crate::model::TrackSort>,
}

/// `ScDJ` in the user's music folder (on Linux the XDG music folder, else `~/Music`).
pub fn default_download_dir() -> PathBuf {
    scdj_platform::Paths::detect()
        .map(|paths| paths.default_download_dir())
        .unwrap_or_else(|| PathBuf::from("ScDJ"))
}

/// Moves the `client_id` that earlier versions cached in `~/.cache/scdj/client_id` into
/// the settings (once), then removes that file.
pub fn migrate_legacy_client_id(library: &mut crate::Library) -> crate::Result<()> {
    match scdj_platform::Paths::detect() {
        Some(paths) => migrate_legacy_client_id_from(library, &paths.legacy_client_id_file()),
        None => Ok(()),
    }
}

pub(crate) fn migrate_legacy_client_id_from(
    library: &mut crate::Library,
    path: &Path,
) -> crate::Result<()> {
    let Ok(old) = std::fs::read_to_string(path) else {
        return Ok(());
    };
    let old = old.trim();
    if library.setting(&keys::SOUNDCLOUD_CLIENT_ID)?.is_none() && !old.is_empty() {
        library.set_setting(&keys::SOUNDCLOUD_CLIENT_ID, Some(&old.to_string()))?;
    }
    let _ = std::fs::remove_file(path);
    Ok(())
}

/// Values must round-trip through JSON.
pub trait SettingValue: Serialize + DeserializeOwned {}
impl<T: Serialize + DeserializeOwned> SettingValue for T {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Library;

    const SOME_LIBRARY_SETTING: SettingKey<Vec<String>> = SettingKey::library("test_hotkeys");
    const SAME_NAME_ON_DEVICE: SettingKey<Vec<String>> = SettingKey::device("test_hotkeys");

    #[test]
    fn track_table_layout_without_an_order_reads_as_default() {
        let layout: TrackTableLayout = serde_json::from_str(r#"{"hidden":["key"]}"#).unwrap();
        assert_eq!(layout.hidden, ["key"]);
        assert!(layout.order.is_empty());
        let json = serde_json::to_string(&TrackTableLayout {
            order: vec!["bpm".into(), "title".into()],
            ..Default::default()
        })
        .unwrap();
        let back: TrackTableLayout = serde_json::from_str(&json).unwrap();
        assert_eq!(back.order, ["bpm", "title"]);
    }

    #[test]
    fn device_settings_round_trip_without_the_change_log() {
        let mut lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.setting(&keys::DOWNLOAD_DIR).unwrap(), None);
        let dir = PathBuf::from("/tmp/my music");
        lib.set_setting(&keys::DOWNLOAD_DIR, Some(&dir)).unwrap();
        assert_eq!(lib.setting(&keys::DOWNLOAD_DIR).unwrap(), Some(dir));
        lib.set_setting(&keys::DOWNLOAD_DIR, None).unwrap();
        assert_eq!(lib.setting(&keys::DOWNLOAD_DIR).unwrap(), None);
        assert!(
            lib.changes_since(0, 10).unwrap().is_empty(),
            "device settings never sync"
        );
    }

    #[test]
    fn library_settings_go_through_the_change_log() {
        let mut lib = Library::open_in_memory().unwrap();
        let value = vec!["dark".to_string(), "peak".to_string()];
        lib.set_setting(&SOME_LIBRARY_SETTING, Some(&value))
            .unwrap();
        assert_eq!(lib.setting(&SOME_LIBRARY_SETTING).unwrap(), Some(value));
        lib.set_setting(&SOME_LIBRARY_SETTING, None).unwrap();
        assert_eq!(lib.setting(&SOME_LIBRARY_SETTING).unwrap(), None);

        let changes = lib.changes_since(0, 10).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].op, "setLibrarySetting");
        assert_eq!(
            changes[0].entity_id.as_deref(),
            Some("library.test_hotkeys")
        );
    }

    #[test]
    fn keybinding_overrides_round_trip() {
        let mut lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.setting(&keys::KEYBINDINGS).unwrap(), None);
        let map = std::collections::BTreeMap::from([
            ("next".to_string(), "Shift+n".to_string()),
            ("previous".to_string(), String::new()),
        ]);
        lib.set_setting(&keys::KEYBINDINGS, Some(&map)).unwrap();
        assert_eq!(lib.setting(&keys::KEYBINDINGS).unwrap(), Some(map));
    }

    #[test]
    fn scopes_never_collide() {
        let mut lib = Library::open_in_memory().unwrap();
        lib.set_setting(&SOME_LIBRARY_SETTING, Some(&vec!["library".into()]))
            .unwrap();
        lib.set_setting(&SAME_NAME_ON_DEVICE, Some(&vec!["device".into()]))
            .unwrap();
        assert_eq!(
            lib.setting(&SOME_LIBRARY_SETTING).unwrap().unwrap(),
            ["library"]
        );
        assert_eq!(
            lib.setting(&SAME_NAME_ON_DEVICE).unwrap().unwrap(),
            ["device"]
        );
    }

    #[test]
    fn settings_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        Library::open(&path)
            .unwrap()
            .set_setting(&keys::LAST_VIEW, Some(&"likes".to_string()))
            .unwrap();
        let lib = Library::open(&path).unwrap();
        assert_eq!(
            lib.setting(&keys::LAST_VIEW).unwrap().as_deref(),
            Some("likes")
        );
    }

    #[test]
    fn legacy_client_id_file_is_moved_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("client_id");
        std::fs::write(&file, "OLDOLDOLDOLDOLDOLDOLDOLDOLDOLD12\n").unwrap();
        let mut lib = Library::open_in_memory().unwrap();
        migrate_legacy_client_id_from(&mut lib, &file).unwrap();
        assert_eq!(
            lib.setting(&keys::SOUNDCLOUD_CLIENT_ID).unwrap().as_deref(),
            Some("OLDOLDOLDOLDOLDOLDOLDOLDOLDOLD12")
        );
        assert!(!file.exists());
        // A newer value isn't overwritten by a leftover file.
        std::fs::write(&file, "STALE").unwrap();
        lib.set_setting(&keys::SOUNDCLOUD_CLIENT_ID, Some(&"NEW".to_string()))
            .unwrap();
        migrate_legacy_client_id_from(&mut lib, &file).unwrap();
        assert_eq!(
            lib.setting(&keys::SOUNDCLOUD_CLIENT_ID).unwrap().as_deref(),
            Some("NEW")
        );
        // No file: nothing happens.
        migrate_legacy_client_id_from(&mut lib, &file).unwrap();
    }

    #[test]
    fn default_download_dir_ends_in_scdj() {
        assert!(default_download_dir().ends_with("ScDJ"));
    }
}
