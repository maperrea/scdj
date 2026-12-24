//! Commands for the user's tags (PLAN.md P4.4). Not to be confused with SoundCloud's own
//! tags, which come with a track's details.

use scdj_core::ids::track_ids_for_soundcloud;
use scdj_core::view::TrackTags;
use scdj_core::{Library, Tag};
use scdj_soundcloud::ScTrack;
use tauri::State;

use super::stream::save_known_drm_results;
use super::{CmdResult, err};
use crate::state::{AppState, lock};

/// The live tags, flat, in creation order; the UI builds the tree from `parent_id`.
#[tauri::command]
pub async fn tags(state: State<'_, AppState>) -> CmdResult<Vec<Tag>> {
    state.library()?.tags().map_err(err)
}

/// Returns the new tag's id; under a parent it gets the lowest free hotkey among its
/// siblings (`parent_id` none: a top-level tag).
#[tauri::command]
pub async fn create_tag(
    state: State<'_, AppState>,
    parent_id: Option<String>,
    name: String,
    color: Option<String>,
) -> CmdResult<String> {
    state
        .library()?
        .create_tag(parent_id.as_deref(), &name, color.as_deref())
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

/// `hotkey` is `"1"` to `"9"` or none; a sibling with it loses it. Fails for top-level tags.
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

/// Fails (with a message to show) when turning it on while a track has several children.
#[tauri::command]
pub async fn set_tag_children_exclusive(
    state: State<'_, AppState>,
    id: String,
    exclusive: bool,
) -> CmdResult<()> {
    state
        .library()?
        .set_tag_children_exclusive(&id, exclusive)
        .map_err(err)
}

/// Moves a tag with everything below it under `parent_id` (none: top level).
#[tauri::command]
pub async fn move_tag(
    state: State<'_, AppState>,
    id: String,
    parent_id: Option<String>,
) -> CmdResult<()> {
    state
        .library()?
        .move_tag(&id, parent_id.as_deref())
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

/// Stores the tracks (SoundCloud ids) the library doesn't have yet from the session's
/// cache (search results, pasted links), so they can be tagged, edited or put into a crate.
/// Returns the library's ids of the tracks.
pub(super) fn store_unstored(
    state: &AppState,
    library: &mut Library,
    track_ids: &[u64],
) -> CmdResult<Vec<String>> {
    let ids = track_ids_for_soundcloud(track_ids);
    let stored = library.tracks_by_ids(&ids).map_err(err)?;
    let mut missing: Vec<ScTrack> = Vec::new();
    for (track_id, id) in track_ids.iter().zip(&ids) {
        if stored.contains_key(id) {
            continue;
        }
        match lock(&state.tracks).get(track_id) {
            Some(track) if track.stub => {
                return Err(format!(
                    "track {track_id} is not fully loaded; open it again"
                ));
            }
            Some(track) => missing.push(track.clone()),
            None => {
                return Err(format!(
                    "track {track_id} is not known; search for it again"
                ));
            }
        }
    }
    if !missing.is_empty() {
        library.add_sc_tracks_to_library(&missing).map_err(err)?;
        let added: Vec<u64> = missing.iter().map(|t| t.id).collect();
        save_known_drm_results(state, library, &added);
    }
    Ok(ids)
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
) -> CmdResult<Vec<TrackTags>> {
    let mut library = state.library()?;
    let ids = if on {
        let ids = store_unstored(&state, &mut library, &track_ids)?;
        library.tag_tracks(&tag_id, &ids).map_err(err)?;
        ids
    } else {
        let ids = track_ids_for_soundcloud(&track_ids);
        library.untag_tracks(&tag_id, &ids).map_err(err)?;
        ids
    };
    let mut stored = library.tracks_by_ids(&ids).map_err(err)?;
    Ok(track_ids
        .iter()
        .zip(&ids)
        .map(|(track_id, id)| {
            // Tracks that were never stored have no tags.
            let track = stored.remove(id);
            TrackTags {
                id: *track_id,
                in_library: track.as_ref().is_some_and(|t| t.in_library),
                tag_ids: track.map(|t| t.tag_ids).unwrap_or_default(),
            }
        })
        .collect())
}
