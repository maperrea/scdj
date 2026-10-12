//! The api-v2 backend of [`SoundCloudSource`]: [`Client`]'s requests, with the api-v2
//! response types converted into the domain types.

use async_trait::async_trait;

use crate::client::Client;
use crate::error::{DownloadUnavailable, Error, Result};
use crate::models::{self, Availability};
use crate::source::{
    OriginalDownload, Playability, ScFeedEntry, ScFeedItem, ScPlaylist, ScPlaylistLike, ScResolved,
    ScSearchPage, ScTrack, ScTrackLike, ScUser, SoundCloudSource, TrackBackend,
};
use crate::stream::{self, StreamInfo};

#[async_trait]
impl SoundCloudSource for Client {
    fn is_signed_in(&self) -> bool {
        Client::is_signed_in(self)
    }

    async fn me(&self) -> Result<ScUser> {
        Ok(self.me_raw().await?.into())
    }

    async fn resolve_user(&self, profile: &str) -> Result<ScUser> {
        Ok(self.resolve_user_raw(profile).await?.into())
    }

    async fn resolve_track(&self, url: &str) -> Result<ScTrack> {
        Ok(self.resolve_track_raw(url).await?.into())
    }

    async fn track(&self, track_id: u64) -> Result<ScTrack> {
        Ok(self.track_raw(track_id).await?.into())
    }

    async fn tracks(&self, track_ids: &[u64]) -> Result<Vec<ScTrack>> {
        Ok(convert_all(self.tracks_by_ids(track_ids).await?))
    }

