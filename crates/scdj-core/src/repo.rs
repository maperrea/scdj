//! Repository layer: the SQL behind the library. Write functions take a transaction and
//! are only called by commands (see `command.rs`); reads take any connection.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};

use crate::error::{Error, Result};
use crate::ids::{playlist_id_for_soundcloud, track_id_for_soundcloud};
use crate::model::{
    Change, FeedEntry, FeedItemData, FeedSource, LocalFile, PlayStats, ScLikeData, ScPlaylist,
    ScPlaylistData, ScTrackData, SortColumn, Track, TrackExtras, TrackFilter, TrackScope,
    TrackSort, ValueFilter,
};

mod crates;
mod tags;
mod track_fields;
mod track_files;
pub(crate) use crates::*;
pub(crate) use tags::*;
pub(crate) use track_fields::*;
pub(crate) use track_files::*;

// ---- Tracks -------------------------------------------------------------------

/// Adds a SoundCloud track or updates its `sc_*` columns; the user's own columns are
/// never touched. A new track goes into the library only `in_library` (otherwise it's
/// only kept for the feed); an existing one stays where it is. A stub
/// (`available: false`) only marks an existing track unavailable. Returns the track's id.
pub(crate) fn upsert_sc_track(
    tx: &Transaction,
    data: &ScTrackData,
    now: i64,
    in_library: bool,
) -> Result<String> {
    let id = track_id_for_soundcloud(data.sc_track_id);
    if !data.available {
        tx.execute(
            "INSERT INTO track (id, created_at, updated_at, sc_track_id, sc_available, sc_fetched_at,
                                in_library)
             VALUES (?1, ?2, ?2, ?3, 0, ?2, ?4)
             ON CONFLICT (sc_track_id) DO UPDATE SET
                 sc_available = 0, sc_fetched_at = excluded.sc_fetched_at, updated_at = excluded.updated_at",
            params![id, now, data.sc_track_id as i64, in_library],
        )?;
        return Ok(id);
    }
    tx.execute(
        "INSERT INTO track (
             id, created_at, updated_at, sc_track_id, sc_available, sc_fetched_at,
             sc_permalink_url, sc_user_id, sc_user_name, sc_title, sc_artist, sc_artwork_url,
             sc_waveform_url, sc_genre, sc_tag_list, sc_bpm, sc_label_name, sc_release_year,
             sc_duration_ms, sc_policy, sc_streamable, sc_downloadable, sc_purchase_url,
             sc_purchase_title, sc_playability, in_library)
         VALUES (?1, ?2, ?2, ?3, 1, ?2, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                 ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)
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
             sc_purchase_title = excluded.sc_purchase_title,
             sc_playability = excluded.sc_playability",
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
            data.playability,
            in_library,
        ],
    )?;
    Ok(id)
}

/// Puts a track into the library (it must be stored). Returns its id.
pub(crate) fn add_to_library(tx: &Transaction, sc_track_id: u64, now: i64) -> Result<String> {
    let id = track_id_for_soundcloud(sc_track_id);
    let changed = tx.execute(
        "UPDATE track SET in_library = 1, updated_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    if changed == 0 {
        return Err(Error::Invalid(format!(
            "SoundCloud track {sc_track_id} is not stored"
        )));
    }
    Ok(id)
}

/// Those of the given tracks (SoundCloud ids) that are in the library.
pub(crate) fn in_library(conn: &Connection, sc_track_ids: &[u64]) -> Result<HashSet<u64>> {
    let mut found = HashSet::new();
    for chunk in sc_track_ids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let mut statement = conn.prepare(&format!(
            "SELECT sc_track_id FROM track
             WHERE in_library = 1 AND deleted_at IS NULL AND sc_track_id IN ({placeholders})"
        ))?;
        let rows = statement.query_map(
            rusqlite::params_from_iter(chunk.iter().map(|id| *id as i64)),
            |r| r.get::<_, i64>(0),
        )?;
        for row in rows {
            found.insert(row? as u64);
        }
    }
    Ok(found)
}

/// Play count and last play time (unix ms) of those of the given tracks (SoundCloud ids)
/// that are stored.
pub(crate) fn play_stats_for(
    conn: &Connection,
    sc_track_ids: &[u64],
) -> Result<HashMap<u64, (i64, Option<i64>)>> {
    let mut found = HashMap::new();
    for chunk in sc_track_ids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let mut statement = conn.prepare(&format!(
            "SELECT sc_track_id, play_count, last_played_at FROM track
             WHERE deleted_at IS NULL AND sc_track_id IN ({placeholders})"
        ))?;
        let rows = statement.query_map(
            rusqlite::params_from_iter(chunk.iter().map(|id| *id as i64)),
            |r| Ok((r.get::<_, i64>(0)? as u64, (r.get(1)?, r.get(2)?))),
        )?;
        for row in rows {
            let (id, stats) = row?;
            found.insert(id, stats);
        }
    }
    Ok(found)
}

/// Those of the given tracks (SoundCloud ids) that are stored but not in the library.
pub(crate) fn not_in_library(conn: &Connection, sc_track_ids: &[u64]) -> Result<Vec<u64>> {
    let mut found = Vec::new();
    for chunk in sc_track_ids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let mut statement = conn.prepare(&format!(
            "SELECT sc_track_id FROM track WHERE in_library = 0 AND sc_track_id IN ({placeholders})"
        ))?;
        let rows = statement.query_map(
            rusqlite::params_from_iter(chunk.iter().map(|id| *id as i64)),
            |r| r.get::<_, i64>(0),
        )?;
        for row in rows {
            found.push(row? as u64);
        }
    }
    Ok(found)
}

