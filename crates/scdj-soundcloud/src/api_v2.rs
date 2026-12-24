//! The api-v2 backend of [`SoundCloudSource`]: [`Client`]'s requests, with the api-v2
//! response types converted into the domain types.

use std::collections::HashMap;

use async_trait::async_trait;
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use tracing::info;
use url::Url;

use crate::client::{Client, shown_link};
use crate::error::{DownloadUnavailable, Error, Result};
use crate::links::profile_url;
use crate::models;
use crate::source::{
    OriginalDownload, Playability, ScFeedEntry, ScFeedItem, ScPlaylist, ScPlaylistLike, ScResolved,
    ScSearchPage, ScTrack, ScTrackLike, ScUser, SoundCloudSource,
};
use crate::stream::{self, StreamInfo};

/// Page size for like lists (the API caps it and may return fewer).
const LIKES_PAGE_SIZE: &str = "200";
/// Playlists carry track lists, so use smaller pages.
const PLAYLISTS_PAGE_SIZE: &str = "50";
/// Page size for the feed and for user lists.
const FEED_PAGE_SIZE: &str = "100";
const USERS_PAGE_SIZE: &str = "200";
/// Maximum number of ids per `/tracks?ids=` request.
const TRACK_IDS_PER_REQUEST: usize = 50;
/// A user's newest uploads are read from at most this many pages: some accounts list
/// page after page that comes back empty (hidden uploads filtered out).
const MAX_UPLOAD_PAGES: u32 = 3;

#[async_trait]
impl SoundCloudSource for Client {
    fn is_signed_in(&self) -> bool {
        self.has_token()
    }

    async fn me(&self) -> Result<ScUser> {
        self.need_session()?;
        let user: models::User = self.get_json(self.api_url("me", &[])?).await?;
        Ok(user.into())
    }

    async fn resolve_user(&self, profile: &str) -> Result<ScUser> {
        let url = profile_url(self.web_base(), profile)?;
        match self.resolve_url(&url).await? {
            ScResolved::User(user) => Ok(user),
            other => Err(unexpected(&url, other.kind(), "user")),
        }
    }

    async fn resolve_track(&self, url: &str) -> Result<ScTrack> {
        match self.resolve_url(url).await? {
            ScResolved::Track(track) => Ok(track),
            other => Err(unexpected(url, other.kind(), "track")),
        }
    }

    async fn track(&self, track_id: u64) -> Result<ScTrack> {
        let url = self.api_url(&format!("tracks/{track_id}"), &[])?;
        let track: models::Track = self.get_json(url).await?;
        Ok(track.into())
    }

    async fn tracks(&self, track_ids: &[u64]) -> Result<Vec<ScTrack>> {
        self.tracks_by_ids(track_ids, &[]).await
    }

