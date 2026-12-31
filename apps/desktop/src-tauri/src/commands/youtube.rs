//! YouTube in the search results, and saving the audio of its videos.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use scdj_acquire::YouTubeProvider;
use scdj_core::JobHandle;
use scdj_core::view::{PlaylistRow, Source, TrackRow};
use scdj_youtube::{Client, YtChannel, YtPlaylist, YtVideo};
use tracing::warn;

use super::downloads::{Context, Saved, fetch_audio};
use crate::dto::{SearchResults, UserRow};
use crate::state::{AppState, lock};

/// What a search found on YouTube. YouTube is an extra: a list that fails stays empty.
pub(super) struct Found {
    videos: Vec<YtVideo>,
    channels: Vec<YtChannel>,
    playlists: Vec<YtPlaylist>,
}

pub(super) async fn search(client: Client, query: String) -> Found {
    fn or_empty<T>(found: scdj_youtube::Result<Vec<T>>, what: &str) -> Vec<T> {
        found.unwrap_or_else(|e| {
            warn!(error = %e, "searching YouTube {what} failed");
            Vec::new()
        })
    }
    let (videos, channels, playlists) = tokio::join!(
        client.search_videos(&query),
        client.search_channels(&query),
        client.search_playlists(&query),
    );
    Found {
        videos: or_empty(videos, "videos"),
        channels: or_empty(channels, "channels"),
        playlists: or_empty(playlists, "playlists"),
    }
}

impl Found {
    /// Mixes the results into SoundCloud's and remembers the videos for downloading.
    pub(super) fn add_to(self, results: &mut SearchResults, state: &AppState) {
        mix(&mut results.tracks, self.videos.iter().map(track_row));
        mix(&mut results.users, self.channels.iter().map(user_row));
        mix(
            &mut results.playlists,
            self.playlists.iter().map(playlist_row),
        );
        let videos = self.videos.into_iter().map(|v| (row_id(&v.id), v));
        lock(&state.youtube_videos).extend(videos);
    }
}

/// Puts one of `extra` after each of `list`, so that the best matches of both come first.
fn mix<T>(list: &mut Vec<T>, extra: impl Iterator<Item = T>) {
    let mut extra = extra.fuse();
    let mixed = std::mem::take(list)
        .into_iter()
        .flat_map(|item| [Some(item), extra.next()])
        .flatten()
        .collect::<Vec<_>>();
    *list = mixed;
    list.extend(extra);
}

/// A row id for a YouTube id. Rows are numbered like SoundCloud's tracks, so it is far above
/// SoundCloud's ids, but still exact in JavaScript (below 2^53).
fn row_id(youtube_id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    youtube_id.hash(&mut hasher);
    (1 << 52) | (hasher.finish() >> 12)
}

fn track_row(video: &YtVideo) -> TrackRow {
    TrackRow {
        id: row_id(&video.id),
        source: Source::YouTube,
        title: video.title.clone(),
        artist: video.channel.clone(),
        duration_ms: video.duration_ms.unwrap_or_default(),
        artwork_url: video.thumbnail_url.clone(),
        permalink_url: Some(video.url()),
        unavailable: true,
        ..TrackRow::default()
    }
}

fn user_row(channel: &YtChannel) -> UserRow {
    UserRow {
        id: row_id(&channel.id),
        source: Source::YouTube,
        username: channel.name.clone(),
        full_name: None,
        permalink_url: Some(channel.url.clone()),
        avatar_url: channel.avatar_url.clone(),
        city: None,
        followers: channel.subscribers,
        tracks: None,
    }
}

fn playlist_row(playlist: &YtPlaylist) -> PlaylistRow {
    PlaylistRow {
        id: row_id(&playlist.id),
        source: Source::YouTube,
        title: playlist.title.clone(),
        owner: playlist.channel.clone(),
        track_count: playlist.video_count,
        artwork_url: playlist.thumbnail_url.clone(),
        permalink_url: Some(playlist.url()),
        set_type: None,
        private: false,
        liked_at: None,
    }
}

/// "Channel – Title".
pub(super) fn label(video: &YtVideo) -> String {
    format!("{} – {}", video.channel, video.title)
}

/// Saves a video's audio in `dir`. The library holds only SoundCloud tracks, so the file
/// isn't linked to one.
pub(super) async fn save(
    job: &JobHandle,
    track_id: u64,
    video: &YtVideo,
    dir: &Path,
    context: &Context,
) -> scdj_acquire::Result<Saved> {
    context.label(job, &label(video));
    let provider = YouTubeProvider::default();
    let fetched = fetch_audio(&provider, video, dir, job, context).await?;
    Ok(Saved::new(track_id, &fetched, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_lists_of_any_length() {
        let mixed = |a: &[u32], b: &[u32]| {
            let mut list = a.to_vec();
            mix(&mut list, b.iter().copied());
            list
        };
        assert_eq!(mixed(&[1, 2, 3], &[10]), [1, 10, 2, 3]);
        assert_eq!(mixed(&[1], &[10, 20, 30]), [1, 10, 20, 30]);
        assert_eq!(mixed(&[], &[10]), [10]);
        assert_eq!(mixed(&[1, 2], &[]), [1, 2]);
    }

    #[test]
    fn row_ids_are_stable_exact_in_javascript_and_apart_from_soundclouds() {
        let id = row_id("5dPwBWvmcbQ");
        assert_eq!(id, row_id("5dPwBWvmcbQ"));
        assert_ne!(id, row_id("Yt0kHiRsnHA"));
        assert!((1 << 52..1 << 53).contains(&id));
    }
}
