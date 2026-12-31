//! Searching SoundCloud and YouTube, and recognizing pasted SoundCloud links.

use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::view::{PlaylistRow, TrackRow};
use scdj_soundcloud::{ScResolved, ScTrack, SoundCloudSource, soundcloud_link};
use tauri::State;
use tracing::warn;

use super::{CmdResult, err, youtube};
use crate::dto::{ResolvedKind, SearchResults, TrackPage, UserRow};
use crate::state::{AppState, lock};

/// Tracks per search page.
const SEARCH_TRACKS: usize = 50;
/// People and playlists shown for a search.
const SEARCH_OTHERS: usize = 20;

/// Searches SoundCloud and YouTube for tracks, people, and playlists. A pasted
/// soundcloud.com link is resolved instead: the result says what it pointed to.
#[tauri::command]
pub async fn search_soundcloud(
    state: State<'_, AppState>,
    query: String,
) -> CmdResult<SearchResults> {
    let query = query.trim();
    if query.is_empty() {
        return Err("Type something to search for.".into());
    }
    let client = state.client();
    let mut results = SearchResults {
        tracks: Vec::new(),
        more_tracks: false,
        users: Vec::new(),
        playlists: Vec::new(),
        resolved: None,
    };
    if let Some(url) = soundcloud_link(query) {
        match client.resolve_url(&url).await.map_err(err)? {
            ScResolved::Track(track) => {
                results.tracks = live_rows(&state, unliked(std::slice::from_ref(&track)));
                results.resolved = Some(ResolvedKind::Track);
            }
            ScResolved::User(user) => {
                results.users.push(UserRow::from(&user));
                results.resolved = Some(ResolvedKind::User);
            }
            ScResolved::Playlist(playlist) => {
                results.playlists.push(PlaylistRow::new(&playlist, None));
                lock(&state.playlists).insert(playlist.id, playlist);
                results.resolved = Some(ResolvedKind::Playlist);
            }
        }
    } else {
        // Alongside SoundCloud's requests, so that it takes no extra time.
        let youtube =
            tauri::async_runtime::spawn(youtube::search(state.youtube.clone(), query.to_string()));
        let tracks = client
            .search_tracks(query, 0, SEARCH_TRACKS)
            .await
            .map_err(err)?;
        results.tracks = live_rows(&state, unliked(&tracks.items));
        results.more_tracks = tracks.more;
        // People and playlists are extras: a failure there doesn't fail the search.
        match client.search_users(query, SEARCH_OTHERS).await {
            Ok(users) => results.users = users.iter().map(UserRow::from).collect(),
            Err(e) => warn!(error = %e, "searching people failed"),
        }
        match client.search_playlists(query, SEARCH_OTHERS).await {
            Ok(playlists) => {
                results.playlists = playlists
                    .iter()
                    .map(|p| PlaylistRow::new(p, None))
                    .collect();
                let mut cache = lock(&state.playlists);
                for playlist in playlists {
                    cache.insert(playlist.id, playlist);
                }
            }
            Err(e) => warn!(error = %e, "searching playlists failed"),
        }
        youtube.await.map_err(err)?.add_to(&mut results, &state);
    }
    state.remember_client_id().await;
    Ok(results)
}

/// The next page of tracks of a search (`offset`: how many are shown already).
#[tauri::command]
pub async fn search_more_tracks(
    state: State<'_, AppState>,
    query: String,
    offset: usize,
) -> CmdResult<TrackPage> {
    let page = state
        .client()
        .search_tracks(query.trim(), offset, SEARCH_TRACKS)
        .await
        .map_err(err)?;
    Ok(TrackPage {
        tracks: live_rows(&state, unliked(&page.items)),
        more: page.more,
    })
}

/// Rows for tracks loaded from SoundCloud (each with when it was liked, if known),
/// remembered for playing, downloading, and the detail panel. Tracks the library has get
/// what it knows about them (the user's own data, plays); without a library they don't.
pub(super) fn live_rows<'a>(
    state: &AppState,
    tracks: impl Iterator<Item = (&'a ScTrack, Option<String>)>,
) -> Vec<TrackRow> {
    let (tracks, liked_at): (Vec<&ScTrack>, Vec<_>) = tracks.unzip();
    state.remember_tracks(tracks.iter().copied());
    let ids: Vec<String> = tracks
        .iter()
        .map(|t| track_id_for_soundcloud(t.id))
        .collect();
    let stored = state
        .library()
        .ok()
        .and_then(|library| library.tracks_by_ids(&ids).ok())
        .unwrap_or_default();
    let drm_results = lock(&state.drm_results);
    tracks
        .iter()
        .zip(liked_at)
        .zip(&ids)
        .map(|((track, liked_at), id)| {
            let mut row = TrackRow::new(track, liked_at);
            let mut drm_only = drm_results.get(&track.id).copied();
            if let Some(stored) = stored.get(id) {
                row.set_user_fields(stored);
                drm_only = drm_only.or(stored.sc_drm_only);
            }
            row.with_drm_result(drm_only)
        })
        .collect()
}

fn unliked(tracks: &[ScTrack]) -> impl Iterator<Item = (&ScTrack, Option<String>)> {
    tracks.iter().map(|track| (track, None))
}
