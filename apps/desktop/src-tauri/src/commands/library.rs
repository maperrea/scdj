//! Local library reads and writes, and loading likes and playlists from SoundCloud.

use scdj_soundcloud::{ScTrack, SoundCloudSource, parse_tag_list};
use tauri::State;

use super::session::target_user;
use super::{CmdResult, err};
use crate::dto::{
    CrateRef, LibraryInfo, LibraryScope, LinkedAccount, PlaylistRef, PlaylistRow, Playlists,
    TagFilterDto, TrackDetails, TrackRow, TrackSortDto, ValueFilterDto,
};
use crate::state::{AppState, lock};

/// The tag and value filters of a listing as one core filter.
fn track_filter(
    tags: Option<TagFilterDto>,
    values: Option<ValueFilterDto>,
) -> scdj_core::TrackFilter {
    scdj_core::TrackFilter {
        tags: tags.unwrap_or_default().into(),
        values: values.unwrap_or_default().into(),
    }
}

/// Number of tracks in the local library, optionally only those matching `query`.
#[tauri::command]
pub async fn library_count(
    state: State<'_, AppState>,
    query: Option<String>,
    scope: Option<LibraryScope>,
    tag_filter: Option<TagFilterDto>,
    value_filter: Option<ValueFilterDto>,
) -> CmdResult<u64> {
    let library = state.library()?;
    library
        .track_count(
            query.as_deref(),
            scope.unwrap_or_default().into(),
            &track_filter(tag_filter, value_filter),
        )
        .map_err(err)
}

/// A mark of the play history now, for "not heard" lists that must not shift.
#[tauri::command]
pub async fn play_history_mark(state: State<'_, AppState>) -> CmdResult<i64> {
    state.library()?.play_history_mark().map_err(err)
}

/// A mark of the time now, for "untagged" lists that must not shift while tagging.
#[tauri::command]
pub async fn tag_mark(state: State<'_, AppState>) -> CmdResult<i64> {
    Ok(state.library()?.tag_mark())
}

/// A page of the local library, newest first unless `sort` is given; the table asks
/// only for what's visible.
// Tauri passes each argument by name, so they can't be bundled into one.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn library_page(
    state: State<'_, AppState>,
    query: Option<String>,
    scope: Option<LibraryScope>,
    tag_filter: Option<TagFilterDto>,
    value_filter: Option<ValueFilterDto>,
    sort: Option<TrackSortDto>,
    offset: u64,
    limit: u64,
) -> CmdResult<Vec<TrackRow>> {
    let library = state.library()?;
    let tracks = library
        .tracks(
            query.as_deref(),
            scope.unwrap_or_default().into(),
            &track_filter(tag_filter, value_filter),
            sort.map(Into::into),
            offset,
            limit.min(1_000),
        )
        .map_err(err)?;
    Ok(tracks.iter().map(|t| state.library_row(t)).collect())
}

/// The whole listing as a snapshot: the ids of all tracks matching `query`, `scope`,
/// `tag_filter` and `value_filter` in the order of `sort`. A sorted list pages from it (see `library_rows`), so rows
/// don't skip or repeat when their sort values change while it is shown.
#[tauri::command]
pub async fn library_order(
    state: State<'_, AppState>,
    query: Option<String>,
    scope: Option<LibraryScope>,
    tag_filter: Option<TagFilterDto>,
    value_filter: Option<ValueFilterDto>,
    sort: Option<TrackSortDto>,
) -> CmdResult<Vec<i64>> {
    state
        .library()?
        .track_order(
            query.as_deref(),
            scope.unwrap_or_default().into(),
            &track_filter(tag_filter, value_filter),
            sort.map(Into::into),
        )
        .map_err(err)
}

/// The rows for ids from `library_order`, in the order given.
#[tauri::command]
pub async fn library_rows(state: State<'_, AppState>, ids: Vec<i64>) -> CmdResult<Vec<TrackRow>> {
    if ids.len() > 1_000 {
        return Err("Too many rows at once".to_string());
    }
    let library = state.library()?;
    let tracks = library.tracks_by_rowids(&ids).map_err(err)?;
    Ok(tracks.iter().map(|t| state.library_row(t)).collect())
}