    async fn track_likes(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrackLike>> {
        let url = self.list_url(&format!("users/{user_id}/track_likes"), LIKES_PAGE_SIZE)?;
        let likes: Vec<models::TrackLike> = self.paginate(url, max).await?;
        Ok(convert_all(likes))
    }

    async fn playlist_likes(&self, user_id: u64) -> Result<Vec<ScPlaylistLike>> {
        let url = self.list_url(&format!("users/{user_id}/likes"), LIKES_PAGE_SIZE)?;
        let items: Vec<models::LikeItem> = self.paginate(url, None).await?;
        Ok(items
            .into_iter()
            .filter_map(|item| {
                Some(ScPlaylistLike {
                    liked_at: item.created_at,
                    playlist: item.playlist?.into(),
                })
            })
            .collect())
    }

    async fn playlist(&self, playlist_id: u64) -> Result<ScPlaylist> {
        self.playlist_with_token(playlist_id, None).await
    }

    async fn user_playlists(&self, user_id: u64) -> Result<Vec<ScPlaylist>> {
        let url = self.list_url(&format!("users/{user_id}/playlists"), PLAYLISTS_PAGE_SIZE)?;
        let playlists: Vec<models::Playlist> = self.paginate(url, None).await?;
        Ok(convert_all(playlists))
    }

    async fn playlist_tracks(&self, playlist: &ScPlaylist) -> Result<Vec<ScTrack>> {
        let secret_token = playlist.secret_token.as_deref();
        let mut tracks = if (playlist.tracks.len() as u64) < playlist.track_count {
            self.playlist_with_token(playlist.id, secret_token)
                .await?
                .tracks
        } else {
            playlist.tracks.clone()
        };
        let stub_ids: Vec<u64> = tracks.iter().filter(|t| t.stub).map(|t| t.id).collect();
        if stub_ids.is_empty() {
            return Ok(tracks);
        }
        // Tracks of a private playlist shared by link are only returned with the
        // playlist's id and secret token.
        let playlist_id = playlist.id.to_string();
        let context: Vec<(&str, &str)> = match secret_token {
            Some(token) => vec![("playlistId", &playlist_id), ("playlistSecretToken", token)],
            None => Vec::new(),
        };
        let full: HashMap<u64, ScTrack> = self
            .tracks_by_ids(&stub_ids, &context)
            .await?
            .into_iter()
            .map(|t| (t.id, t))
            .collect();
        for track in tracks.iter_mut().filter(|t| t.stub) {
            if let Some(full_track) = full.get(&track.id) {
                *track = full_track.clone();
            }
        }
        Ok(tracks)
    }

    async fn feed(&self, since: Option<&str>, max: usize) -> Result<Vec<ScFeedItem>> {
        self.need_session()?;
        let url = self.list_url("stream", FEED_PAGE_SIZE)?;
        let known = |item: &models::StreamItem| match (item.created_at.as_deref(), since) {
            (Some(created), Some(since)) => created <= since,
            _ => false,
        };
        let (items, _) = self.paginate_with(url, Some(max), None, known).await?;
        Ok(items.into_iter().filter_map(feed_item).collect())
    }

    async fn followings(&self, user_id: u64) -> Result<Vec<ScUser>> {
        let url = self.list_url(&format!("users/{user_id}/followings"), USERS_PAGE_SIZE)?;
        let users: Vec<models::User> = self.paginate(url, None).await?;
        Ok(convert_all(users))
    }

    async fn user_tracks(&self, user_id: u64, max: Option<usize>) -> Result<Vec<ScTrack>> {
        let limit = max.unwrap_or(200).clamp(1, 200).to_string();
        let url = self.list_url(&format!("users/{user_id}/tracks"), &limit)?;
        let (tracks, _): (Vec<models::Track>, _) = self
            .paginate_with(url, max, Some(MAX_UPLOAD_PAGES), |_| false)
            .await?;
        Ok(convert_all(tracks))
    }

    async fn search_tracks(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<ScSearchPage<ScTrack>> {
        self.search::<models::Track, _>("tracks", query, offset, limit)
            .await
    }

    async fn search_users(&self, query: &str, limit: usize) -> Result<Vec<ScUser>> {
        let page = self.search::<models::User, _>("users", query, 0, limit);
        Ok(page.await?.items)
    }

    async fn search_playlists(&self, query: &str, limit: usize) -> Result<Vec<ScPlaylist>> {
        let page = self.search::<models::Playlist, _>("playlists", query, 0, limit);
        Ok(page.await?.items)
    }

    async fn resolve_url(&self, url: &str) -> Result<ScResolved> {
        let url = url.trim();
        let value: serde_json::Value = self
            .get_json(self.api_url("resolve", &[("url", url)])?)
            .await?;
        let kind = value["kind"].as_str().unwrap_or("unknown").to_string();
        let resolved = match kind.as_str() {
            "track" => serde_json::from_value(value)
                .map(|track: models::Track| ScResolved::Track(track.into())),
            "user" => serde_json::from_value(value)
                .map(|user: models::User| ScResolved::User(user.into())),
            "playlist" => serde_json::from_value(value)
                .map(|playlist: models::Playlist| ScResolved::Playlist(playlist.into())),
            _ => return Err(unexpected(url, &kind, "track, user, or playlist")),
        };
        resolved.map_err(|source| Error::Json {
            url: shown_link(url),
            source,
        })
    }

    async fn stream(&self, track: &ScTrack) -> Result<StreamInfo> {
        if track.api.media.is_some() {
            self.best_stream(&track.api).await
        } else {
            // A stub or a track from elsewhere: load it first.
            self.best_stream(&self.track(track.id).await?.api).await
        }
    }

    async fn download_url(&self, track: &ScTrack) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Download {
            #[serde(rename = "redirectUri")]
            redirect_uri: String,
        }
        let unavailable = |reason| Error::NotDownloadable {
            track_id: track.id,
            reason,
        };
        match track.download {
            OriginalDownload::NotEnabled => {
                return Err(unavailable(DownloadUnavailable::NotEnabled));
            }
            OriginalDownload::LimitReached => {
                return Err(unavailable(DownloadUnavailable::LimitReached));
            }
            OriginalDownload::Available => {}
        }
        self.need_session()?;
        let query = secret_token_query(track.api.secret_token.as_deref());
        let url = self.api_url(&format!("tracks/{}/download", track.id), &query)?;
        // 403 means "not for you" here, not a rotated client_id.
        let result = self
            .get_json_with::<Download>(url, &[StatusCode::UNAUTHORIZED])
            .await;
        match result {
            Ok(download) => Ok(download.redirect_uri),
            Err(Error::Status { status, .. }) if status == StatusCode::UNAUTHORIZED => {
                Err(Error::NotSignedIn)
            }
            Err(Error::Status { status, .. })
                if status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND =>
            {
                Err(unavailable(DownloadUnavailable::Refused))
            }
            Err(e) => Err(e),
        }
    }
}

impl Client {
    fn need_session(&self) -> Result<()> {
        if self.has_token() {
            Ok(())
        } else {
            Err(Error::NotSignedIn)
        }
    }

