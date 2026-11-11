//! Settings commands.

use std::path::PathBuf;

use scdj_core::setting_keys;
use scdj_core::settings::default_download_dir;
use tauri::State;

use super::{CmdResult, err};
use crate::dto::{AppSettings, KeyNotationDto};
use crate::state::AppState;

#[tauri::command]
pub async fn settings(state: State<'_, AppState>) -> CmdResult<AppSettings> {
    current_settings(&state)
}

#[tauri::command]
pub async fn set_last_view(state: State<'_, AppState>, view: Option<String>) -> CmdResult<()> {
    state
        .library()?
        .set_setting(&setting_keys::LAST_VIEW, view.as_ref())
        .map_err(err)
}

/// Sets the download folder; `None` goes back to the default.
#[tauri::command]
pub async fn set_download_dir(
    state: State<'_, AppState>,
    dir: Option<String>,
) -> CmdResult<AppSettings> {
    let dir = dir.map(PathBuf::from).filter(|d| !d.as_os_str().is_empty());
    state
        .library()?
        .set_setting(&setting_keys::DOWNLOAD_DIR, dir.as_ref())
        .map_err(err)?;
    current_settings(&state)
}

#[tauri::command]
pub async fn set_sidebar_collapsed(
    state: State<'_, AppState>,
    collapsed: Vec<String>,
) -> CmdResult<()> {
    state
        .library()?
        .set_setting(&setting_keys::SIDEBAR_COLLAPSED, Some(&collapsed))
        .map_err(err)
}

pub(super) fn current_settings(state: &AppState) -> CmdResult<AppSettings> {
    let library = state.library()?;
    let chosen = library.setting(&setting_keys::DOWNLOAD_DIR).map_err(err)?;
    Ok(AppSettings {
        download_dir_is_default: chosen.is_none(),
        download_dir: chosen
            .unwrap_or_else(default_download_dir)
            .display()
            .to_string(),
        last_view: library.setting(&setting_keys::LAST_VIEW).map_err(err)?,
        sidebar_collapsed: library
            .setting(&setting_keys::SIDEBAR_COLLAPSED)
            .map_err(err)?
            .unwrap_or_default(),
        library_path: state.library_path.as_ref().map(|p| p.display().to_string()),
        feed_adds_to_library: library
            .setting(&setting_keys::FEED_ADDS_TO_LIBRARY)
            .map_err(err)?
            .unwrap_or(false),
        volume: (state.volume.level() * 100.0).round() as u8,
        muted: state.volume.is_muted(),
        keybindings: library
            .setting(&setting_keys::KEYBINDINGS)
            .map_err(err)?
            .unwrap_or_default(),
        track_table: library
            .setting(&setting_keys::TRACK_TABLE)
            .ok()
            .flatten()
            .unwrap_or_default()
            .into(),
        last_crate: library.setting(&setting_keys::LAST_CRATE).map_err(err)?,
        key_notation: library
            .setting(&setting_keys::KEY_NOTATION)
            .map_err(err)?
            .unwrap_or_default()
            .into(),
    })
}

/// Saves the keyboard shortcut overrides (action id to binding, `""` = unbound).
#[tauri::command]
pub async fn set_keybindings(
    state: State<'_, AppState>,
    bindings: std::collections::BTreeMap<String, String>,
) -> CmdResult<AppSettings> {
    if bindings.len() > 64 || bindings.iter().any(|(id, b)| id.len() > 64 || b.len() > 64) {
        return Err("Too many or too long keyboard shortcuts".to_string());
    }
    state
        .library()?
        .set_setting(&setting_keys::KEYBINDINGS, Some(&bindings))
        .map_err(err)?;
    current_settings(&state)
}

/// Whether new feed tracks go into the library automatically.
#[tauri::command]
pub async fn set_feed_adds_to_library(
    state: State<'_, AppState>,
    enabled: bool,
) -> CmdResult<AppSettings> {
    state
        .library()?
        .set_setting(&setting_keys::FEED_ADDS_TO_LIBRARY, Some(&enabled))
        .map_err(err)?;
    current_settings(&state)
}

/// Whether keys are shown as Camelot codes or musical names.
#[tauri::command]
pub async fn set_key_notation(
    state: State<'_, AppState>,
    notation: KeyNotationDto,
) -> CmdResult<AppSettings> {
    let notation: scdj_core::settings::KeyNotation = notation.into();
    state
        .library()?
        .set_setting(&setting_keys::KEY_NOTATION, Some(&notation))
        .map_err(err)?;
    current_settings(&state)
}
