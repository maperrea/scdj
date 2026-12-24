//! A `SoundCloudSource` with canned data, and builders for the data.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use scdj_soundcloud::{
    Error, Result, ScFeedItem, ScPlaylist, ScPlaylistLike, ScResolved, ScSearchPage, ScTrack,
    ScTrackLike, ScUser, SoundCloudSource, StreamInfo, models,
};
use serde_json::json;

pub fn user(id: u64, name: &str) -> ScUser {
    ScUser {
        id,
        username: name.into(),
        ..Default::default()
    }
}

/// The account all data belongs to.
pub fn suske() -> ScUser {
    user(42, "Suske")
}

pub fn track(id: u64, title: &str) -> ScTrack {
    uploaded(id, title, "2026-10-01T00:00:00Z")
}

/// A track published at `date`.
pub fn uploaded(id: u64, title: &str, date: &str) -> ScTrack {
    parse_track(json!({
        "id": id, "title": title, "policy": "ALLOW", "duration": 300_000,
        "created_at": "2026-01-01T00:00:00Z", "display_date": date,
        "user": { "id": 1, "username": "Uploader" }
    }))
}

/// A track of which only the id is known.
pub fn stub(id: u64) -> ScTrack {
    parse_track(json!({ "id": id, "kind": "track" }))
}

pub fn parse_track(raw: serde_json::Value) -> ScTrack {
    serde_json::from_value::<models::Track>(raw).unwrap().into()
}

pub fn parse_playlist(raw: serde_json::Value, tracks: Vec<ScTrack>) -> ScPlaylist {
    let mut playlist = ScPlaylist::from(serde_json::from_value::<models::Playlist>(raw).unwrap());
    playlist.tracks = tracks;
    playlist
}

/// Lists are newest first, like SoundCloud's. The `*_requests` record what was asked for.
#[derive(Default)]
pub struct FakeSource {
    pub likes: Vec<ScTrackLike>,
    pub like_requests: Mutex<Vec<Option<usize>>>,
    pub own_playlists: Vec<ScPlaylist>,
    /// Loading any other playlist's tracks fails (HTTP `playlist_error`, else 404).
    pub full_playlists: HashMap<u64, Vec<ScTrack>>,
    pub playlist_error: Option<u16>,
    pub playlist_requests: Mutex<Vec<u64>>,
    pub feed: Vec<ScFeedItem>,
    pub feed_requests: Mutex<Vec<(Option<String>, usize)>>,
    pub followings: Vec<u64>,
    pub followings_requests: Mutex<usize>,
    pub uploads: HashMap<u64, Vec<ScTrack>>,
    pub upload_requests: Mutex<Vec<u64>>,
    /// From this account on, asking for uploads runs into the bot protection.
    pub blocked_from: Option<u64>,
}

#[async_trait]
impl SoundCloudSource for FakeSource {
    async fn track_likes(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrackLike>> {
        assert_eq!(user_id, 42);
        self.like_requests.lock().unwrap().push(max);
        let max = max.unwrap_or(usize::MAX);
        Ok(self.likes.iter().take(max).cloned().collect())
    }
    async fn playlist_likes(&self, _: u64) -> Result<Vec<ScPlaylistLike>> {
        Ok(Vec::new())
    }
    async fn user_playlists(&self, _: u64) -> Result<Vec<ScPlaylist>> {
        Ok(self.own_playlists.clone())
    }
    async fn playlist_tracks(&self, playlist: &ScPlaylist) -> Result<Vec<ScTrack>> {
        self.playlist_requests.lock().unwrap().push(playlist.id);
        let tracks = self.full_playlists.get(&playlist.id).cloned();
        tracks.ok_or_else(|| Error::Status {
            url: format!("playlists/{}", playlist.id),
            status: self.playlist_error.unwrap_or(404).try_into().unwrap(),
        })
    }
    async fn feed(&self, since: Option<&str>, max: usize) -> Result<Vec<ScFeedItem>> {
        let request = (since.map(str::to_string), max);
        self.feed_requests.lock().unwrap().push(request);
        Ok(self
            .feed
            .iter()
            .take_while(|i| since.is_none_or(|s| i.created_at.as_deref().unwrap() > s))
            .take(max)
            .cloned()
            .collect())
    }
    async fn followings(&self, user_id: u64) -> Result<Vec<ScUser>> {
        assert_eq!(user_id, 42);
        *self.followings_requests.lock().unwrap() += 1;
        Ok(self.followings.iter().map(|&id| user(id, "x")).collect())
    }
    async fn user_tracks(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrack>> {
        self.upload_requests.lock().unwrap().push(user_id);
        if self.blocked_from.is_some_and(|from| user_id >= from) {
            return Err(Error::BotProtection { url: "x".into() });
        }
        let uploads = self.uploads.get(&user_id).cloned().unwrap_or_default();
        Ok(uploads
            .into_iter()
            .take(max.unwrap_or(usize::MAX))
            .collect())
    }

    // Not used by the importer and the feed.
    fn is_signed_in(&self) -> bool {
        unimplemented!()
    }
    async fn me(&self) -> Result<ScUser> {
        unimplemented!()
    }
    async fn resolve_user(&self, _: &str) -> Result<ScUser> {
        unimplemented!()
    }
    async fn resolve_track(&self, _: &str) -> Result<ScTrack> {
        unimplemented!()
    }
    async fn track(&self, _: u64) -> Result<ScTrack> {
        unimplemented!()
    }
    async fn tracks(&self, _: &[u64]) -> Result<Vec<ScTrack>> {
        unimplemented!()
    }
    async fn playlist(&self, _: u64) -> Result<ScPlaylist> {
        unimplemented!()
    }
    async fn search_tracks(&self, _: &str, _: usize, _: usize) -> Result<ScSearchPage<ScTrack>> {
        unimplemented!()
    }
    async fn search_users(&self, _: &str, _: usize) -> Result<Vec<ScUser>> {
        unimplemented!()
    }
    async fn search_playlists(&self, _: &str, _: usize) -> Result<Vec<ScPlaylist>> {
        unimplemented!()
    }
    async fn resolve_url(&self, _: &str) -> Result<ScResolved> {
        unimplemented!()
    }
    async fn stream(&self, _: &ScTrack) -> Result<StreamInfo> {
        unimplemented!()
    }
    async fn download_url(&self, _: &ScTrack) -> Result<String> {
        unimplemented!()
    }
}