/// Details of a track for the detail panel: what the library has, plus what tracks
/// loaded from SoundCloud this session add (description, play counts). Never asks
/// SoundCloud, so it works offline.
#[tauri::command]
pub async fn track_details(state: State<'_, AppState>, track_id: u64) -> CmdResult<TrackDetails> {
    let live = lock(&state.tracks)
        .get(&track_id)
        .cloned()
        .filter(|t| !t.stub);
    let (stored, extras) = match state.library() {
        Ok(library) => (
            library
                .track(&scdj_core::ids::track_id_for_soundcloud(track_id))
                .map_err(err)?,
            library.track_extras(track_id).map_err(err)?,
        ),
        Err(_) => (None, None),
    };
    let extras = extras.unwrap_or_default();
    let mut details = TrackDetails {
        id: track_id,
        in_library: stored.is_some(),
        uploader: stored.as_ref().and_then(|t| t.sc_user_name.clone()),
        tags: extras
            .sc_tag_list
            .as_deref()
            .map(parse_tag_list)
            .unwrap_or_default(),
        label: extras.sc_label_name.clone(),
        released: extras.sc_release_year.map(|y| y.to_string()),
        bpm: stored.as_ref().and_then(|t| t.effective_bpm()),
        liked_at: extras.liked_at.clone(),
        playlists: extras
            .playlists
            .iter()
            .map(|(id, title)| PlaylistRef {
                id: *id,
                title: title.clone(),
            })
            .collect(),
        crates: crate_refs(&state, track_id),
        ..TrackDetails::default()
    };
    // SoundCloud's data as loaded this session is fresher and has more.
    if let Some(track) = live {
        if let Some(uploader) = &track.uploader {
            details.uploader = Some(uploader.username.clone());
            details.uploader_url = uploader.permalink_url.clone();
        }
        if let Some(tags) = track.tag_list.as_deref() {
            details.tags = parse_tag_list(tags);
        }
        details.label = track.label_name.clone().or(details.label);
        details.released = track.release_date.clone().or(details.released);
        details.uploaded_at = track.created_at.clone();
        details.description = track.description.clone();
        details.plays = track.playback_count;
        details.likes = track.likes_count;
    }
    Ok(details)
}

/// The crates a track (SoundCloud id) is in, with their paths.
fn crate_refs(state: &AppState, track_id: u64) -> Vec<CrateRef> {
    let Ok(library) = state.library() else {
        return Vec::new();
    };
    let (Ok(all), Ok(ids)) = (
        library.crates(),
        library.crate_ids_for_track(&scdj_core::ids::track_id_for_soundcloud(track_id)),
    ) else {
        return Vec::new();
    };
    let path = |id: &str| -> String {
        let mut names = Vec::new();
        let mut at = all.iter().find(|c| c.id == id);
        while let Some(item) = at {
            names.push(item.name.as_str());
            at = item
                .parent_id
                .as_deref()
                .and_then(|p| all.iter().find(|c| c.id == p));
            if names.len() > 32 {
                break;
            }
        }
        names.reverse();
        names.join(" › ")
    };
    ids.iter()
        .filter_map(|id| all.iter().find(|c| c.id == *id))
        .map(|c| CrateRef {
            id: c.id.clone(),
            name: c.name.clone(),
            path: path(&c.id),
        })
        .collect()
}

/// The SoundCloud account the library belongs to, if anything was imported yet.
#[tauri::command]
pub async fn library_info(state: State<'_, AppState>) -> CmdResult<LibraryInfo> {
    let library = state.library()?;
    let account = library.linked_account().map_err(err)?;
    Ok(LibraryInfo {
        account: account.map(|a| LinkedAccount {
            id: a.sc_user_id,
            username: a.username,
            permalink_url: a.permalink_url,
        }),
        feed_unseen: library.feed_unseen_count().map_err(err)?,
    })
}

/// Most feed tracks listed at once.
const FEED_LIMIT: u64 = 2_000;

/// The feed, most recently posted first: what's not seen yet, or with `all`, everything
/// (no network needed).
#[tauri::command]
pub async fn library_feed(state: State<'_, AppState>, all: bool) -> CmdResult<Vec<TrackRow>> {
    let feed = state.library()?.feed(!all, FEED_LIMIT).map_err(err)?;
    Ok(feed
        .into_iter()
        .map(|(track, entry)| TrackRow {
            feed: Some(entry.into()),
            ..state.library_row(&track)
        })
        .collect())
}

/// Puts tracks (e.g. from the feed) into the library. Returns how many tracks the
/// library has now.
#[tauri::command]
pub async fn add_to_library(state: State<'_, AppState>, track_ids: Vec<u64>) -> CmdResult<u64> {
    // Tracks found this session (search, links) may not be stored yet.
    let found: Vec<ScTrack> = {
        let cache = lock(&state.tracks);
        track_ids
            .iter()
            .filter_map(|id| cache.get(id).cloned())
            .collect()
    };
    let mut library = state.library()?;
    library.add_sc_tracks_to_library(&found).map_err(err)?;
    library.add_to_library(&track_ids).map_err(err)?;
    library
        .track_count(None, scdj_core::TrackScope::All, &Default::default())
        .map_err(err)
}

