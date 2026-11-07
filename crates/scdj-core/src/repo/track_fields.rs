//! The user's own data on tracks: title and artist overrides, BPM, key, energy, rating,
//! colour, comment (PLAN.md P4.1).

use std::collections::HashMap;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{track_columns, track_from_row};
use crate::error::{Error, Result};
use crate::model::Track;
use crate::track_fields::TrackField;

/// The column a field is stored in and its new value.
pub(crate) fn column_and_value(field: &TrackField) -> (&'static str, Value) {
    fn text(value: &Option<String>) -> Value {
        value.clone().map_or(Value::Null, Value::Text)
    }
    fn number(value: Option<u8>) -> Value {
        value.map_or(Value::Null, |v| Value::Integer(v.into()))
    }
    match field {
        TrackField::TitleOverride(v) => ("title_override", text(v)),
        TrackField::ArtistOverride(v) => ("artist_override", text(v)),
        TrackField::Bpm(v) => ("bpm", v.map_or(Value::Null, Value::Real)),
        TrackField::Key(v) => ("musical_key", text(v)),
        TrackField::Energy(v) => ("energy", number(*v)),
        TrackField::Rating(v) => ("rating", number(*v)),
        TrackField::Color(v) => ("color", text(v)),
        TrackField::Comment(v) => ("comment", text(v)),
    }
}

/// Sets a field on tracks and puts them into the library. Only tracks whose value
/// differs (or that weren't in the library) are written. Returns those.
pub(crate) fn set_track_field(
    tx: &Transaction,
    track_ids: &[String],
    field: &TrackField,
    now: i64,
) -> Result<Vec<String>> {
    let (column, value) = column_and_value(field);
    let mut update = tx.prepare(&format!(
        "UPDATE track SET {column} = ?1, updated_at = ?2, in_library = 1
         WHERE id = ?3 AND deleted_at IS NULL AND ({column} IS NOT ?1 OR in_library = 0)"
    ))?;
    let mut exists = tx.prepare("SELECT 1 FROM track WHERE id = ?1 AND deleted_at IS NULL")?;
    let mut changed = Vec::new();
    for track_id in track_ids {
        if update.execute(params![value, now, track_id])? > 0 {
            changed.push(track_id.clone());
        } else if !exists.exists([track_id])? {
            return Err(Error::Invalid(format!("unknown track {track_id}")));
        }
    }
    Ok(changed)
}

/// The tracks that setting `field` would change. Unknown tracks are kept, so applying
/// the command reports them.
pub(crate) fn tracks_to_set_field(
    conn: &Connection,
    track_ids: &[String],
    field: &TrackField,
) -> Result<Vec<String>> {
    let (column, value) = column_and_value(field);
    let mut statement = conn.prepare(&format!(
        "SELECT {column} IS NOT ?1 OR in_library = 0 FROM track WHERE id = ?2 AND deleted_at IS NULL"
    ))?;
    let mut changing = Vec::new();
    for track_id in track_ids {
        let differs: Option<bool> = statement
            .query_row(params![value, track_id], |r| r.get(0))
            .optional()?;
        if differs != Some(false) {
            changing.push(track_id.clone());
        }
    }
    Ok(changing)
}

/// The tracks among `track_ids` (internal ids) that are stored, with their tags.
pub(crate) fn tracks_by_ids(
    conn: &Connection,
    track_ids: &[String],
) -> Result<HashMap<String, Track>> {
    let mut found = HashMap::new();
    for chunk in track_ids.chunks(500) {
        let marks = vec!["?"; chunk.len()].join(",");
        let tracks: Vec<Track> = conn
            .prepare(&format!(
                "SELECT {columns} FROM track WHERE deleted_at IS NULL AND id IN ({marks})",
                columns = track_columns("track"),
            ))?
            .query_map(rusqlite::params_from_iter(chunk.iter()), track_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        found.extend(tracks.into_iter().map(|t| (t.id.clone(), t)));
    }
    Ok(found)
}

/// One track's SoundCloud title and artist (as shown when there is no override), for
/// telling whether an override is no override at all.
pub(crate) fn sc_title_and_artist(
    conn: &Connection,
    track_id: &str,
) -> Result<Option<(Option<String>, Option<String>)>> {
    Ok(conn
        .query_row(
            "SELECT sc_title,
                    COALESCE(NULLIF(trim(sc_artist), ''), sc_user_name)
             FROM track WHERE id = ?1 AND deleted_at IS NULL",
            [track_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}
