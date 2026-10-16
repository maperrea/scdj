//! Commands for crates and folders of crates (PLAN.md P4.7).

use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{CrateKind, MAX_TAGGED_TRACKS, setting_keys};
use tauri::State;

use crate::commands::{CmdResult, err};
use crate::dto::{AddToCrateDto, CrateDto, TrackRow};
use crate::state::AppState;
use crate::tags::store_unstored;

/// Every crate and folder; the UI builds the tree from `parent_id`.
#[tauri::command]
pub async fn crates(state: State<'_, AppState>) -> CmdResult<Vec<CrateDto>> {
    let all = state.library()?.crates().map_err(err)?;
    Ok(all.iter().map(CrateDto::from).collect())
}

/// Returns the new item's id. `kind` is `"folder"` or `"crate"`.
#[tauri::command]
pub async fn create_crate(
    state: State<'_, AppState>,
    parent_id: Option<String>,
    name: String,
    kind: CrateKind,
) -> CmdResult<String> {
    state
        .library()?
        .create_crate(parent_id.as_deref(), &name, kind)
        .map_err(err)
}

#[tauri::command]
pub async fn rename_crate(state: State<'_, AppState>, id: String, name: String) -> CmdResult<()> {
    state.library()?.rename_crate(&id, &name).map_err(err)
}

#[tauri::command]
pub async fn move_crate(
    state: State<'_, AppState>,
    id: String,
    parent_id: Option<String>,
) -> CmdResult<()> {
    state
        .library()?
        .move_crate(&id, parent_id.as_deref())
        .map_err(err)
}

/// Removes a crate or folder with what's in it; the tracks stay in the library.
#[tauri::command]
pub async fn delete_crate(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.library()?.delete_crate(&id).map(|_| ()).map_err(err)
}

/// The tracks of a crate in their order.
#[tauri::command]
pub async fn library_crate_tracks(
    state: State<'_, AppState>,
    crate_id: String,
) -> CmdResult<Vec<TrackRow>> {
    let tracks = state.library()?.crate_tracks(&crate_id).map_err(err)?;
    Ok(tracks.iter().map(|t| state.library_row(t)).collect())
}

/// Adds tracks (SoundCloud ids) to a crate and to the library; tracks not stored yet
/// (search results, pasted links) are stored from the session's cache first. The crate
/// becomes the "last-used" one.
#[tauri::command]
pub async fn add_to_crate(
    state: State<'_, AppState>,
    crate_id: String,
    track_ids: Vec<u64>,
) -> CmdResult<AddToCrateDto> {
    let mut library = state.library()?;
    store_unstored(&state, &mut library, &track_ids)?;
    let internal: Vec<String> = track_ids
        .iter()
        .map(|id| track_id_for_soundcloud(*id))
        .collect();
    let mut added = 0;
    // A selection can be larger than one command takes.
    for chunk in internal.chunks(MAX_TAGGED_TRACKS) {
        added += library.add_to_crate(&crate_id, chunk).map_err(err)?.len();
    }
    library
        .set_setting(&setting_keys::LAST_CRATE, Some(&crate_id))
        .map_err(err)?;
    let in_library = library
        .in_library(&track_ids)
        .map_err(err)?
        .into_iter()
        .collect();
    Ok(AddToCrateDto {
        added: added as u32,
        in_library,
    })
}

#[tauri::command]
pub async fn remove_from_crate(
    state: State<'_, AppState>,
    crate_id: String,
    track_ids: Vec<u64>,
) -> CmdResult<u32> {
    let mut library = state.library()?;
    let internal: Vec<String> = track_ids
        .iter()
        .map(|id| track_id_for_soundcloud(*id))
        .collect();
    let mut removed = 0;
    for chunk in internal.chunks(MAX_TAGGED_TRACKS) {
        removed += library
            .remove_from_crate(&crate_id, chunk)
            .map_err(err)?
            .len();
    }
    Ok(removed as u32)
}

/// Moves tracks (SoundCloud ids) of a crate, in the order given, to just before the track
/// `before` (none: the end).
#[tauri::command]
pub async fn move_in_crate(
    state: State<'_, AppState>,
    crate_id: String,
    track_ids: Vec<u64>,
    before: Option<u64>,
) -> CmdResult<()> {
    let internal: Vec<String> = track_ids
        .iter()
        .map(|id| track_id_for_soundcloud(*id))
        .collect();
    let before = before.map(track_id_for_soundcloud);
    state
        .library()?
        .move_in_crate(&crate_id, &internal, before.as_deref())
        .map_err(err)
}
