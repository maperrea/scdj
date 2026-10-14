//! HTTP client for SoundCloud's public web API (`api-v2.soundcloud.com`).
//!
//! The `*_raw` methods return api-v2 response types; everything outside this crate uses
//! the [`SoundCloudSource`](crate::SoundCloudSource) trait, implemented in `api_v2.rs`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, AUTHORIZATION, RETRY_AFTER};
use serde::de::DeserializeOwned;
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, info, warn};
use url::Url;

use crate::client_id;
use crate::error::{DownloadUnavailable, Error, Result};
use crate::models::{
    LikeItem, Page, Playlist, PlaylistLike, StreamItem, Track, TrackLike, Transcoding, User,
};
use crate::rate_limit::{RateLimit, TokenBucket};
use crate::stream::{self, StreamInfo};

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0";

/// Page size for like lists (the API caps it and may return fewer).
const LIKES_PAGE_SIZE: &str = "200";
/// Playlists carry track lists, so use smaller pages.
const PLAYLISTS_PAGE_SIZE: &str = "50";
/// Page size for the feed and for user lists.
const FEED_PAGE_SIZE: &str = "100";
const USERS_PAGE_SIZE: &str = "200";
/// Maximum number of ids per `/tracks?ids=` request.
const TRACK_IDS_PER_REQUEST: usize = 50;
/// Pagination gives up after this many consecutive empty pages.
const MAX_EMPTY_PAGES_IN_A_ROW: u32 = 10;
/// A user's newest uploads are read from at most this many pages: some accounts list
/// page after page that comes back empty (hidden uploads filtered out).
const MAX_UPLOAD_PAGES: u32 = 3;

#[derive(Clone)]
pub struct Config {
    /// Base URL of the API, ending with `/`.
    pub api_base: Url,
    /// Base URL of the web app, used to discover the `client_id`.
    pub web_base: Url,
    pub user_agent: String,
    /// A known `client_id` (from a cache or an override); discovered when `None`.
    pub client_id: Option<String>,
    /// Session token of a signed-in browser session (`oauth_token` cookie).
    pub oauth_token: Option<String>,
    /// Client-side rate limit (`None`: unlimited, for tests).
    pub rate_limit: Option<RateLimit>,
    /// Retries for network errors, HTTP 429, and HTTP 5xx.
    pub max_retries: u32,
    /// First retry delay; doubles on every further attempt (unless `Retry-After` says otherwise).
    pub retry_base_delay: Duration,
    /// Write every raw API response into this directory (for test fixtures).
    pub raw_dump_dir: Option<PathBuf>,
}

/// Hand-written so the session token never ends up in logs.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("api_base", &self.api_base.as_str())
            .field("web_base", &self.web_base.as_str())
            .field("client_id", &self.client_id)
            .field(
                "oauth_token",
                &self.oauth_token.as_ref().map(|_| "<redacted>"),
            )
            .field("rate_limit", &self.rate_limit)
            .field("max_retries", &self.max_retries)
            .field("raw_dump_dir", &self.raw_dump_dir)
            .finish_non_exhaustive()
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            api_base: Url::parse("https://api-v2.soundcloud.com/").unwrap(),
            web_base: Url::parse("https://soundcloud.com/").unwrap(),
            user_agent: DEFAULT_USER_AGENT.to_string(),
            client_id: None,
            oauth_token: None,
            rate_limit: Some(RateLimit::SOUNDCLOUD),
            max_retries: 4,
            retry_base_delay: Duration::from_secs(1),
            raw_dump_dir: None,
        }
    }
}

pub struct Client {
    http: reqwest::Client,
    config: Config,
    client_id: RwLock<Option<String>>,
    rate_limiter: Option<Mutex<TokenBucket>>,
    dump_counter: AtomicU32,
}