/// Marks feed tracks seen (or new again). Returns how many are left unseen.
#[tauri::command]
pub async fn set_feed_seen(
    state: State<'_, AppState>,
    track_ids: Vec<u64>,
    seen: bool,
) -> CmdResult<u64> {
    let mut library = state.library()?;
    library.mark_feed_seen(&track_ids, seen).map_err(err)?;
    library.feed_unseen_count().map_err(err)
}

/// The imported likes, newest first (no network needed).
#[tauri::command]
pub async fn library_likes(state: State<'_, AppState>) -> CmdResult<Vec<TrackRow>> {
    let liked = state.library()?.liked_tracks().map_err(err)?;
    Ok(liked
        .iter()
        .map(|(track, liked_at)| TrackRow {
            liked_at: liked_at.clone(),
            ..state.library_row(track)
        })
        .collect())
}

/// The imported playlist mirrors: own ones, then liked ones (a liked own playlist is
/// listed once, as own).
#[tauri::command]
pub async fn library_playlists(state: State<'_, AppState>) -> CmdResult<Playlists> {
    let playlists = state.library()?.sc_playlists().map_err(err)?;
    Ok(Playlists {
        own: playlists
            .iter()
            .filter(|p| p.is_own)
            .map(PlaylistRow::from_library)
            .collect(),
        liked: playlists
            .iter()
            .filter(|p| p.is_liked && !p.is_own)
            .map(PlaylistRow::from_library)
            .collect(),
    })
}

/// The tracks of an imported playlist, in order (by SoundCloud playlist id).
#[tauri::command]
pub async fn library_playlist_tracks(
    state: State<'_, AppState>,
    playlist_id: u64,
) -> CmdResult<Vec<TrackRow>> {
    let tracks = state
        .library()?
        .sc_playlist_tracks(playlist_id)
        .map_err(err)?;
    Ok(tracks.iter().map(|t| state.library_row(t)).collect())
}

#[tauri::command]
pub async fn load_likes(
    state: State<'_, AppState>,
    profile: Option<String>,
) -> CmdResult<Vec<TrackRow>> {
    let client = state.client();
    let user = target_user(&client, profile.as_deref()).await?;
    let likes = client.track_likes(user.id, None).await.map_err(err)?;
    state.remember_client_id().await;
    state.remember_tracks(likes.iter().map(|l| &l.track));
    let mut rows: Vec<TrackRow> = likes
        .iter()
        .map(|like| state.track_row(&like.track, like.liked_at.clone()))
        .collect();
    crate::track_meta::fill_user_fields(&state, &mut rows);
    Ok(rows)
}

#[tauri::command]
pub async fn load_playlists(
    state: State<'_, AppState>,
    profile: Option<String>,
) -> CmdResult<Playlists> {
    let client = state.client();
    let user = target_user(&client, profile.as_deref()).await?;
    let own = client.user_playlists(user.id).await.map_err(err)?;
    let liked = client.playlist_likes(user.id).await.map_err(err)?;
    {
        let mut cache = lock(&state.playlists);
        for playlist in own.iter().chain(liked.iter().map(|l| &l.playlist)) {
            cache.insert(playlist.id, playlist.clone());
        }
    }
    Ok(Playlists {
        own: own.iter().map(|p| PlaylistRow::new(p, None)).collect(),
        liked: liked
            .iter()
            .map(|l| PlaylistRow::new(&l.playlist, l.liked_at.clone()))
            .collect(),
    })
}

#[tauri::command]
pub async fn load_playlist_tracks(
    state: State<'_, AppState>,
    playlist_id: u64,
) -> CmdResult<Vec<TrackRow>> {
    let client = state.client();
    let cached = lock(&state.playlists).get(&playlist_id).cloned();
    let mut playlist = match cached {
        Some(playlist) => playlist,
        None => client.playlist(playlist_id).await.map_err(err)?,
    };
    playlist.tracks = client.playlist_tracks(&playlist).await.map_err(err)?;
    state.remember_tracks(playlist.tracks.iter());
    let mut rows: Vec<TrackRow> = playlist
        .tracks
        .iter()
        .map(|t| state.track_row(t, None))
        .collect();
    crate::track_meta::fill_user_fields(&state, &mut rows);
    lock(&state.playlists).insert(playlist.id, playlist);
    Ok(rows)
}