    /// The first page of a list; the rest follows through `next_href`.
    fn list_url(&self, path: &str, page_size: &str) -> Result<Url> {
        self.api_url(path, &[("limit", page_size), ("linked_partitioning", "1")])
    }

    /// One page of search results: `kind` is `tracks`, `users`, or `playlists`.
    async fn search<T, U>(
        &self,
        kind: &str,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<ScSearchPage<U>>
    where
        T: DeserializeOwned + Into<U>,
    {
        let url = self.api_url(
            &format!("search/{kind}"),
            &[
                ("q", query),
                ("offset", &offset.to_string()),
                ("limit", &limit.to_string()),
                ("linked_partitioning", "1"),
            ],
        )?;
        let page: models::Page<T> = self.get_json(url).await?;
        Ok(ScSearchPage {
            more: page.next_href.is_some() && !page.collection.is_empty(),
            items: convert_all(page.collection),
        })
    }

    /// A playlist; `secret_token` is needed for private playlists shared by link.
    async fn playlist_with_token(
        &self,
        playlist_id: u64,
        secret_token: Option<&str>,
    ) -> Result<ScPlaylist> {
        let query = secret_token_query(secret_token);
        let url = self.api_url(&format!("playlists/{playlist_id}"), &query)?;
        let playlist: models::Playlist = self.get_json(url).await?;
        Ok(playlist.into())
    }

    /// Full tracks for the given ids, in batches. Missing ids are skipped.
    async fn tracks_by_ids(&self, ids: &[u64], extra: &[(&str, &str)]) -> Result<Vec<ScTrack>> {
        let mut tracks = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(TRACK_IDS_PER_REQUEST) {
            let ids = chunk
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let mut query = vec![("ids", ids.as_str())];
            query.extend_from_slice(extra);
            let page: Vec<models::Track> = self.get_json(self.api_url("tracks", &query)?).await?;
            tracks.extend(page.into_iter().map(ScTrack::from));
        }
        Ok(tracks)
    }

    /// Picks the best playable stream of a loaded track and resolves its
    /// short-lived URL (valid for about two hours). Encrypted (DRM) streams are never
    /// used; if one candidate fails, the next one is tried.
    ///
    /// Some tracks list plain MP3 streams that answer 404 and are really only available
    /// DRM-protected; those report [`Error::NoPlayableStream`] with `encrypted_only`.
    async fn best_stream(&self, track: &models::Track) -> Result<StreamInfo> {
        let candidates = stream::playable_transcodings(track);
        let mut last_error = None;
        let mut all_not_found = true;
        for candidate in &candidates {
            match self.stream_url(track, candidate.transcoding).await {
                Ok(url) => {
                    return Ok(StreamInfo {
                        expires_at: stream::url_expiry(&url),
                        snipped: stream::is_preview(candidate.transcoding, &url),
                        url,
                        protocol: candidate.protocol,
                        codec: candidate.codec,
                        preset: candidate.transcoding.preset.clone().unwrap_or_default(),
                        bitrate: candidate.bitrate,
                    });
                }
                Err(e @ Error::Status { status, .. }) => {
                    info!(
                        preset = candidate.transcoding.preset.as_deref().unwrap_or("?"),
                        error = %e,
                        "stream not available, trying the next one"
                    );
                    all_not_found &= status == StatusCode::NOT_FOUND;
                    last_error = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        let encrypted_only = stream::has_encrypted_transcodings(track);
        match last_error {
            Some(e) if !(all_not_found && encrypted_only) => Err(e),
            _ => Err(Error::NoPlayableStream {
                track_id: track.id,
                encrypted_only,
            }),
        }
    }

    /// Requests the real stream URL of one transcoding.
    async fn stream_url(
        &self,
        track: &models::Track,
        transcoding: &models::Transcoding,
    ) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct StreamUrl {
            url: String,
        }
        let mut url = Url::parse(&transcoding.url)?;
        {
            let mut query = url.query_pairs_mut();
            if let Some(auth) = &track.track_authorization {
                query.append_pair("track_authorization", auth);
            }
            // Needed for private tracks shared by link.
            if let Some(token) = &track.secret_token {
                query.append_pair("secret_token", token);
            }
        }
        let stream: StreamUrl = self.get_json(url).await?;
        Ok(stream.url)
    }
}

fn secret_token_query(token: Option<&str>) -> Vec<(&str, &str)> {
    token.map(|t| ("secret_token", t)).into_iter().collect()
}

fn unexpected(url: &str, kind: &str, expected: &'static str) -> Error {
    Error::UnexpectedKind {
        url: shown_link(url.trim()),
        kind: kind.to_string(),
        expected,
    }
}

/// Drops blank text.
fn non_blank(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty())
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
            full_name: non_blank(user.full_name),
            avatar_url: user.avatar_url,
            city: non_blank(user.city),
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
        let playability = match track.policy.as_deref() {
            Some("BLOCK") => Playability::Blocked,
            _ if stream::likely_drm_only(&track) => Playability::Drm,
            Some("ALLOW" | "MONETIZE") => Playability::Full,
            Some("SNIP") => Playability::Preview,
            _ => Playability::Unknown,
        };
        let download = match (track.downloadable, track.has_downloads_left) {
            (Some(true), Some(false)) => OriginalDownload::LimitReached,
            (Some(true), _) => OriginalDownload::Available,
            _ => OriginalDownload::NotEnabled,
        };
        let metadata = track.publisher_metadata.unwrap_or_default();
        let username = track.user.as_ref().and_then(|u| u.username.clone());
        Self {
            id: track.id,
            // Playlists only include full data for their first few tracks; the rest have
            // just `id`, `kind`, `policy` and `monetization_model`.
            stub: track.title.is_none(),
            title: track.title.unwrap_or_default(),
            artist: non_blank(metadata.artist).or(username).unwrap_or_default(),
            uploader: track.user.map(ScUser::from),
            permalink_url: track.permalink_url,
            duration_ms: track.full_duration.or(track.duration).unwrap_or_default(),
            genre: non_blank(track.genre),
            tag_list: non_blank(track.tag_list),
            label_name: non_blank(track.label_name),
            release_date: track.release_date,
            created_at: track.created_at,
            display_date: track.display_date,
            description: non_blank(track.description),
            artwork_url: track.artwork_url,
            waveform_url: track.waveform_url,
            purchase_url: non_blank(track.purchase_url),
            purchase_title: non_blank(track.purchase_title),
            isrc: non_blank(metadata.isrc),
            playability,
            download,
            playback_count: track.playback_count,
            likes_count: track.likes_count,
            api: Box::new(models::Track {
                id: track.id,
                media: track.media,
                track_authorization: track.track_authorization,
                secret_token: track.secret_token,
                ..Default::default()
            }),
        }
    }
}

impl From<models::Playlist> for ScPlaylist {
    fn from(playlist: models::Playlist) -> Self {
        Self {
            id: playlist.id,
            title: playlist.title.unwrap_or_default(),
            permalink_url: playlist.permalink_url,
            description: non_blank(playlist.description),
            artwork_url: playlist.artwork_url,
            genre: non_blank(playlist.genre),
            tag_list: non_blank(playlist.tag_list),
            created_at: playlist.created_at,
            last_modified: playlist.last_modified,
            duration_ms: playlist.duration,
            track_count: playlist.track_count.unwrap_or(playlist.tracks.len() as u64),
            is_album: playlist.is_album == Some(true),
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
    fn the_uploader_is_the_artist_unless_one_is_credited() {
        for artist in ["null", "\" \""] {
            let t = track(&format!(
                r#"{{"id":1,"title":"x","user":{{"id":1,"username":"uploader"}},
                    "publisher_metadata":{{"artist":{artist}}}}}"#
            ));
            assert_eq!(t.artist, "uploader");
        }
    }
}
