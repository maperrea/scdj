//! Volume and mute commands, and saving the volume.

use std::time::Duration;

use scdj_core::setting_keys;
use tauri::{AppHandle, Manager};
use tracing::warn;

use crate::state::{AppState, lock};

/// How long after the last volume change the settings are saved (a slider sends many).
const VOLUME_SAVE_DELAY: Duration = Duration::from_millis(500);

/// Sets the volume (0 to 100); heard at once, also by the playing track. Saved shortly
/// after the last change.
#[tauri::command]
pub fn set_volume(app: AppHandle, volume: u8) {
    let volume = volume.min(100);
    let state = app.state::<AppState>();
    let generation = {
        // Applying and recording under one lock keeps the saved value the last applied.
        let mut pending = lock(&state.volume_save);
        state.volume.set_level(f32::from(volume) / 100.0);
        pending.volume = Some(volume);
        pending.generation += 1;
        pending.generation
    };
    save_volume_later(app.clone(), generation);
}

#[tauri::command]
pub fn set_muted(app: AppHandle, muted: bool) {
    let state = app.state::<AppState>();
    let generation = {
        let mut pending = lock(&state.volume_save);
        state.volume.set_muted(muted);
        pending.muted = Some(muted);
        pending.generation += 1;
        pending.generation
    };
    save_volume_later(app.clone(), generation);
}

fn save_volume_later(app: AppHandle, generation: u64) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(VOLUME_SAVE_DELAY).await;
        let newest = lock(&app.state::<AppState>().volume_save).generation;
        if newest == generation {
            flush_volume(&app);
        }
    });
}

/// Saves the volume changes not saved yet (also called when the app exits).
pub fn flush_volume(app: &AppHandle) {
    let state = app.state::<AppState>();
    // Library first, then the pending values: flushes serialise, so the last value is
    // always the one written last.
    let Ok(mut library) = state.library() else {
        return;
    };
    let (volume, muted) = {
        let mut pending = lock(&state.volume_save);
        (pending.volume.take(), pending.muted.take())
    };
    if let Some(volume) = volume
        && let Err(e) = library.set_setting(&setting_keys::VOLUME, Some(&volume))
    {
        warn!(error = %e, "could not save the volume");
    }
    if let Some(muted) = muted
        && let Err(e) = library.set_setting(&setting_keys::MUTED, Some(&muted))
    {
        warn!(error = %e, "could not save the mute setting");
    }
}
