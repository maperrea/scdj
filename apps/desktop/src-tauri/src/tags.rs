//! Commands for the user's tags (PLAN.md P4.4). Not to be confused with SoundCloud's own
//! tags, which come with a track's details.

use scdj_core::MAX_TAGGED_TRACKS;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_soundcloud::ScTrack;
use tauri::State;

use crate::commands::{CmdResult, err};
use crate::dto::{TagCategoryDto, TrackRow, TrackTagsDto};
use crate::state::{AppState, lock};

/// The categories with their tags, in display order.
#[tauri::command]
pub async fn tag_categories(state: State<'_, AppState>) -> CmdResult<Vec<TagCategoryDto>> {
    let categories = state.library()?.tag_categories().map_err(err)?;
    Ok(categories.iter().map(TagCategoryDto::from).collect())
}

/// Returns the new category's id.
#[tauri::command]
pub async fn create_tag_category(
    state: State<'_, AppState>,
    name: String,
    color: Option<String>,
    exclusive: bool,
) -> CmdResult<String> {
    state
        .library()?
        .create_tag_category(&name, color.as_deref(), exclusive)
        .map_err(err)
}

#[tauri::command]
pub async fn rename_tag_category(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> CmdResult<()> {
    state
        .library()?
        .rename_tag_category(&id, &name)
        .map_err(err)
}

#[tauri::command]
pub async fn set_tag_category_color(
    state: State<'_, AppState>,
    id: String,
    color: Option<String>,
) -> CmdResult<()> {
    state
        .library()?
        .set_tag_category_color(&id, color.as_deref())
        .map_err(err)
}

/// Fails (with a message to show) when a track has several tags of the category.
#[tauri::command]
pub async fn set_tag_category_exclusive(
    state: State<'_, AppState>,
    id: String,
    exclusive: bool,
) -> CmdResult<()> {
    state
        .library()?
        .set_tag_category_exclusive(&id, exclusive)
        .map_err(err)
}

#[tauri::command]
pub async fn delete_tag_category(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.library()?.delete_tag_category(&id).map_err(err)
}

/// Returns the new tag's id; it gets the category's lowest free hotkey.
#[tauri::command]
pub async fn create_tag(
    state: State<'_, AppState>,
    category_id: String,
    name: String,
    color: Option<String>,
) -> CmdResult<String> {
    state
        .library()?
        .create_tag(&category_id, &name, color.as_deref())
        .map_err(err)
}

#[tauri::command]
pub async fn rename_tag(state: State<'_, AppState>, id: String, name: String) -> CmdResult<()> {
    state.library()?.rename_tag(&id, &name).map_err(err)
}

#[tauri::command]
pub async fn set_tag_color(
    state: State<'_, AppState>,
    id: String,
    color: Option<String>,
) -> CmdResult<()> {
    state
        .library()?
        .set_tag_color(&id, color.as_deref())
        .map_err(err)
}

/// `hotkey` is `"1"` to `"9"` or none; another tag of the category with it loses it.
#[tauri::command]
pub async fn set_tag_hotkey(
    state: State<'_, AppState>,
    id: String,
    hotkey: Option<String>,
) -> CmdResult<()> {
    state
        .library()?
        .set_tag_hotkey(&id, hotkey.as_deref())
        .map_err(err)
}

#[tauri::command]
pub async fn merge_tags(
    state: State<'_, AppState>,
    source_id: String,
    target_id: String,
) -> CmdResult<()> {
    state
        .library()?
        .merge_tags(&source_id, &target_id)
        .map_err(err)
}

#[tauri::command]
pub async fn delete_tag(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.library()?.delete_tag(&id).map_err(err)
}

/// Tags (`on`) or untags tracks (SoundCloud ids). Tracks not stored yet (search results,
/// pasted links) are stored from the session's cache first; tagging adds tracks to the
/// library. Returns the tags and library state of every given track.
#[tauri::command]
pub async fn set_track_tag(
    state: State<'_, AppState>,
    tag_id: String,
    track_ids: Vec<u64>,
    on: bool,
) -> CmdResult<Vec<TrackTagsDto>> {
    let mut library = state.library()?;
    let stored = |library: &scdj_core::Library, id: u64| -> CmdResult<bool> {
        Ok(library
            .track(&track_id_for_soundcloud(id))
            .map_err(err)?
            .is_some())
    };
    if on {
        let mut missing: Vec<ScTrack> = Vec::new();
        for id in &track_ids {
            if !stored(&library, *id)? {
                match lock(&state.tracks).get(id) {
                    Some(track) if track.stub => {
                        return Err(format!("track {id} is not fully loaded; open it again"));
                    }
                    Some(track) => missing.push(track.clone()),
                    None => return Err(format!("track {id} is not known; search for it again")),
                }
            }
        }
        if !missing.is_empty() {
            library.add_sc_tracks_to_library(&missing).map_err(err)?;
        }
    }
    let mut internal = Vec::new();
    for id in &track_ids {
        // Untagging leaves out tracks that were never stored: they have no tags.
        if on || stored(&library, *id)? {
            internal.push(track_id_for_soundcloud(*id));
        }
    }
    // A selection can be larger than one command takes.
    for chunk in internal.chunks(MAX_TAGGED_TRACKS) {
        if on {
            library.tag_tracks(&tag_id, chunk).map_err(err)?;
        } else {
            library.untag_tracks(&tag_id, chunk).map_err(err)?;
        }
    }
    track_ids
        .iter()
        .map(|id| {
            let track = library.track(&track_id_for_soundcloud(*id)).map_err(err)?;
            Ok(TrackTagsDto {
                id: *id,
                tag_ids: track
                    .as_ref()
                    .map(|t| t.tag_ids.clone())
                    .unwrap_or_default(),
                in_library: track.is_some_and(|t| t.in_library),
            })
        })
        .collect()
}

/// Gives rows built from SoundCloud (search results, links, playlists) the tags of the
/// tracks that are stored in the library. Best effort: no library, no tags.
pub fn fill_tag_ids(state: &AppState, rows: &mut [TrackRow]) {
    let Ok(library) = state.library() else { return };
    let ids: Vec<String> = rows.iter().map(|r| track_id_for_soundcloud(r.id)).collect();
    let Ok(tags) = library.tag_ids_for(&ids) else {
        return;
    };
    for (row, id) in rows.iter_mut().zip(&ids) {
        if let Some(found) = tags.get(id) {
            row.tag_ids = found.clone();
        }
    }
}