/// Records what trying to play a track showed. Returns the track's id.
pub(crate) fn set_drm_only(
    tx: &Transaction,
    sc_track_id: u64,
    drm_only: bool,
    now: i64,
) -> Result<String> {
    let id = track_id_for_soundcloud(sc_track_id);
    let changed = tx.execute(
        "UPDATE track SET sc_drm_only = ?1, updated_at = ?2 WHERE id = ?3",
        params![drm_only, now, id],
    )?;
    if changed == 0 {
        return Err(Error::Invalid(format!(
            "SoundCloud track {sc_track_id} is not in the library"
        )));
    }
    Ok(id)
}

/// Adds a play to the history (once per `id`) and updates the track's statistics.
/// Returns the history row's id.
pub(crate) fn record_play(
    tx: &Transaction,
    id: &str,
    sc_track_id: u64,
    started_at: i64,
    listened_ms: i64,
    now: i64,
) -> Result<String> {
    let track_id = track_id_for_soundcloud(sc_track_id);
    let exists: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM track WHERE id = ?1)",
        [&track_id],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(Error::Invalid(format!(
            "SoundCloud track {sc_track_id} is not stored"
        )));
    }
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO play_history (id, track_id, started_at, listened_ms)
         VALUES (?1, ?2, ?3, ?4)",
        params![id, track_id, started_at, listened_ms],
    )?;
    if inserted > 0 {
        tx.execute(
            "UPDATE track SET play_count = play_count + 1,
                 last_played_at = max(coalesce(last_played_at, 0), ?1), updated_at = ?2
             WHERE id = ?3",
            params![started_at, now, track_id],
        )?;
    }
    Ok(id.to_string())
}

/// The newest row of the play history (0 if empty), to snapshot "not heard" lists.
pub(crate) fn play_history_mark(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT coalesce(max(rowid), 0) FROM play_history",
        [],
        |r| r.get(0),
    )?)
}

/// A track's play count and last play time, if the track is stored.
pub(crate) fn play_stats(conn: &Connection, sc_track_id: u64) -> Result<Option<PlayStats>> {
    Ok(conn
        .query_row(
            "SELECT play_count, last_played_at FROM track WHERE id = ?1",
            [track_id_for_soundcloud(sc_track_id)],
            |r| {
                Ok(PlayStats {
                    play_count: r.get(0)?,
                    last_played_at: r.get::<_, Option<i64>>(1)?.unwrap_or_default(),
                })
            },
        )
        .optional()?)
}

// ---- Likes --------------------------------------------------------------------

/// Marks a track liked (again). The track must be in the library. Returns its id.
pub(crate) fn set_sc_like(tx: &Transaction, like: &ScLikeData) -> Result<String> {
    let id = track_id_for_soundcloud(like.sc_track_id);
    tx.execute(
        "INSERT INTO sc_like (track_id, liked_at, unliked_at) VALUES (?1, ?2, NULL)
         ON CONFLICT (track_id) DO UPDATE SET liked_at = excluded.liked_at, unliked_at = NULL",
        params![id, like.liked_at],
    )?;
    tx.execute(
        "UPDATE track SET in_library = 1 WHERE id = ?1 AND in_library = 0",
        [&id],
    )?;
    Ok(id)
}

/// Marks a liked track unliked. Returns its id.
pub(crate) fn unlike(tx: &Transaction, sc_track_id: u64, now: i64) -> Result<String> {
    let id = track_id_for_soundcloud(sc_track_id);
    tx.execute(
        "UPDATE sc_like SET unliked_at = ?1 WHERE track_id = ?2 AND unliked_at IS NULL",
        params![now, id],
    )?;
    Ok(id)
}

/// The liked tracks (SoundCloud id → when liked), for comparing with SoundCloud.
pub(crate) fn liked_map(conn: &Connection) -> Result<HashMap<u64, Option<String>>> {
    let liked = conn
        .prepare(
            "SELECT t.sc_track_id, l.liked_at FROM sc_like l JOIN track t ON t.id = l.track_id
             WHERE l.unliked_at IS NULL",
        )?
        .query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(liked)
}

