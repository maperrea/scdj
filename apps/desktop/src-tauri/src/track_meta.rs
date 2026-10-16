//! Commands for the user's own data on tracks (PLAN.md P4.1): title and artist
//! overrides, BPM, key, energy, rating, colour, comment, and the library table's layout.

use scdj_core::MAX_TAGGED_TRACKS;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::setting_keys;
use scdj_soundcloud::ScTrack;
use tauri::State;

use crate::commands::{CmdResult, err};
use crate::dto::{TrackFieldDto, TrackFieldsDto, TrackRow, TrackTableDto};
use crate::state::{AppState, lock};

/// Sets one of the user's fields on tracks (SoundCloud ids), or clears it (`null`).
/// Tracks not stored yet (search results, pasted links) are stored from the session's
/// cache first; editing adds tracks to the library. Returns the fields and library state
/// of every given track.
#[tauri::command]
pub async fn set_track_field(
    state: State<'_, AppState>,
    track_ids: Vec<u64>,
    field: TrackFieldDto,
) -> CmdResult<Vec<TrackFieldsDto>> {
    // Refuse a bad value before anything is stored.
    let field = scdj_core::TrackField::from(field).checked().map_err(err)?;
    let mut library = state.library()?;
    let internal: Vec<String> = track_ids
        .iter()
        .map(|id| track_id_for_soundcloud(*id))
        .collect();
    let stored = library.tracks_by_ids(&internal).map_err(err)?;
    let mut missing: Vec<ScTrack> = Vec::new();
    for (id, internal_id) in track_ids.iter().zip(&internal) {
        if !stored.contains_key(internal_id) {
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
    // A selection can be larger than one command takes.
    for chunk in internal.chunks(MAX_TAGGED_TRACKS) {
        library.set_track_field(chunk, field.clone()).map_err(err)?;
    }
    let fresh = library.tracks_by_ids(&internal).map_err(err)?;
    track_ids
        .iter()
        .zip(&internal)
        .map(|(id, internal_id)| {
            let track = fresh
                .get(internal_id)
                .ok_or_else(|| format!("track {id} is not in the library"))?;
            Ok(TrackFieldsDto::new(*id, track))
        })
        .collect()
}

/// Saves how the library table looks (columns, widths, sort order).
#[tauri::command]
pub async fn set_track_table(state: State<'_, AppState>, layout: TrackTableDto) -> CmdResult<()> {
    let limit = |names: &[String]| names.len() > 64 || names.iter().any(|n| n.len() > 64);
    if limit(&layout.hidden)
        || limit(&layout.shown)
        || layout.widths.len() > 64
        || layout.widths.keys().any(|n| n.len() > 64)
    {
        return Err("Too many or too long column names".to_string());
    }
    let layout: scdj_core::settings::TrackTableLayout = layout.into();
    state
        .library()?
        .set_setting(&setting_keys::TRACK_TABLE, Some(&layout))
        .map_err(err)
}

/// Gives rows built from SoundCloud (search results, links, playlists) the user's own
/// data (tags, overrides, BPM, key, rating, …) of the tracks that are stored in the
/// library. Best effort: no library, no data.
pub fn fill_user_fields(state: &AppState, rows: &mut [TrackRow]) {
    let Ok(library) = state.library() else { return };
    let ids: Vec<String> = rows.iter().map(|r| track_id_for_soundcloud(r.id)).collect();
    let Ok(stored) = library.tracks_by_ids(&ids) else {
        return;
    };
    for (row, id) in rows.iter_mut().zip(&ids) {
        if let Some(track) = stored.get(id) {
            row.set_user_fields(track);
        }
    }
}
