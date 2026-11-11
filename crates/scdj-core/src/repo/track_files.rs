//! The local audio file linked to a track (`track_file`).

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::{Error, Result};
use crate::ids::track_id_for_soundcloud;
use crate::model::{TrackFile, TrackFileInfo};

/// Links a file to a track (replacing a previous link) and puts the track into the
/// library, like editing it does. The track must be stored. Returns the track's id.
pub(crate) fn set_track_file(
    tx: &Transaction,
    sc_track_id: u64,
    file: &TrackFileInfo,
    now: i64,
) -> Result<String> {
    let id = track_id_for_soundcloud(sc_track_id);
    let changed = tx.execute(
        "UPDATE track SET in_library = 1, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
        params![now, id],
    )?;
    if changed == 0 {
        return Err(Error::Invalid(format!(
            "unknown track {sc_track_id}: it must be stored before a file is linked"
        )));
    }
    tx.execute(
        "INSERT INTO track_file
             (track_id, path, format, lossless, size, content_hash, source, bitrate_kbps, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (track_id) DO UPDATE SET
             path = excluded.path, format = excluded.format, lossless = excluded.lossless,
             size = excluded.size, content_hash = excluded.content_hash,
             source = excluded.source, bitrate_kbps = excluded.bitrate_kbps,
             added_at = excluded.added_at",
        params![
            id,
            file.path,
            file.format,
            file.lossless,
            file.size as i64,
            file.content_hash,
            file.source,
            file.bitrate_kbps,
            now,
        ],
    )?;
    Ok(id)
}

/// A track's linked file (by SoundCloud id), if any.
pub(crate) fn get_track_file(conn: &Connection, sc_track_id: u64) -> Result<Option<TrackFile>> {
    Ok(conn
        .query_row(
            "SELECT path, format, lossless, size, content_hash, source, bitrate_kbps, added_at
             FROM track_file WHERE track_id = ?1",
            [track_id_for_soundcloud(sc_track_id)],
            |r| {
                Ok(TrackFile {
                    path: r.get(0)?,
                    format: r.get(1)?,
                    lossless: r.get(2)?,
                    size: r.get::<_, i64>(3)? as u64,
                    content_hash: r.get(4)?,
                    source: r.get(5)?,
                    bitrate_kbps: r.get(6)?,
                    added_at: r.get(7)?,
                })
            },
        )
        .optional()?)
}
