//! Commands for the user's tags (PLAN.md P4.4). Not to be confused with SoundCloud's own
//! tags, which come with a track's details.

use scdj_core::MAX_TAGGED_TRACKS;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_soundcloud::ScTrack;
use tauri::State;

use crate::commands::{CmdResult, err};
use crate::dto::{TagDto, TrackTagsDto};
use crate::state::{AppState, lock};

/// The live tags, flat, in creation order; the UI builds the tree from `parent_id`.
#[tauri::command]
pub async fn tags(state: State<'_, AppState>) -> CmdResult<Vec<TagDto>> {
    let tags = state.library()?.tags().map_err(err)?;
    Ok(tags.iter().map(TagDto::from).collect())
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
/// cache (search results, pasted links), so they can be tagged or put into a crate.
pub(crate) fn store_unstored(
    state: &AppState,
    library: &mut scdj_core::Library,
    track_ids: &[u64],
) -> CmdResult<()> {
    let mut missing: Vec<ScTrack> = Vec::new();
    for id in track_ids {
        let stored = library
            .track(&track_id_for_soundcloud(*id))
            .map_err(err)?
            .is_some();
        if !stored {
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
    Ok(())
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
    if on {
        store_unstored(&state, &mut library, &track_ids)?;
    }
    let stored = |library: &scdj_core::Library, id: u64| -> CmdResult<bool> {
        Ok(library
            .track(&track_id_for_soundcloud(id))
            .map_err(err)?
            .is_some())
    };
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
