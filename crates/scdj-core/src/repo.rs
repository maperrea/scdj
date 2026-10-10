//! Repository layer: the SQL behind the library. Write functions take a transaction and
//! are only called by commands (see `command.rs`); reads take any connection.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};

use crate::error::Result;
use crate::ids::track_id_for_soundcloud;
use crate::model::{Change, ScTrackData, Track};

// ---- Tracks -------------------------------------------------------------------

/// Adds a SoundCloud track or updates its `sc_*` columns; the user's own columns are
/// never touched. A stub (`available: false`) only marks an existing track unavailable.
/// Returns the track's id.
pub(crate) fn upsert_sc_track(tx: &Transaction, data: &ScTrackData, now: i64) -> Result<String> {
    let id = track_id_for_soundcloud(data.sc_track_id);
    if !data.available {
        tx.execute(
            "INSERT INTO track (id, created_at, updated_at, sc_track_id, sc_available, sc_fetched_at)
             VALUES (?1, ?2, ?2, ?3, 0, ?2)
             ON CONFLICT (sc_track_id) DO UPDATE SET
                 sc_available = 0, sc_fetched_at = excluded.sc_fetched_at, updated_at = excluded.updated_at",
            params![id, now, data.sc_track_id as i64],
        )?;
        return Ok(id);
    }
    tx.execute(
        "INSERT INTO track (
             id, created_at, updated_at, sc_track_id, sc_available, sc_fetched_at,
             sc_permalink_url, sc_user_id, sc_user_name, sc_title, sc_artist, sc_artwork_url,
             sc_waveform_url, sc_genre, sc_tag_list, sc_bpm, sc_label_name, sc_release_year,
             sc_duration_ms, sc_policy, sc_streamable, sc_downloadable, sc_purchase_url,
             sc_purchase_title)
         VALUES (?1, ?2, ?2, ?3, 1, ?2, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                 ?16, ?17, ?18, ?19, ?20, ?21)
         ON CONFLICT (sc_track_id) DO UPDATE SET
             updated_at = excluded.updated_at, sc_available = 1,
             sc_fetched_at = excluded.sc_fetched_at, sc_permalink_url = excluded.sc_permalink_url,
             sc_user_id = excluded.sc_user_id, sc_user_name = excluded.sc_user_name,
             sc_title = excluded.sc_title, sc_artist = excluded.sc_artist,
             sc_artwork_url = excluded.sc_artwork_url, sc_waveform_url = excluded.sc_waveform_url,
             sc_genre = excluded.sc_genre, sc_tag_list = excluded.sc_tag_list,
             sc_bpm = excluded.sc_bpm, sc_label_name = excluded.sc_label_name,
             sc_release_year = excluded.sc_release_year, sc_duration_ms = excluded.sc_duration_ms,
             sc_policy = excluded.sc_policy, sc_streamable = excluded.sc_streamable,
             sc_downloadable = excluded.sc_downloadable, sc_purchase_url = excluded.sc_purchase_url,
             sc_purchase_title = excluded.sc_purchase_title",
        params![
            id,
            now,
            data.sc_track_id as i64,
            data.permalink_url,
            data.user_id.map(|v| v as i64),
            data.user_name,
            data.title,
            data.artist,
            data.artwork_url,
            data.waveform_url,
            data.genre,
            data.tag_list,
            data.bpm,
            data.label_name,
            data.release_year,
            data.duration_ms.map(|v| v as i64),
            data.policy,
            data.streamable,
            data.downloadable,
            data.purchase_url,
            data.purchase_title,
        ],
    )?;
    Ok(id)
}

const TRACK_COLUMNS: &str =
    "id, created_at, updated_at, sc_track_id, sc_available, sc_permalink_url,
    sc_user_name, sc_title, sc_artist, sc_artwork_url, sc_genre, sc_bpm, sc_duration_ms, sc_policy,
    sc_downloadable, sc_purchase_url, sc_purchase_title, title_override, artist_override, remixer,
    bpm, musical_key, energy, rating, color, comment, play_count, last_played_at";

fn track_from_row(row: &Row) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        created_at: row.get(1)?,
        updated_at: row.get(2)?,
        sc_track_id: row.get::<_, Option<i64>>(3)?.map(|v| v as u64),
        sc_available: row.get(4)?,
        sc_permalink_url: row.get(5)?,
        sc_user_name: row.get(6)?,
        sc_title: row.get(7)?,
        sc_artist: row.get(8)?,
        sc_artwork_url: row.get(9)?,
        sc_genre: row.get(10)?,
        sc_bpm: row.get(11)?,
        sc_duration_ms: row.get::<_, Option<i64>>(12)?.map(|v| v as u64),
        sc_policy: row.get(13)?,
        sc_downloadable: row.get(14)?,
        sc_purchase_url: row.get(15)?,
        sc_purchase_title: row.get(16)?,
        title_override: row.get(17)?,
        artist_override: row.get(18)?,
        remixer: row.get(19)?,
        bpm: row.get(20)?,
        musical_key: row.get(21)?,
        energy: row.get(22)?,
        rating: row.get(23)?,
        color: row.get(24)?,
        comment: row.get(25)?,
        play_count: row.get(26)?,
        last_played_at: row.get(27)?,
    })
}

