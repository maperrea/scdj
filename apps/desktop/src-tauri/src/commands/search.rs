//! Searching SoundCloud, and recognizing pasted SoundCloud links.

use scdj_soundcloud::{ScResolved, ScTrack, SoundCloudSource};
use tauri::State;
use tracing::warn;

use super::{CmdResult, err};
use crate::dto::{PlaylistRow, ResolvedKind, SearchResults, TrackPage, TrackRow, UserRow};
use crate::state::{AppState, lock};

/// Tracks per search page.
const SEARCH_TRACKS: usize = 50;
/// People and playlists shown for a search.
const SEARCH_OTHERS: usize = 20;

/// Searches SoundCloud for tracks, people, and playlists. A pasted soundcloud.com link
/// is resolved instead: the result says what it pointed to.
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
                results.tracks = search_rows(&state, std::slice::from_ref(&track));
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
        let tracks = client
            .search_tracks(query, 0, SEARCH_TRACKS)
            .await
            .map_err(err)?;
        results.tracks = search_rows(&state, &tracks.items);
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
        tracks: search_rows(&state, &page.items),
        more: page.more,
    })
}

/// Rows for tracks found on SoundCloud, remembered for playing, downloading, and the
/// detail panel, and marked when they're in the library already.
fn search_rows(state: &AppState, tracks: &[ScTrack]) -> Vec<TrackRow> {
    state.remember_tracks(tracks);
    let ids: Vec<u64> = tracks.iter().map(|t| t.id).collect();
    let (in_library, stats) = match state.library() {
        Ok(library) => (
            library.in_library(&ids).unwrap_or_default(),
            library.play_stats_for(&ids).unwrap_or_default(),
        ),
        Err(_) => Default::default(),
    };
    let mut rows: Vec<TrackRow> = tracks
        .iter()
        .map(|track| {
            let (play_count, last_played_at) = stats.get(&track.id).copied().unwrap_or_default();
            TrackRow {
                in_library: in_library.contains(&track.id),
                play_count,
                last_played_at,
                ..state.track_row(track, None)
            }
        })
        .collect();
    crate::track_meta::fill_user_fields(state, &mut rows);
    rows
}

/// A soundcloud.com link in `query`, with `https://` added if it was left out.
fn soundcloud_link(query: &str) -> Option<String> {
    let lower = query.to_ascii_lowercase();
    let bare = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let bare = bare
        .strip_prefix("www.")
        .or_else(|| bare.strip_prefix("m."))
        .unwrap_or(bare);
    if query.contains(char::is_whitespace) || !bare.starts_with("soundcloud.com/") {
        return None;
    }
    let path = &query[query.len() - bare.len() + "soundcloud.com".len()..];
    Some(format!("https://soundcloud.com{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_soundcloud_links() {
        for (input, expected) in [
            (
                "https://soundcloud.com/forss/flickermood",
                "https://soundcloud.com/forss/flickermood",
            ),
            ("soundcloud.com/forss", "https://soundcloud.com/forss"),
            (
                "http://www.soundcloud.com/a/sets/b?si=1",
                "https://soundcloud.com/a/sets/b?si=1",
            ),
            (
                "https://m.soundcloud.com/Forss",
                "https://soundcloud.com/Forss",
            ),
        ] {
            assert_eq!(soundcloud_link(input).as_deref(), Some(expected), "{input}");
        }
        for input in [
            "hard techno",
            "forss",
            "soundcloud",
            "https://example.com/soundcloud.com/x",
        ] {
            assert_eq!(soundcloud_link(input), None, "{input}");
        }
    }
}