    async fn track_likes(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrackLike>> {
        Ok(convert_all(self.track_likes_raw(user_id, max).await?))
    }

    async fn playlist_likes(&self, user_id: u64) -> Result<Vec<ScPlaylistLike>> {
        Ok(convert_all(self.playlist_likes_raw(user_id).await?))
    }

    async fn playlist(&self, playlist_id: u64) -> Result<ScPlaylist> {
        Ok(self.playlist_raw(playlist_id).await?.into())
    }

    async fn user_playlists(&self, user_id: u64) -> Result<Vec<ScPlaylist>> {
        Ok(convert_all(self.user_playlists_raw(user_id).await?))
    }

    async fn playlist_tracks(&self, playlist: &ScPlaylist) -> Result<Vec<ScTrack>> {
        // The listed tracks, as api-v2 objects again (stubs carry only their id).
        let mut raw = models::Playlist {
            id: playlist.id,
            track_count: Some(playlist.track_count),
            secret_token: playlist.secret_token.clone(),
            tracks: playlist.tracks.iter().map(raw_track).collect(),
            ..Default::default()
        };
        self.load_playlist_tracks(&mut raw).await?;
        Ok(convert_all(raw.tracks))
    }

    async fn feed(&self, since: Option<&str>, max: usize) -> Result<Vec<ScFeedItem>> {
        let items = self.feed_raw(since, max).await?;
        Ok(items.into_iter().filter_map(feed_item).collect())
    }

    async fn followings(&self, user_id: u64) -> Result<Vec<ScUser>> {
        Ok(convert_all(self.followings_raw(user_id).await?))
    }

    async fn user_tracks(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrack>> {
        Ok(convert_all(self.user_tracks_raw(user_id, max).await?))
    }

    async fn search_tracks(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<ScSearchPage<ScTrack>> {
        let page: models::Page<models::Track> =
            self.search_raw("tracks", query, offset, limit).await?;
        Ok(ScSearchPage {
            more: page.next_href.is_some() && !page.collection.is_empty(),
            items: convert_all(page.collection),
        })
    }

    async fn search_users(&self, query: &str, limit: usize) -> Result<Vec<ScUser>> {
        let page: models::Page<models::User> = self.search_raw("users", query, 0, limit).await?;
        Ok(convert_all(page.collection))
    }

    async fn search_playlists(&self, query: &str, limit: usize) -> Result<Vec<ScPlaylist>> {
        let page: models::Page<models::Playlist> =
            self.search_raw("playlists", query, 0, limit).await?;
        Ok(convert_all(page.collection))
    }

    async fn resolve_url(&self, url: &str) -> Result<ScResolved> {
        let value = self.resolve_any_raw(url).await?;
        let kind = value["kind"].as_str().unwrap_or("unknown").to_string();
        let parse = |source| Error::Json {
            url: url.to_string(),
            source,
        };
        Ok(match kind.as_str() {
            "track" => ScResolved::Track(
                serde_json::from_value::<models::Track>(value)
                    .map_err(parse)?
                    .into(),
            ),
            "user" => ScResolved::User(
                serde_json::from_value::<models::User>(value)
                    .map_err(parse)?
                    .into(),
            ),
            "playlist" => ScResolved::Playlist(
                serde_json::from_value::<models::Playlist>(value)
                    .map_err(parse)?
                    .into(),
            ),
            _ => {
                return Err(Error::UnexpectedKind {
                    url: url.to_string(),
                    kind,
                    expected: "track, user, or playlist",
                });
            }
        })
    }

    async fn stream(&self, track: &ScTrack) -> Result<StreamInfo> {
        match &track.backend {
            Some(TrackBackend::ApiV2(raw)) if raw.media.is_some() => self.stream_raw(raw).await,
            // A stub or a track from elsewhere: load it first.
            _ => self.stream_raw(&self.track_raw(track.id).await?).await,
        }
    }

    async fn download_url(&self, track: &ScTrack) -> Result<String> {
        match track.download {
            OriginalDownload::NotEnabled => Err(Error::NotDownloadable {
                track_id: track.id,
                reason: DownloadUnavailable::NotEnabled,
            }),
            OriginalDownload::LimitReached => Err(Error::NotDownloadable {
                track_id: track.id,
                reason: DownloadUnavailable::LimitReached,
            }),
            OriginalDownload::Available => self.download_url_raw(&raw_track(track)).await,
        }
    }
}

/// The api-v2 object behind a track, or a stub with just its id.
fn raw_track(track: &ScTrack) -> models::Track {
    match &track.backend {
        Some(TrackBackend::ApiV2(raw)) => (**raw).clone(),
        None => models::Track {
            id: track.id,
            ..Default::default()
        },
    }
}

/// A feed entry, or `None` for kinds ScDJ doesn't know.
fn feed_item(item: models::StreamItem) -> Option<ScFeedItem> {
    let repost = item.is_repost();
    let entry = match (item.track, item.playlist) {
        (Some(track), _) => ScFeedEntry::Track(track.into()),
        (None, Some(playlist)) => ScFeedEntry::Playlist(playlist.into()),
        (None, None) => return None,
    };
    Some(ScFeedItem {
        created_at: item.created_at,
        repost,
        by: item.user.map(ScUser::from),
        entry,
    })
}

fn convert_all<T: Into<U>, U>(items: Vec<T>) -> Vec<U> {
    items.into_iter().map(Into::into).collect()
}

impl From<models::User> for ScUser {
    fn from(user: models::User) -> Self {
        Self {
            id: user.id,
            username: user.username.unwrap_or_default(),
            permalink: user.permalink,
            permalink_url: user.permalink_url,
            full_name: user.full_name.filter(|n| !n.trim().is_empty()),
            avatar_url: user.avatar_url,
            city: user.city.filter(|c| !c.trim().is_empty()),
            country_code: user.country_code,
            followers_count: user.followers_count,
            followings_count: user.followings_count,
            likes_count: user.likes_count,
            playlist_likes_count: user.playlist_likes_count,
            playlist_count: user.playlist_count,
            track_count: user.track_count,
        }
    }
}

impl From<models::Track> for ScTrack {
    fn from(track: models::Track) -> Self {
        let playability = match track.availability() {
            Availability::Blocked => Playability::Blocked,
            _ if stream::likely_drm_only(&track) => Playability::Drm,
            Availability::Full => Playability::Full,
            Availability::Preview => Playability::Preview,
            Availability::Unknown => Playability::Unknown,
        };
        let download = match (track.downloadable, track.has_downloads_left) {
            (Some(true), Some(false)) => OriginalDownload::LimitReached,
            (Some(true), _) => OriginalDownload::Available,
            _ => OriginalDownload::NotEnabled,
        };
        let non_empty = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
        Self {
            id: track.id,
            stub: track.is_stub(),
            title: track.title().to_string(),
            artist: track.artist().to_string(),
            uploader: track.user.clone().map(ScUser::from),
            permalink_url: track.permalink_url.clone(),
            duration_ms: track.duration_ms(),
            genre: non_empty(&track.genre),
            tag_list: non_empty(&track.tag_list),
            label_name: non_empty(&track.label_name),
            release_date: track.release_date.clone(),
            created_at: track.created_at.clone(),
            display_date: track.display_date.clone(),
            description: non_empty(&track.description),
            artwork_url: track.artwork_url.clone(),
            waveform_url: track.waveform_url.clone(),
            purchase_url: non_empty(&track.purchase_url),
            purchase_title: non_empty(&track.purchase_title),
            isrc: track
                .publisher_metadata
                .as_ref()
                .and_then(|m| m.isrc.clone())
                .filter(|i| !i.trim().is_empty()),
            playability,
            download,
            playback_count: track.playback_count,
            likes_count: track.likes_count,
            backend: Some(TrackBackend::ApiV2(Box::new(track))),
        }
    }
}

impl From<models::Playlist> for ScPlaylist {
    fn from(playlist: models::Playlist) -> Self {
        let track_count = playlist.track_count();
        let is_album = playlist.is_album == Some(true);
        Self {
            id: playlist.id,
            title: playlist.title().to_string(),
            permalink_url: playlist.permalink_url,
            description: playlist.description.filter(|d| !d.trim().is_empty()),
            artwork_url: playlist.artwork_url,
            genre: playlist.genre.filter(|g| !g.trim().is_empty()),
            tag_list: playlist.tag_list.filter(|t| !t.trim().is_empty()),
            created_at: playlist.created_at,
            last_modified: playlist.last_modified,
            duration_ms: playlist.duration,
            track_count,
            is_album,
            set_type: playlist.set_type.filter(|t| !t.is_empty()),
            public: playlist.public,
            likes_count: playlist.likes_count,
            owner: playlist.user.map(ScUser::from),
            tracks: convert_all(playlist.tracks),
            secret_token: playlist.secret_token,
        }
    }
}

impl From<models::TrackLike> for ScTrackLike {
    fn from(like: models::TrackLike) -> Self {
        Self {
            liked_at: like.created_at,
            track: like.track.into(),
        }
    }
}

impl From<models::PlaylistLike> for ScPlaylistLike {
    fn from(like: models::PlaylistLike) -> Self {
        Self {
            liked_at: like.created_at,
            playlist: like.playlist.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(json: &str) -> ScTrack {
        serde_json::from_str::<models::Track>(json).unwrap().into()
    }

    #[test]
    fn converts_tracks() {
        let t = track(
            r#"{"id":7,"title":"Tune","policy":"SNIP","duration":30000,"full_duration":360000,
                "genre":" ","user":{"id":1,"username":"uploader"},
                "publisher_metadata":{"artist":"Real Artist","isrc":"GBAAA2600001"},
                "downloadable":true,"has_downloads_left":false}"#,
        );
        assert!(!t.stub);
        assert_eq!(
            (t.title.as_str(), t.artist.as_str()),
            ("Tune", "Real Artist")
        );
        assert_eq!(t.uploader.as_ref().unwrap().username, "uploader");
        assert_eq!(t.duration_ms, 360_000);
        assert_eq!(t.genre, None, "blank genres are dropped");
        assert_eq!(t.isrc.as_deref(), Some("GBAAA2600001"));
        assert_eq!(t.playability, Playability::Preview);
        assert_eq!(t.download, OriginalDownload::LimitReached);
        assert!(!t.is_downloadable());
    }

    #[test]
    fn stubs_and_drm_only_tracks() {
        let stub = track(r#"{"id":8,"kind":"track","policy":"ALLOW"}"#);
        assert!(stub.stub);
        let drm = track(
            r#"{"id":9,"title":"x","policy":"MONETIZE","media":{"transcodings":[
                {"url":"https://api/a/stream/ctr-encrypted-hls","preset":"aac_160k","quality":"sq",
                 "format":{"protocol":"ctr-encrypted-hls","mime_type":"audio/mp4; codecs=\"mp4a.40.2\""}},
                {"url":"https://api/b/stream/progressive","preset":"mp3_0_1","quality":"sq",
                 "format":{"protocol":"progressive","mime_type":"audio/mpeg"}}]}}"#,
        );
        assert_eq!(drm.playability, Playability::Drm);
        let blocked = track(r#"{"id":10,"title":"x","policy":"BLOCK"}"#);
        assert_eq!(blocked.playability, Playability::Blocked);
    }

    #[test]
    fn stubs_round_trip_to_raw_tracks() {
        let stub = ScTrack {
            id: 11,
            stub: true,
            ..Default::default()
        };
        assert_eq!(raw_track(&stub).id, 11);
        assert!(raw_track(&stub).is_stub());
    }
}