/// Tags, label, year, like, and playlists of a track (by SoundCloud id); `None` if it
/// isn't in the library.
pub(crate) fn track_extras(conn: &Connection, sc_track_id: u64) -> Result<Option<TrackExtras>> {
    let id = track_id_for_soundcloud(sc_track_id);
    let Some(mut extras) = conn
        .query_row(
            "SELECT sc_tag_list, sc_label_name, sc_release_year FROM track
             WHERE id = ?1 AND deleted_at IS NULL",
            [&id],
            |r| {
                Ok(TrackExtras {
                    sc_tag_list: r.get(0)?,
                    sc_label_name: r.get(1)?,
                    sc_release_year: r.get(2)?,
                    ..TrackExtras::default()
                })
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    extras.liked_at = conn
        .query_row(
            "SELECT liked_at FROM sc_like WHERE track_id = ?1 AND unliked_at IS NULL",
            [&id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    extras.playlists = conn
        .prepare(
            "SELECT DISTINCT p.sc_playlist_id, p.title, p.is_own, p.sort FROM sc_playlist_track pt
             JOIN sc_playlist p ON p.id = pt.playlist_id
             WHERE pt.track_id = ?1 ORDER BY p.is_own DESC, p.sort",
        )?
        .query_map([&id], |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(extras))
}

/// The waveform URL stored for a track (by SoundCloud id); `None` if the track isn't in
/// the library or has none.
pub(crate) fn waveform_url(conn: &Connection, sc_track_id: u64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT sc_waveform_url FROM track WHERE id = ?1 AND deleted_at IS NULL",
            [track_id_for_soundcloud(sc_track_id)],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
}

/// SoundCloud's data as stored for the given tracks (those in the library).
pub(crate) fn sc_track_data(
    conn: &Connection,
    sc_track_ids: &[u64],
) -> Result<HashMap<u64, ScTrackData>> {
    let mut found = HashMap::new();
    for chunk in sc_track_ids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let mut statement = conn.prepare(&format!(
            "SELECT sc_track_id, sc_available, sc_permalink_url, sc_user_id, sc_user_name, sc_title,
                    sc_artist, sc_artwork_url, sc_waveform_url, sc_genre, sc_tag_list, sc_bpm,
                    sc_label_name, sc_release_year, sc_duration_ms, sc_policy, sc_streamable,
                    sc_downloadable, sc_purchase_url, sc_purchase_title, sc_playability
             FROM track WHERE sc_track_id IN ({placeholders})"
        ))?;
        let rows = statement.query_map(
            rusqlite::params_from_iter(chunk.iter().map(|id| *id as i64)),
            |r| {
                Ok(ScTrackData {
                    sc_track_id: r.get::<_, i64>(0)? as u64,
                    available: r.get(1)?,
                    permalink_url: r.get(2)?,
                    user_id: r.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                    user_name: r.get(4)?,
                    title: r.get(5)?,
                    artist: r.get(6)?,
                    artwork_url: r.get(7)?,
                    waveform_url: r.get(8)?,
                    genre: r.get(9)?,
                    tag_list: r.get(10)?,
                    bpm: r.get(11)?,
                    label_name: r.get(12)?,
                    release_year: r.get(13)?,
                    duration_ms: r.get::<_, Option<i64>>(14)?.map(|v| v as u64),
                    policy: r.get(15)?,
                    streamable: r.get(16)?,
                    downloadable: r.get(17)?,
                    purchase_url: r.get(18)?,
                    purchase_title: r.get(19)?,
                    playability: r.get(20)?,
                })
            },
        )?;
        for row in rows {
            let data = row?;
            found.insert(data.sc_track_id, data);
        }
    }
    Ok(found)
}

/// Marks every liked track not in `keep` (track ids) as unliked. Returns their ids.
pub(crate) fn unlike_all_except(
    tx: &Transaction,
    keep: &HashSet<String>,
    now: i64,
) -> Result<Vec<String>> {
    let liked: Vec<String> = tx
        .prepare("SELECT track_id FROM sc_like WHERE unliked_at IS NULL")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut unliked = Vec::new();
    for id in liked.into_iter().filter(|id| !keep.contains(id)) {
        tx.execute(
            "UPDATE sc_like SET unliked_at = ?1 WHERE track_id = ?2",
            params![now, id],
        )?;
        unliked.push(id);
    }
    Ok(unliked)
}

pub(crate) fn count_likes(conn: &Connection) -> Result<u64> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM sc_like WHERE unliked_at IS NULL",
        [],
        |r| r.get(0),
    )?;
    Ok(count as u64)
}

// ---- Playlists ----------------------------------------------------------------

/// Adds or updates a playlist mirror and replaces its track list. Returns its id.
pub(crate) fn upsert_sc_playlist(
    tx: &Transaction,
    data: &ScPlaylistData,
    now: i64,
) -> Result<String> {
    let id = playlist_id_for_soundcloud(data.sc_playlist_id);
    tx.execute(
        "INSERT INTO sc_playlist (
             id, sc_playlist_id, title, owner, artwork_url, permalink_url, set_type, secret_token,
             is_private, is_own, is_liked, liked_at, track_count, last_modified, sort, sc_fetched_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT (id) DO UPDATE SET
             title = excluded.title, owner = excluded.owner, artwork_url = excluded.artwork_url,
             permalink_url = excluded.permalink_url, set_type = excluded.set_type,
             secret_token = excluded.secret_token, is_private = excluded.is_private,
             is_own = excluded.is_own, is_liked = excluded.is_liked, liked_at = excluded.liked_at,
             track_count = excluded.track_count, last_modified = excluded.last_modified,
             sort = excluded.sort, sc_fetched_at = excluded.sc_fetched_at",
        params![
            id,
            data.sc_playlist_id as i64,
            data.title,
            data.owner,
            data.artwork_url,
            data.permalink_url,
            data.set_type,
            data.secret_token,
            data.is_private,
            data.is_own,
            data.is_liked,
            data.liked_at,
            data.track_count as i64,
            data.last_modified,
            data.sort,
            now,
        ],
    )?;
    tx.execute(
        "DELETE FROM sc_playlist_track WHERE playlist_id = ?1",
        [&id],
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO sc_playlist_track (playlist_id, position, track_id) VALUES (?1, ?2, ?3)",
    )?;
    for (position, sc_track_id) in data.sc_track_ids.iter().enumerate() {
        insert.execute(params![
            id,
            position as i64,
            track_id_for_soundcloud(*sc_track_id)
        ])?;
    }
    // A playlist mirror's tracks are part of the library.
    tx.execute(
        "UPDATE track SET in_library = 1 WHERE in_library = 0
             AND id IN (SELECT track_id FROM sc_playlist_track WHERE playlist_id = ?1)",
        [&id],
    )?;
    Ok(id)
}

/// Removes a playlist mirror (and its track list). Returns its id.
pub(crate) fn remove_sc_playlist(tx: &Transaction, sc_playlist_id: u64) -> Result<String> {
    let id = playlist_id_for_soundcloud(sc_playlist_id);
    tx.execute("DELETE FROM sc_playlist WHERE id = ?1", [&id])?;
    Ok(id)
}

/// Every playlist mirror as stored, with its tracks, by SoundCloud id.
pub(crate) fn sc_playlist_data(conn: &Connection) -> Result<HashMap<u64, ScPlaylistData>> {
    let mut statement = conn.prepare(
        "SELECT id, sc_playlist_id, title, owner, artwork_url, permalink_url, set_type, secret_token,
                is_private, is_own, is_liked, liked_at, track_count, last_modified, sort
         FROM sc_playlist",
    )?;
    let rows: Vec<(String, ScPlaylistData)> = statement
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                ScPlaylistData {
                    sc_playlist_id: r.get::<_, i64>(1)? as u64,
                    title: r.get(2)?,
                    owner: r.get(3)?,
                    artwork_url: r.get(4)?,
                    permalink_url: r.get(5)?,
                    set_type: r.get(6)?,
                    secret_token: r.get(7)?,
                    is_private: r.get(8)?,
                    is_own: r.get(9)?,
                    is_liked: r.get(10)?,
                    liked_at: r.get(11)?,
                    track_count: r.get::<_, Option<i64>>(12)?.unwrap_or_default() as u64,
                    last_modified: r.get(13)?,
                    sort: r.get(14)?,
                    sc_track_ids: Vec::new(),
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut playlists = HashMap::new();
    for (id, mut data) in rows {
        data.sc_track_ids = sc_playlist_track_ids(conn, &id)?;
        playlists.insert(data.sc_playlist_id, data);
    }
    Ok(playlists)
}

/// Removes the mirrors of playlists not in `keep` (ids). Returns the removed ids.
pub(crate) fn remove_sc_playlists_except(
    tx: &Transaction,
    keep: &HashSet<String>,
) -> Result<Vec<String>> {
    let all: Vec<String> = tx
        .prepare("SELECT id FROM sc_playlist")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut removed = Vec::new();
    for id in all.into_iter().filter(|id| !keep.contains(id)) {
        tx.execute("DELETE FROM sc_playlist WHERE id = ?1", [&id])?;
        removed.push(id);
    }
    Ok(removed)
}

/// Own playlists first, then liked ones, each in SoundCloud's order.
pub(crate) fn list_sc_playlists(conn: &Connection) -> Result<Vec<ScPlaylist>> {
    let mut statement = conn.prepare(
        "SELECT id, sc_playlist_id, title, owner, artwork_url, permalink_url, set_type,
                is_private, is_own, is_liked, liked_at, track_count
         FROM sc_playlist ORDER BY is_own DESC, sort",
    )?;
    let playlists = statement
        .query_map([], |r| {
            Ok(ScPlaylist {
                id: r.get(0)?,
                sc_playlist_id: r.get::<_, i64>(1)? as u64,
                title: r.get(2)?,
                owner: r.get(3)?,
                artwork_url: r.get(4)?,
                permalink_url: r.get(5)?,
                set_type: r.get(6)?,
                is_private: r.get(7)?,
                is_own: r.get(8)?,
                is_liked: r.get(9)?,
                liked_at: r.get(10)?,
                track_count: r.get::<_, Option<i64>>(11)?.unwrap_or_default() as u64,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(playlists)
}

/// Liked tracks (not unliked since), newest like first, with when they were liked.
pub(crate) fn list_liked_tracks(conn: &Connection) -> Result<Vec<(Track, Option<String>)>> {
    let columns = track_columns("t");
    let mut statement = conn.prepare(&format!(
        "SELECT {columns}, l.liked_at FROM sc_like l JOIN track t ON t.id = l.track_id
         WHERE l.unliked_at IS NULL AND t.deleted_at IS NULL
         ORDER BY l.liked_at DESC, t.rowid DESC"
    ))?;
    let liked = statement
        .query_map([], |r| Ok((track_from_row(r)?, r.get(TRACK_COLUMN_COUNT)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(liked)
}

/// A playlist mirror's tracks, in order.
pub(crate) fn list_sc_playlist_tracks(conn: &Connection, playlist_id: &str) -> Result<Vec<Track>> {
    let columns = track_columns("t");
    let mut statement = conn.prepare(&format!(
        "SELECT {columns} FROM sc_playlist_track p JOIN track t ON t.id = p.track_id
         WHERE p.playlist_id = ?1 ORDER BY p.position"
    ))?;
    let tracks = statement
        .query_map([playlist_id], track_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(tracks)
}

/// The SoundCloud ids of a playlist mirror's tracks, in order.
pub(crate) fn sc_playlist_track_ids(conn: &Connection, playlist_id: &str) -> Result<Vec<u64>> {
    let ids = conn
        .prepare(
            "SELECT t.sc_track_id FROM sc_playlist_track p JOIN track t ON t.id = p.track_id
             WHERE p.playlist_id = ?1 ORDER BY p.position",
        )?
        .query_map([playlist_id], |r| r.get::<_, i64>(0))?
        .map(|id| id.map(|id| id as u64))
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

// ---- Feed --------------------------------------------------------------------

/// Adds a track to the feed unless it's already there from the same source. A track
/// already seen (e.g. posted, then reposted) arrives seen. Returns the track's id.
pub(crate) fn add_feed_item(tx: &Transaction, item: &FeedItemData, now: i64) -> Result<String> {
    let id = track_id_for_soundcloud(item.sc_track_id);
    tx.execute(
        "INSERT INTO feed_item (track_id, source, sc_created_at, seen, sc_user_name, added_at)
         VALUES (?1, ?2, ?3, coalesce((SELECT max(seen) FROM feed_item WHERE track_id = ?1), 0),
                 ?4, ?5)
         ON CONFLICT (track_id, source) DO NOTHING",
        params![id, item.source.as_str(), item.sc_created_at, item.by, now],
    )?;
    Ok(id)
}

/// Marks an feed track seen or new. Returns its id.
pub(crate) fn set_feed_seen(tx: &Transaction, sc_track_id: u64, seen: bool) -> Result<String> {
    let id = track_id_for_soundcloud(sc_track_id);
    tx.execute(
        "UPDATE feed_item SET seen = ?1 WHERE track_id = ?2",
        params![seen, id],
    )?;
    Ok(id)
}

/// The feed items stored: (SoundCloud track id, source).
pub(crate) fn feed_item_keys(conn: &Connection) -> Result<HashSet<(u64, FeedSource)>> {
    let keys = conn
        .prepare(
            "SELECT t.sc_track_id, f.source FROM feed_item f JOIN track t ON t.id = f.track_id",
        )?
        .query_map([], |r| {
            let source = match r.get::<_, String>(1)?.as_str() {
                "repost" => FeedSource::Repost,
                _ => FeedSource::Following,
            };
            Ok((r.get::<_, i64>(0)? as u64, source))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(keys)
}

/// Whether each feed track (SoundCloud id) was seen.
pub(crate) fn feed_seen(conn: &Connection) -> Result<HashMap<u64, bool>> {
    let seen = conn
        .prepare(
            "SELECT t.sc_track_id, max(f.seen) FROM feed_item f JOIN track t ON t.id = f.track_id
             GROUP BY f.track_id",
        )?
        .query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(seen)
}

/// When the newest feed item was posted (SoundCloud's time).
pub(crate) fn newest_feed_item(conn: &Connection) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT max(sc_created_at) FROM feed_item", [], |r| r.get(0))?)
}

/// The feed, one row per track, most recently posted first; with `unseen_only`, only
/// tracks not seen yet. At most `limit` tracks.
pub(crate) fn list_feed(
    conn: &Connection,
    unseen_only: bool,
    limit: u64,
) -> Result<Vec<(Track, FeedEntry)>> {
    let columns = track_columns("t");
    // A track posted by someone followed isn't shown as a repost, even if reposted too.
    let mut statement = conn.prepare(&format!(
        "SELECT {columns}, max(f.sc_created_at) AS posted,
                CASE WHEN max(f.source = 'following') THEN NULL
                     ELSE max(CASE WHEN f.source = 'repost' THEN f.sc_user_name END) END,
                max(f.seen)
         FROM feed_item f JOIN track t ON t.id = f.track_id
         WHERE t.deleted_at IS NULL
         GROUP BY f.track_id
         HAVING ?1 = 0 OR max(f.seen) = 0
         ORDER BY posted DESC, max(f.added_at) DESC
         LIMIT ?2"
    ))?;
    let feed = statement
        .query_map(params![unseen_only, limit as i64], |r| {
            Ok((
                track_from_row(r)?,
                FeedEntry {
                    posted_at: r.get(TRACK_COLUMN_COUNT)?,
                    reposted_by: r.get(TRACK_COLUMN_COUNT + 1)?,
                    seen: r.get(TRACK_COLUMN_COUNT + 2)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(feed)
}

/// Number of feed tracks not seen yet.
pub(crate) fn count_unseen_feed(conn: &Connection) -> Result<u64> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM (
             SELECT f.track_id FROM feed_item f JOIN track t ON t.id = f.track_id
             WHERE t.deleted_at IS NULL GROUP BY f.track_id HAVING max(f.seen) = 0)",
        [],
        |r| r.get(0),
    )?;
    Ok(count as u64)
}

const TRACK_COLUMNS: &str =
    "id, created_at, updated_at, sc_track_id, sc_available, sc_permalink_url,
    sc_user_name, sc_title, sc_artist, sc_artwork_url, sc_genre, sc_bpm, sc_duration_ms, sc_policy,
    sc_downloadable, sc_purchase_url, sc_purchase_title, title_override, artist_override, remixer,
    bpm, musical_key, energy, rating, color, comment, play_count, last_played_at, sc_playability,
    sc_drm_only, in_library, sc_label_name";
/// Number of columns in [`track_columns`] (extra columns of a query come after them).
const TRACK_COLUMN_COUNT: usize = 37;

/// The select list for [`track_from_row`], with every column of the `track` table
/// (aliased `alias`) plus the ids of its live user tags, in display order, and when it
/// was liked (if it still is), and the format, quality and source of its local file (if linked).
fn track_columns(alias: &str) -> String {
    let columns = TRACK_COLUMNS
        .split(',')
        .map(|c| format!("{alias}.{}", c.trim()))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{columns}, (SELECT group_concat(x.id) FROM (
            SELECT g.id AS id FROM track_tag tt
            JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
            WHERE tt.track_id = {alias}.id
            ORDER BY g.sort, g.name) x),
        {liked},
        (SELECT f.format FROM track_file f WHERE f.track_id = {alias}.id),
        (SELECT f.lossless FROM track_file f WHERE f.track_id = {alias}.id),
        (SELECT f.source FROM track_file f WHERE f.track_id = {alias}.id)",
        liked = liked_at_expr(alias)
    )
}

/// SQL for when the track (aliased `alias`) was liked, `NULL` if it isn't liked.
fn liked_at_expr(alias: &str) -> String {
    format!(
        "(SELECT l.liked_at FROM sc_like l WHERE l.track_id = {alias}.id AND l.unliked_at IS NULL)"
    )
}

fn track_from_row(row: &Row) -> rusqlite::Result<Track> {
    track_from_row_at(row, 0)
}

/// A row read from column `at` on.
struct Cols<'a> {
    row: &'a Row<'a>,
    at: usize,
}

impl Cols<'_> {
    fn get<T: rusqlite::types::FromSql>(&self, i: usize) -> rusqlite::Result<T> {
        self.row.get(self.at + i)
    }
}

/// Like [`track_from_row`] for a select list that starts at column `at`.
fn track_from_row_at(row: &Row, at: usize) -> rusqlite::Result<Track> {
    let row = Cols { row, at };
    let lossless = row.get::<Option<bool>>(35)?;
    let source = row.get::<Option<String>>(36)?;
    Ok(Track {
        id: row.get(0)?,
        created_at: row.get(1)?,
        updated_at: row.get(2)?,
        sc_track_id: row.get::<Option<i64>>(3)?.map(|v| v as u64),
        sc_available: row.get(4)?,
        sc_permalink_url: row.get(5)?,
        sc_user_name: row.get(6)?,
        sc_title: row.get(7)?,
        sc_artist: row.get(8)?,
        sc_artwork_url: row.get(9)?,
        sc_genre: row.get(10)?,
        sc_bpm: row.get(11)?,
        sc_duration_ms: row.get::<Option<i64>>(12)?.map(|v| v as u64),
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
        sc_playability: row.get(28)?,
        sc_drm_only: row.get(29)?,
        in_library: row.get(30)?,
        sc_label_name: row.get(31)?,
        tag_ids: row
            .get::<Option<String>>(32)?
            .map(|ids| ids.split(',').map(str::to_owned).collect())
            .unwrap_or_default(),
        liked_at: row.get(33)?,
        local_file: row.get::<Option<String>>(34)?.map(|format| LocalFile {
            format,
            lossless,
            source: source.unwrap_or_default(),
        }),
    })
}

pub(crate) fn get_track(conn: &Connection, id: &str) -> Result<Option<Track>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM track WHERE id = ?1 AND deleted_at IS NULL",
                track_columns("track")
            ),
            [id],
            track_from_row,
        )
        .optional()?)
}

/// A subquery (one `?`: a tag id) of the ids of that live tag and its live descendants.
/// Not correlated, so SQLite evaluates it once per query.
const SUBTREE_OF_ONE: &str = "WITH RECURSIVE sub(id) AS (\
     SELECT id FROM tag WHERE id = ? AND deleted_at IS NULL \
     UNION ALL SELECT t.id FROM tag t JOIN sub ON t.parent_id = sub.id \
     WHERE t.deleted_at IS NULL) SELECT id FROM sub";

/// The FTS5 `MATCH` string for a search box text: every run of letters and digits in it becomes a
/// quoted prefix term (`"run"*`), so each must start some token of the track (case- and
/// diacritic-insensitive), in any order. The text is split like the index tokenizes, so
/// "jea-mi" finds "Jean-Michel"; characters that are no letter or digit never reach FTS5, so
/// its syntax can't be triggered. `None` if no run is left.
pub(crate) fn search_match(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        // Combining accents (as in decomposed "é") are part of a token in the index too.
        .split(|c: char| !c.is_alphanumeric() && !('\u{300}'..='\u{36f}').contains(&c))
        .filter(|piece| !piece.is_empty())
        .map(|piece| format!("\"{piece}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// A bound pair in order: swapped when reversed.
fn ordered<T: PartialOrd>(min: Option<T>, max: Option<T>) -> (Option<T>, Option<T>) {
    match (min, max) {
        (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
        pair => pair,
    }
}

/// Appends the conditions of a value filter to `clause` (keys go to `params`; numbers are
/// inlined, which is safe).
fn push_value_filter(clause: &mut String, params: &mut Vec<String>, values: &ValueFilter) {
    let (bpm_min, bpm_max) = ordered(
        values.bpm_min.filter(|v| v.is_finite()),
        values.bpm_max.filter(|v| v.is_finite()),
    );
    // The same expression the BPM sort uses.
    let bpm = "NULLIF(COALESCE(bpm, sc_bpm), 0)";
    if let Some(min) = bpm_min {
        clause.push_str(&format!(" AND {bpm} >= {min}"));
    }
    if let Some(max) = bpm_max {
        clause.push_str(&format!(" AND {bpm} <= {max}"));
    }
    if !values.keys.is_empty() {
        let mut keys: Vec<String> = values
            .keys
            .iter()
            .filter_map(|k| crate::music_key::parse_key(k))
            .collect();
        keys.sort();
        keys.dedup();
        if keys.is_empty() {
            // Keys were asked for but none is a key: match nothing rather than everything.
            clause.push_str(" AND 0");
        } else {
            clause.push_str(&format!(
                " AND musical_key IN ({})",
                vec!["?"; keys.len()].join(",")
            ));
            params.extend(keys);
        }
    }
    for (column, min, max) in [
        ("energy", values.energy_min, values.energy_max),
        ("rating", values.rating_min, values.rating_max),
    ] {
        let (min, max) = ordered(min, max);
        if let Some(min) = min {
            clause.push_str(&format!(" AND {column} >= {min}"));
        }
        if let Some(max) = max {
            clause.push_str(&format!(" AND {column} <= {max}"));
        }
    }
}

/// SQL condition (and its parameters) matching library tracks in `scope` that pass the
/// filter and match the text `query` in the full-text index (see [`search_match`]).
fn filter_clause(
    query: Option<&str>,
    scope: &TrackScope,
    filter: &TrackFilter,
) -> (String, Vec<String>) {
    let tag_filter = &filter.tags;
    let mut clause = String::from("deleted_at IS NULL AND in_library = 1");
    let mut params = Vec::new();
    match scope {
        TrackScope::All => {}
        TrackScope::NotHeard { as_of: None } => clause.push_str(" AND play_count = 0"),
        // The mark is a number, so inlining it is safe.
        TrackScope::NotHeard { as_of: Some(mark) } => clause.push_str(&format!(
            " AND NOT EXISTS (SELECT 1 FROM play_history ph \
             WHERE ph.track_id = track.id AND ph.rowid <= {mark})"
        )),
        TrackScope::Untagged { as_of } => {
            clause.push_str(
                " AND NOT EXISTS (SELECT 1 FROM track_tag tt \
                 JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL \
                 WHERE tt.track_id = track.id",
            );
            if let Some(mark) = as_of {
                clause.push_str(&format!(" AND tt.created_at <= {mark}"));
            }
            clause.push(')');
        }
        TrackScope::Tag { tag_id } => {
            clause.push_str(&format!(
                " AND track.id IN (SELECT tt.track_id FROM track_tag tt \
                 JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL \
                 WHERE tt.tag_id IN ({SUBTREE_OF_ONE}))"
            ));
            params.push(tag_id.clone());
        }
    }
    let mut tag_ids: Vec<&String> = tag_filter.tag_ids.iter().collect();
    tag_ids.sort();
    tag_ids.dedup();
    if !tag_ids.is_empty() {
        if tag_filter.match_all {
            // Every requested tag (or something below it) must be on the track.
            for _ in &tag_ids {
                clause.push_str(&format!(
                    " AND track.id IN (SELECT tt.track_id FROM track_tag tt \
                     JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL \
                     WHERE tt.tag_id IN ({SUBTREE_OF_ONE}))"
                ));
            }
        } else {
            let seeds = vec!["(?)"; tag_ids.len()].join(",");
            clause.push_str(&format!(
                " AND track.id IN (SELECT tt.track_id FROM track_tag tt \
                 JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL \
                 WHERE tt.tag_id IN (\
                 WITH RECURSIVE sub(id) AS (\
                 SELECT id FROM tag WHERE deleted_at IS NULL AND id IN (VALUES {seeds}) \
                 UNION ALL SELECT t.id FROM tag t JOIN sub ON t.parent_id = sub.id \
                 WHERE t.deleted_at IS NULL) SELECT id FROM sub))"
            ));
        }
        params.extend(tag_ids.into_iter().cloned());
    }
    push_value_filter(&mut clause, &mut params, &filter.values);
    if let Some(text) = query.and_then(search_match) {
        clause
            .push_str(" AND track.rowid IN (SELECT rowid FROM track_fts WHERE track_fts MATCH ?)");
        params.push(text);
    }
    (clause, params)
}

pub(crate) fn count_tracks(
    conn: &Connection,
    query: Option<&str>,
    scope: TrackScope,
    filter: &TrackFilter,
) -> Result<u64> {
    let (clause, words) = filter_clause(query, &scope, filter);
    let count: i64 = conn.query_row(
        &format!("SELECT count(*) FROM track WHERE {clause}"),
        rusqlite::params_from_iter(words.iter()),
        |r| r.get(0),
    )?;
    Ok(count as u64)
}

/// The artwork URLs of the library's tracks, newest first, each once.
pub(crate) fn artwork_urls(conn: &Connection) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT sc_artwork_url FROM track
         WHERE deleted_at IS NULL AND in_library = 1 AND sc_artwork_url IS NOT NULL
         ORDER BY created_at DESC, rowid DESC",
    )?;
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    for url in statement.query_map([], |r| r.get::<_, String>(0))? {
        let url = url?;
        if seen.insert(url.clone()) {
            urls.push(url);
        }
    }
    Ok(urls)
}

/// The `ORDER BY` terms of a sort (columns of `track`, unaliased), empty values last in
/// both directions, then newest first so paging by offset is stable.
fn order_clause(sort: Option<TrackSort>) -> String {
    const NATURAL: &str = "created_at DESC, rowid DESC";
    let Some(TrackSort { column, descending }) = sort else {
        return NATURAL.to_string();
    };
    let direction = if descending { "DESC" } else { "ASC" };
    let liked = liked_at_expr("track");
    let terms: Vec<String> = match column {
        SortColumn::Key => vec![
            "NULLIF(CAST(rtrim(musical_key, 'AB') AS INTEGER), 0)".to_string(),
            "substr(musical_key, -1)".to_string(),
        ],
        SortColumn::Title => {
            vec!["NULLIF(COALESCE(title_override, sc_title), '') COLLATE NOCASE".into()]
        }
        // Like `Track::artist`.
        SortColumn::Artist => vec![
            "NULLIF(COALESCE(artist_override, NULLIF(trim(sc_artist), ''), sc_user_name), '') \
             COLLATE NOCASE"
                .into(),
        ],
        SortColumn::Bpm => vec!["NULLIF(COALESCE(bpm, sc_bpm), 0)".into()],
        SortColumn::Energy => vec!["energy".into()],
        SortColumn::Rating => vec!["rating".into()],
        SortColumn::Color => vec!["NULLIF(color, '')".into()],
        SortColumn::Genre => vec!["NULLIF(trim(sc_genre), '') COLLATE NOCASE".into()],
        SortColumn::Duration => vec!["NULLIF(sc_duration_ms, 0)".into()],
        SortColumn::PlayCount => vec!["NULLIF(play_count, 0)".into()],
        SortColumn::LastPlayed => vec!["last_played_at".into()],
        SortColumn::Liked => vec![liked],
        SortColumn::Comment => vec!["NULLIF(comment, '') COLLATE NOCASE".into()],
    };
    let mut clause = terms
        .iter()
        .map(|term| format!("{term} {direction} NULLS LAST"))
        .collect::<Vec<_>>()
        .join(", ");
    clause.push_str(", ");
    clause.push_str(NATURAL);
    clause
}

/// A page of tracks, newest first unless sorted (for the library table: fetch only
/// what's visible).
pub(crate) fn list_tracks(
    conn: &Connection,
    query: Option<&str>,
    scope: TrackScope,
    filter: &TrackFilter,
    sort: Option<TrackSort>,
    offset: u64,
    limit: u64,
) -> Result<Vec<Track>> {
    let rowids = order_rowids(conn, query, scope, filter, sort, Some((offset, limit)))?;
    tracks_by_rowids(conn, &rowids)
}

/// The rowids of the tracks matching `query`, `scope` and `filter`, in the order of `sort`: all of
/// them, or one `(offset, limit)` page. Sorting only needs the rowids (the full select
/// list has subqueries that would otherwise run for every row before the sort).
pub(crate) fn order_rowids(
    conn: &Connection,
    query: Option<&str>,
    scope: TrackScope,
    filter: &TrackFilter,
    sort: Option<TrackSort>,
    page: Option<(u64, u64)>,
) -> Result<Vec<i64>> {
    let (clause, words) = filter_clause(query, &scope, filter);
    // Offset and limit are numbers, so inlining them is safe; the text goes in as parameters.
    let paging = page
        .map(|(offset, limit)| format!(" LIMIT {limit} OFFSET {offset}"))
        .unwrap_or_default();
    Ok(conn
        .prepare(&format!(
            "SELECT rowid FROM track WHERE {clause} ORDER BY {order}{paging}",
            order = order_clause(sort),
        ))?
        .query_map(rusqlite::params_from_iter(words.iter()), |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The tracks with these rowids, in the order given (tracks that are gone are left out).
pub(crate) fn tracks_by_rowids(conn: &Connection, rowids: &[i64]) -> Result<Vec<Track>> {
    let mut rows: HashMap<i64, Track> = HashMap::new();
    // Chunked to stay under SQLite's limit on the length of a statement's list.
    for chunk in rowids.chunks(500) {
        let list = chunk
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let found: Vec<(i64, Track)> = conn
            .prepare(&format!(
                "SELECT track.rowid, {columns} FROM track WHERE track.rowid IN ({list})",
                columns = track_columns("track"),
            ))?
            .query_map([], |r| Ok((r.get(0)?, track_from_row_at(r, 1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows.extend(found);
    }
    Ok(rowids.iter().filter_map(|id| rows.remove(id)).collect())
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

/// The timestamp of the newest change-log entry.
pub(crate) fn last_hlc(conn: &Connection) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT hlc FROM change_log ORDER BY seq DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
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

#[cfg(test)]
mod tests {
    use super::search_match;

    #[test]
    fn builds_quoted_prefix_terms() {
        assert_eq!(search_match("tech house").unwrap(), r#""tech"* "house"*"#);
        assert_eq!(search_match("  a-b ").unwrap(), r#""a"* "b"*"#);
        assert_eq!(search_match("jea-mi").unwrap(), r#""jea"* "mi"*"#);
        assert_eq!(search_match("label_up").unwrap(), r#""label"* "up"*"#);
        assert_eq!(search_match(r#"say "hi""#).unwrap(), r#""say"* "hi"*"#);
        assert_eq!(
            search_match("AND NEAR ^x").unwrap(),
            r#""AND"* "NEAR"* "x"*"#
        );
    }

    #[test]
    fn drops_what_is_no_letter_or_digit() {
        assert_eq!(search_match("- house *").unwrap(), r#""house"*"#);
        assert_eq!(search_match(""), None);
        assert_eq!(search_match(" - ( ) \" "), None);
    }
}