impl Client {
    pub fn new(config: Config) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(config.user_agent.clone())
            .gzip(true)
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|source| Error::Http {
                url: String::new(),
                source: source.without_url(),
            })?;
        if let Some(dir) = &config.raw_dump_dir {
            std::fs::create_dir_all(dir).map_err(|source| Error::Dump {
                path: dir.display().to_string(),
                source,
            })?;
        }
        Ok(Self {
            http,
            client_id: RwLock::new(config.client_id.clone()),
            rate_limiter: config
                .rate_limit
                .map(|limit| Mutex::new(TokenBucket::new(limit, Instant::now()))),
            dump_counter: AtomicU32::new(0),
            config,
        })
    }

    pub fn is_signed_in(&self) -> bool {
        self.config.oauth_token.is_some()
    }

    /// The `client_id` in use, if one is known yet (e.g. to cache it).
    pub async fn current_client_id(&self) -> Option<String> {
        self.client_id.read().await.clone()
    }

    /// The `client_id` in use, discovering one if none is known yet.
    pub async fn client_id(&self) -> Result<String> {
        if let Some(id) = self.client_id.read().await.clone() {
            return Ok(id);
        }
        self.refresh_client_id().await
    }

    /// Discards the current `client_id` and discovers a fresh one.
    pub async fn refresh_client_id(&self) -> Result<String> {
        let mut slot = self.client_id.write().await;
        let id = self.discover_client_id().await?;
        *slot = Some(id.clone());
        Ok(id)
    }

    async fn discover_client_id(&self) -> Result<String> {
        let home = self.fetch_text(self.config.web_base.clone()).await?;
        let scripts = client_id::script_urls(&home);
        debug!(
            count = scripts.len(),
            "looking for client_id in web app scripts"
        );
        // The id lives in one of the last bundles, so search from the end.
        for src in scripts.iter().rev() {
            let Ok(url) = self.config.web_base.join(src) else {
                continue;
            };
            match self.fetch_text(url).await {
                Ok(js) => {
                    if let Some(id) = client_id::find_client_id(&js) {
                        info!(script = %src, "discovered client_id");
                        return Ok(id);
                    }
                }
                Err(e) => debug!(script = %src, error = %e, "could not fetch script"),
            }
        }
        Err(Error::ClientIdNotFound)
    }

    // ---- Users ----------------------------------------------------------------

    /// Resolves a profile URL or bare permalink (e.g. `forss`) to a user.
    pub async fn resolve_user_raw(&self, profile: &str) -> Result<User> {
        let url = profile_url(&self.config.web_base, profile)?;
        self.resolve_kind(url, "user").await
    }

    /// Resolves a soundcloud.com URL and checks that it points to the `expected` kind.
    async fn resolve_kind<T: DeserializeOwned>(
        &self,
        url: String,
        expected: &'static str,
    ) -> Result<T> {
        let value: serde_json::Value = self.resolve(&url).await?;
        let kind = value["kind"].as_str().unwrap_or("unknown").to_string();
        if kind != expected {
            return Err(Error::UnexpectedKind {
                url,
                kind,
                expected,
            });
        }
        serde_json::from_value(value).map_err(|source| Error::Json { url, source })
    }

    /// The signed-in user (needs a session token).
    pub async fn me_raw(&self) -> Result<User> {
        if !self.is_signed_in() {
            return Err(Error::NotSignedIn);
        }
        self.get_json(self.api_url("me", &[])?).await
    }

    /// Resolves any soundcloud.com URL to its API object.
    pub async fn resolve<T: DeserializeOwned>(&self, soundcloud_url: &str) -> Result<T> {
        self.get_json(self.api_url("resolve", &[("url", soundcloud_url)])?)
            .await
    }

    // ---- Search ---------------------------------------------------------------

    /// One page of search results: `kind` is `tracks`, `users`, or `playlists` (raw
    /// api-v2 objects). The page's `next_href` says whether there are more.
    pub async fn search_raw<T: DeserializeOwned>(
        &self,
        kind: &str,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page<T>> {
        let (offset, limit) = (offset.to_string(), limit.to_string());
        let url = self.api_url(
            &format!("search/{kind}"),
            &[
                ("q", query),
                ("offset", &offset),
                ("limit", &limit),
                ("linked_partitioning", "1"),
            ],
        )?;
        self.get_json(url).await
    }

    /// Resolves a soundcloud.com URL to a track, user, or playlist (raw api-v2 object).
    pub async fn resolve_any_raw(&self, soundcloud_url: &str) -> Result<serde_json::Value> {
        self.resolve(soundcloud_url.trim()).await
    }

    // ---- Likes ----------------------------------------------------------------

    /// All liked tracks of a user, newest first. `max` stops early.
    pub async fn track_likes_raw(
        &self,
        user_id: u64,
        max: Option<usize>,
    ) -> Result<Vec<TrackLike>> {
        let url = self.api_url(
            &format!("users/{user_id}/track_likes"),
            &[("limit", LIKES_PAGE_SIZE), ("linked_partitioning", "1")],
        )?;
        self.paginate(url, max).await
    }

    /// All liked playlists and albums of a user, newest first.
    pub async fn playlist_likes_raw(&self, user_id: u64) -> Result<Vec<PlaylistLike>> {
        let url = self.api_url(
            &format!("users/{user_id}/likes"),
            &[("limit", LIKES_PAGE_SIZE), ("linked_partitioning", "1")],
        )?;
        let items: Vec<LikeItem> = self.paginate(url, None).await?;
        Ok(items
            .into_iter()
            .filter_map(|item| {
                item.playlist.map(|playlist| PlaylistLike {
                    created_at: item.created_at,
                    playlist,
                })
            })
            .collect())
    }

    // ---- Playlists ------------------------------------------------------------

    /// Playlists and albums created by a user.
    pub async fn user_playlists_raw(&self, user_id: u64) -> Result<Vec<Playlist>> {
        let url = self.api_url(
            &format!("users/{user_id}/playlists"),
            &[("limit", PLAYLISTS_PAGE_SIZE), ("linked_partitioning", "1")],
        )?;
        self.paginate(url, None).await
    }

    pub async fn playlist_raw(&self, playlist_id: u64) -> Result<Playlist> {
        self.playlist_with_token(playlist_id, None).await
    }

    /// A playlist; `secret_token` is needed for private playlists shared by link.
    async fn playlist_with_token(
        &self,
        playlist_id: u64,
        secret_token: Option<&str>,
    ) -> Result<Playlist> {
        let query: Vec<(&str, &str)> = secret_token
            .map(|t| ("secret_token", t))
            .into_iter()
            .collect();
        self.get_json(self.api_url(&format!("playlists/{playlist_id}"), &query)?)
            .await
    }

    /// Makes sure every track of the playlist is fully loaded: fetches the playlist
    /// again if its track list is incomplete, then replaces stubs with full tracks.
    /// Tracks that SoundCloud no longer returns (deleted, private) stay stubs.
    pub async fn load_playlist_tracks(&self, playlist: &mut Playlist) -> Result<()> {
        let secret_token = playlist.secret_token.clone();
        if (playlist.tracks.len() as u64) < playlist.track_count() {
            let full = self
                .playlist_with_token(playlist.id, secret_token.as_deref())
                .await?;
            playlist.tracks = full.tracks;
        }
        let stub_ids: Vec<u64> = playlist
            .tracks
            .iter()
            .filter(|t| t.is_stub())
            .map(|t| t.id)
            .collect();
        if stub_ids.is_empty() {
            return Ok(());
        }
        // Tracks of a private playlist shared by link are only returned with the
        // playlist's id and secret token.
        let playlist_id = playlist.id.to_string();
        let context: Vec<(&str, &str)> = match &secret_token {
            Some(token) => vec![("playlistId", &playlist_id), ("playlistSecretToken", token)],
            None => Vec::new(),
        };
        let full: HashMap<u64, Track> = self
            .fetch_tracks_by_ids(&stub_ids, &context)
            .await?
            .into_iter()
            .map(|t| (t.id, t))
            .collect();
        for track in playlist.tracks.iter_mut().filter(|t| t.is_stub()) {
            if let Some(full_track) = full.get(&track.id) {
                *track = full_track.clone();
            }
        }
        Ok(())
    }

    // ---- Feed and followings ------------------------------------------------------

    /// The signed-in user's feed (posts and reposts of the accounts they follow), newest
    /// first. Stops at the first item posted at or before `since` (ISO 8601), or after
    /// `max` items.
    pub async fn feed_raw(&self, since: Option<&str>, max: usize) -> Result<Vec<StreamItem>> {
        if !self.is_signed_in() {
            return Err(Error::NotSignedIn);
        }
        let url = self.api_url(
            "stream",
            &[("limit", FEED_PAGE_SIZE), ("linked_partitioning", "1")],
        )?;
        self.paginate_with(url, Some(max), None, |item: &StreamItem| {
            since.is_some_and(|since| {
                item.created_at
                    .as_deref()
                    .is_some_and(|created| created <= since)
            })
        })
        .await
    }

    /// The accounts a user follows.
    pub async fn followings_raw(&self, user_id: u64) -> Result<Vec<User>> {
        let url = self.api_url(
            &format!("users/{user_id}/followings"),
            &[("limit", USERS_PAGE_SIZE), ("linked_partitioning", "1")],
        )?;
        self.paginate(url, None).await
    }

    /// A user's newest uploads, newest first: `max` of them, from the first few pages.
    pub async fn user_tracks_raw(&self, user_id: u64, max: Option<usize>) -> Result<Vec<Track>> {
        let limit = max.map_or(LIKES_PAGE_SIZE.to_string(), |m| m.clamp(1, 200).to_string());
        let url = self.api_url(
            &format!("users/{user_id}/tracks"),
            &[("limit", &limit), ("linked_partitioning", "1")],
        )?;
        self.paginate_with(url, max, Some(MAX_UPLOAD_PAGES), |_| false)
            .await
    }

    // ---- Tracks ---------------------------------------------------------------

    pub async fn track_raw(&self, track_id: u64) -> Result<Track> {
        self.get_json(self.api_url(&format!("tracks/{track_id}"), &[])?)
            .await
    }

    /// Resolves a track URL (`https://soundcloud.com/artist/track`).
    pub async fn resolve_track_raw(&self, track_url: &str) -> Result<Track> {
        self.resolve_kind(track_url.trim().to_string(), "track")
            .await
    }

    // ---- Streams --------------------------------------------------------------

    /// Picks the best playable stream of a fully loaded track and resolves its
    /// short-lived URL (valid for about two hours). Encrypted (DRM) streams are never
    /// used; if one candidate fails, the next one is tried.
    ///
    /// Some tracks list plain MP3 streams that answer 404 and are really only available
    /// DRM-protected; those report [`Error::NoPlayableStream`] with `encrypted_only`.
    pub async fn stream_raw(&self, track: &Track) -> Result<StreamInfo> {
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

    // ---- Original downloads -----------------------------------------------------

    /// The URL of the original file the uploader made available for download (often
    /// lossless). Only for tracks with downloads enabled (see [`Track::is_downloadable`]);
    /// SoundCloud requires a logged-in session for it. The URL is short-lived.
    pub async fn download_url_raw(&self, track: &Track) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Download {
            #[serde(rename = "redirectUri")]
            redirect_uri: String,
        }
        if track.downloadable != Some(true) {
            return Err(Error::NotDownloadable {
                track_id: track.id,
                reason: DownloadUnavailable::NotEnabled,
            });
        }
        if track.has_downloads_left == Some(false) {
            return Err(Error::NotDownloadable {
                track_id: track.id,
                reason: DownloadUnavailable::LimitReached,
            });
        }
        let query: Vec<(&str, &str)> = track
            .secret_token
            .as_deref()
            .map(|t| ("secret_token", t))
            .into_iter()
            .collect();
        let url = self.api_url(&format!("tracks/{}/download", track.id), &query)?;
        // 401 and 403 mean "log in" and "not for you" here, not a rotated client_id.
        match self.get_json_with::<Download>(url, false).await {
            Ok(download) => Ok(download.redirect_uri),
            Err(Error::Status { status, .. }) if status == StatusCode::UNAUTHORIZED => {
                Err(Error::NotSignedIn)
            }
            Err(Error::Status { status, .. })
                if status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND =>
            {
                Err(Error::NotDownloadable {
                    track_id: track.id,
                    reason: DownloadUnavailable::Refused,
                })
            }
            Err(e) => Err(e),
        }
    }

    /// Requests the real stream URL of one transcoding.
    pub async fn stream_url(&self, track: &Track, transcoding: &Transcoding) -> Result<String> {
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

    /// Full track objects for the given ids, in batches. Missing ids are skipped.
    pub async fn tracks_by_ids(&self, ids: &[u64]) -> Result<Vec<Track>> {
        self.fetch_tracks_by_ids(ids, &[]).await
    }

    async fn fetch_tracks_by_ids(&self, ids: &[u64], extra: &[(&str, &str)]) -> Result<Vec<Track>> {
        let mut tracks = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(TRACK_IDS_PER_REQUEST) {
            let ids = chunk
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let mut query = vec![("ids", ids.as_str())];
            query.extend_from_slice(extra);
            let page: Vec<Track> = self.get_json(self.api_url("tracks", &query)?).await?;
            tracks.extend(page);
        }
        Ok(tracks)
    }

    // ---- Plumbing -------------------------------------------------------------

    fn api_url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url> {
        let mut url = self.config.api_base.join(path)?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    /// Follows `next_href` until it runs out or `max` items are collected.
    ///
    /// SoundCloud filters unavailable items (deleted or private tracks) out of each page
    /// after paging, so a page can be short or even empty while more pages follow.
    /// Only a long run of empty pages stops early, as a guard against endless cursors.
    async fn paginate<T: DeserializeOwned>(
        &self,
        first: Url,
        max: Option<usize>,
    ) -> Result<Vec<T>> {
        self.paginate_with(first, max, None, |_| false).await
    }

    /// Like [`Self::paginate`], but also stops after `max_pages` pages, and at the first
    /// item `stop` returns true for (which is left out).
    async fn paginate_with<T: DeserializeOwned>(
        &self,
        first: Url,
        max: Option<usize>,
        max_pages: Option<u32>,
        stop: impl Fn(&T) -> bool,
    ) -> Result<Vec<T>> {
        let mut items = Vec::new();
        let mut empty_pages = 0;
        let mut pages = 0;
        let mut next = Some(first);
        while let Some(url) = next.take() {
            if max_pages.is_some_and(|max| pages >= max) {
                break;
            }
            pages += 1;
            let page: Page<T> = self.get_json(url).await?;
            if page.collection.is_empty() {
                empty_pages += 1;
                if empty_pages >= MAX_EMPTY_PAGES_IN_A_ROW {
                    warn!("{empty_pages} empty pages in a row, stopping pagination");
                    break;
                }
            } else {
                empty_pages = 0;
            }
            let mut stopped = false;
            for item in page.collection {
                if stop(&item) {
                    stopped = true;
                    break;
                }
                items.push(item);
            }
            if stopped {
                break;
            }
            if let Some(max) = max
                && items.len() >= max
            {
                items.truncate(max);
                break;
            }
            next = page.next_href.as_deref().map(Url::parse).transpose()?;
        }
        Ok(items)
    }

    /// GET an API URL as JSON: adds `client_id` (and the session token), throttles,
    /// re-discovers the `client_id` once on 401/403, and retries 429/5xx with backoff.
    async fn get_json<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        self.get_json_with(url, true).await
    }

    /// Like [`Self::get_json`]; with `rotate_on_auth_error == false`, a 401/403 is
    /// returned as is instead of being treated as a rotated `client_id` (for endpoints
    /// where those codes mean something else).
    async fn get_json_with<T: DeserializeOwned>(
        &self,
        url: Url,
        rotate_on_auth_error: bool,
    ) -> Result<T> {
        let shown = shown_url(&url);
        let mut attempt = 0;
        let mut refreshed_client_id = !rotate_on_auth_error;
        loop {
            self.throttle().await;
            let client_id = self.client_id().await?;
            let mut request = self
                .http
                .get(with_client_id(&url, &client_id))
                .header(ACCEPT, "application/json");
            if let Some(token) = &self.config.oauth_token {
                request = request.header(AUTHORIZATION, format!("OAuth {token}"));
            }
            debug!(url = %shown, "GET");

            let response = match request.send().await {
                Ok(response) => response,
                Err(e) if attempt < self.config.max_retries && !e.is_builder() => {
                    attempt += 1;
                    let delay = self.backoff(attempt, None);
                    warn!(url = %shown, error = %e.without_url(), ?delay, "request failed, retrying");
                    tokio::time::sleep(delay).await;
                    continue;
                }
                Err(source) => {
                    return Err(Error::Http {
                        url: shown,
                        source: source.without_url(),
                    });
                }
            };

            let status = response.status();
            // A 403 from the bot protection isn't about the client_id: don't rotate it.
            if status == StatusCode::FORBIDDEN && response.headers().contains_key("x-datadome") {
                return Err(Error::BotProtection { url: shown });
            }
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                if !refreshed_client_id {
                    refreshed_client_id = true;
                    // Either the client_id rotated or the session token is invalid;
                    // a fresh client_id fixes the first case.
                    info!(url = %shown, %status, "request rejected, retrying with a freshly discovered client_id");
                    self.refresh_client_id().await?;
                    continue;
                }
                return Err(Error::Status { url: shown, status });
            }
            if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                if attempt < self.config.max_retries {
                    attempt += 1;
                    let retry_after = response
                        .headers()
                        .get(RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(Duration::from_secs);
                    let delay = self.backoff(attempt, retry_after);
                    warn!(url = %shown, %status, ?delay, "SoundCloud asked us to slow down, retrying");
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(Error::Status { url: shown, status });
            }
            if !status.is_success() {
                return Err(Error::Status { url: shown, status });
            }

            let body = response.text().await.map_err(|source| Error::Http {
                url: shown.clone(),
                source: source.without_url(),
            })?;
            self.dump_raw(&url, &body)?;
            return serde_json::from_str(&body)
                .map_err(|source| Error::Json { url: shown, source });
        }
    }

    /// GET a web page or script as text (no `client_id`).
    async fn fetch_text(&self, url: Url) -> Result<String> {
        self.throttle().await;
        let shown = shown_url(&url);
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|source| Error::Http {
                url: shown.clone(),
                source: source.without_url(),
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::Status { url: shown, status });
        }
        response.text().await.map_err(|source| Error::Http {
            url: shown,
            source: source.without_url(),
        })
    }

    /// Waits for the rate limiter (see [`RateLimit`]).
    async fn throttle(&self) {
        let Some(limiter) = &self.rate_limiter else {
            return;
        };
        let wait = limiter.lock().await.reserve(Instant::now());
        if !wait.is_zero() {
            debug!(?wait, "rate limit: waiting");
            tokio::time::sleep(wait).await;
        }
    }

    fn backoff(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        retry_after
            .unwrap_or(self.config.retry_base_delay * 2u32.saturating_pow(attempt - 1))
            .min(Duration::from_secs(60))
    }

    fn dump_raw(&self, url: &Url, body: &str) -> Result<()> {
        let Some(dir) = &self.config.raw_dump_dir else {
            return Ok(());
        };
        let n = self.dump_counter.fetch_add(1, Ordering::Relaxed);
        let name: String = url
            .path()
            .trim_matches('/')
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let path = dir.join(format!("{n:04}-{name}.json"));
        std::fs::write(&path, body).map_err(|source| Error::Dump {
            path: path.display().to_string(),
            source,
        })
    }
}