pub(crate) fn get_track(conn: &Connection, id: &str) -> Result<Option<Track>> {
    Ok(conn
        .query_row(
            &format!("SELECT {TRACK_COLUMNS} FROM track WHERE id = ?1 AND deleted_at IS NULL"),
            [id],
            track_from_row,
        )
        .optional()?)
}

/// SQL condition (and its parameters) matching tracks whose title, artist, uploader, or
/// genre contain every word of `query` (case-insensitive). Simple word matching until
/// full-text search arrives (Phase 4).
fn filter_clause(query: Option<&str>) -> (String, Vec<String>) {
    let words: Vec<String> = query
        .unwrap_or_default()
        .split_whitespace()
        .map(|w| {
            let escaped = w
                .to_lowercase()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            format!("%{escaped}%")
        })
        .collect();
    let mut clause = String::from("deleted_at IS NULL");
    for _ in &words {
        clause.push_str(
            " AND lower(coalesce(title_override, sc_title, '') || ' ' || \
             coalesce(artist_override, sc_artist, '') || ' ' || coalesce(sc_user_name, '') || ' ' || \
             coalesce(sc_genre, '')) LIKE ? ESCAPE '\\'",
        );
    }
    (clause, words)
}

pub(crate) fn count_tracks(conn: &Connection, query: Option<&str>) -> Result<u64> {
    let (clause, words) = filter_clause(query);
    let count: i64 = conn.query_row(
        &format!("SELECT count(*) FROM track WHERE {clause}"),
        rusqlite::params_from_iter(words.iter()),
        |r| r.get(0),
    )?;
    Ok(count as u64)
}

/// A page of tracks, newest first (for the library table: fetch only what's visible).
pub(crate) fn list_tracks(
    conn: &Connection,
    query: Option<&str>,
    offset: u64,
    limit: u64,
) -> Result<Vec<Track>> {
    let (clause, words) = filter_clause(query);
    // Offset and limit are numbers, so inlining them is safe; the text goes in as parameters.
    let mut statement = conn.prepare(&format!(
        "SELECT {TRACK_COLUMNS} FROM track WHERE {clause}
         ORDER BY created_at DESC, rowid DESC LIMIT {limit} OFFSET {offset}"
    ))?;
    let tracks = statement
        .query_map(rusqlite::params_from_iter(words.iter()), track_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(tracks)
}

// ---- Settings -----------------------------------------------------------------

pub(crate) fn get_setting<T: DeserializeOwned>(conn: &Connection, key: &str) -> Result<Option<T>> {
    let json: Option<String> = conn
        .query_row(
            "SELECT value_json FROM setting WHERE key = ?1",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json.map(|j| serde_json::from_str(&j)).transpose()?)
}

pub(crate) fn set_setting<T: Serialize>(conn: &Connection, key: &str, value: &T) -> Result<()> {
    conn.execute(
        "INSERT INTO setting (key, value_json) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value_json = excluded.value_json",
        params![key, serde_json::to_string(value)?],
    )?;
    Ok(())
}

pub(crate) fn delete_setting(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM setting WHERE key = ?1", [key])?;
    Ok(())
}

// ---- Change log ---------------------------------------------------------------

pub(crate) struct NewChange<'a> {
    pub hlc: &'a str,
    pub device_id: &'a str,
    pub op: &'a str,
    pub entity: &'a str,
    pub entity_id: Option<&'a str>,
    pub data_json: &'a str,
}

pub(crate) fn append_change(tx: &Transaction, change: &NewChange) -> Result<i64> {
    tx.execute(
        "INSERT INTO change_log (hlc, device_id, op, entity, entity_id, data_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            change.hlc,
            change.device_id,
            change.op,
            change.entity,
            change.entity_id,
            change.data_json
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub(crate) fn last_hlc(conn: &Connection) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT max(hlc) FROM change_log", [], |r| r.get(0))
        .optional()?
        .flatten())
}

pub(crate) fn changes_since(conn: &Connection, after_seq: i64, limit: u64) -> Result<Vec<Change>> {
    let mut statement = conn.prepare_cached(
        "SELECT seq, hlc, device_id, op, entity, entity_id, data_json FROM change_log
         WHERE seq > ?1 ORDER BY seq LIMIT ?2",
    )?;
    let changes = statement
        .query_map(params![after_seq, limit as i64], |r| {
            Ok(Change {
                seq: r.get(0)?,
                hlc: r.get(1)?,
                device_id: r.get(2)?,
                op: r.get(3)?,
                entity: r.get(4)?,
                entity_id: r.get(5)?,
                data_json: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(changes)
}
