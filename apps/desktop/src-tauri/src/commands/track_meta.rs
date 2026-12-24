//! Commands for the user's own data on tracks (PLAN.md P4.1): title and artist
//! overrides, BPM, key, energy, rating, colour, comment, and the library table's layout.

use scdj_core::setting_keys;
use tauri::State;

use super::tags::store_unstored;
use super::{CmdResult, err};
use crate::dto::{TrackFieldDto, TrackFieldsDto, TrackTableDto};
use crate::state::AppState;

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
    let ids = store_unstored(&state, &mut library, &track_ids)?;
    library.set_track_field(&ids, field).map_err(err)?;
    let fresh = library.tracks_by_ids(&ids).map_err(err)?;
    track_ids
        .iter()
        .zip(&ids)
        .map(|(track_id, id)| {
            let track = fresh
                .get(id)
                .ok_or_else(|| format!("track {track_id} is not in the library"))?;
            Ok(TrackFieldsDto::new(*track_id, track))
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