/// Query parameters that grant access and must not show up in logs or error messages.
const SECRET_PARAMS: &[&str] = &["track_authorization", "secret_token"];

/// `url` for logs and error messages, with the values of [`SECRET_PARAMS`] hidden.
fn shown_url(url: &Url) -> String {
    if !url
        .query_pairs()
        .any(|(k, _)| SECRET_PARAMS.contains(&k.as_ref()))
    {
        return url.to_string();
    }
    let mut shown = url.clone();
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| {
            let v = if SECRET_PARAMS.contains(&k.as_ref()) {
                "…".into()
            } else {
                v.into_owned()
            };
            (k.into_owned(), v)
        })
        .collect();
    shown.query_pairs_mut().clear().extend_pairs(pairs);
    shown.to_string()
}

/// `url` with its `client_id` query parameter set to `client_id`.
/// (`next_href` links come without one, and a rotated id must replace the old one.)
fn with_client_id(url: &Url, client_id: &str) -> Url {
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| key != "client_id")
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    let mut url = url.clone();
    url.set_query(None);
    {
        let mut query = url.query_pairs_mut();
        for (key, value) in &pairs {
            query.append_pair(key, value);
        }
        query.append_pair("client_id", client_id);
    }
    url
}

/// Turns a profile URL or bare permalink into a canonical profile URL.
///
/// Accepts `forss`, `soundcloud.com/forss`, `https://soundcloud.com/forss/likes`, and
/// `https://m.soundcloud.com/forss`. Anything else on another host is rejected.
pub fn profile_url(web_base: &Url, input: &str) -> Result<String> {
    let input = input.trim().trim_end_matches('/');
    let invalid = || Error::InvalidProfile(input.to_string());
    let is_permalink = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };

    if is_permalink(input) {
        return Ok(web_base.join(input)?.to_string());
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&with_scheme).map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(invalid)?;
    let soundcloud_host = matches!(
        host,
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com"
    ) || web_base.host_str() == Some(host);
    if !soundcloud_host {
        return Err(invalid());
    }
    let permalink = url
        .path_segments()
        .and_then(|mut segments| segments.next())
        .filter(|s| is_permalink(s))
        .ok_or_else(invalid)?;
    Ok(web_base.join(permalink)?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_urls_hide_access_tokens() {
        let url = Url::parse(
            "https://api-v2.soundcloud.com/media/x/stream/hls?track_authorization=eyJabc&secret_token=s-123&limit=5",
        )
        .unwrap();
        let shown = shown_url(&url);
        assert!(
            !shown.contains("eyJabc") && !shown.contains("s-123"),
            "{shown}"
        );
        assert!(shown.contains("limit=5"));
        let plain = Url::parse("https://api-v2.soundcloud.com/tracks?ids=1,2").unwrap();
        assert_eq!(shown_url(&plain), plain.to_string());
    }

    fn web() -> Url {
        Url::parse("https://soundcloud.com/").unwrap()
    }

    #[test]
    fn profile_url_accepts_common_forms() {
        for input in [
            "forss",
            "soundcloud.com/forss",
            "https://soundcloud.com/forss",
            "https://soundcloud.com/forss/",
            "https://soundcloud.com/forss/likes",
            "https://m.soundcloud.com/forss",
            "  https://www.soundcloud.com/forss?ref=x  ",
        ] {
            assert_eq!(
                profile_url(&web(), input).unwrap(),
                "https://soundcloud.com/forss",
                "{input}"
            );
        }
    }

    #[test]
    fn profile_url_rejects_other_input() {
        for input in [
            "",
            "https://example.com/forss",
            "https://soundcloud.com/",
            "not a url!",
        ] {
            assert!(profile_url(&web(), input).is_err(), "{input}");
        }
    }

    #[test]
    fn client_id_is_added_or_replaced() {
        let url =
            Url::parse("https://api-v2.soundcloud.com/x?offset=5&client_id=OLD&limit=2").unwrap();
        assert_eq!(
            with_client_id(&url, "NEW").as_str(),
            "https://api-v2.soundcloud.com/x?offset=5&limit=2&client_id=NEW"
        );
        let url = Url::parse("https://api-v2.soundcloud.com/me").unwrap();
        assert_eq!(
            with_client_id(&url, "ID").as_str(),
            "https://api-v2.soundcloud.com/me?client_id=ID"
        );
    }
}
