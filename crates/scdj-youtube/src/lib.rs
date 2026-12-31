//! YouTube search for ScDJ, read from the results page that youtube.com itself shows. No
//! API key or account is needed.
//!
//! The page's data is undocumented and can change; keep all knowledge about it in this
//! crate (`parse.rs`). Saving a video's audio is `YouTubeProvider` in `scdj-acquire`.

mod parse;

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{ACCEPT_LANGUAGE, COOKIE};
use serde_json::Value;
use url::Url;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not reach YouTube: {0}")]
    Http(#[source] reqwest::Error),

    #[error("YouTube returned HTTP {0}")]
    Status(StatusCode),

    #[error("could not read YouTube's results (did the page layout change?)")]
    Layout,
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.without_url())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YtVideo {
    pub id: String,
    pub title: String,
    /// The name of the channel that uploaded it.
    pub channel: String,
    /// `None` for live streams and premieres.
    pub duration_ms: Option<u64>,
    pub thumbnail_url: Option<String>,
}

impl YtVideo {
    pub fn url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YtChannel {
    pub id: String,
    pub name: String,
    pub url: String,
    pub subscribers: Option<u64>,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YtPlaylist {
    pub id: String,
    pub title: String,
    pub channel: Option<String>,
    pub video_count: u64,
    pub thumbnail_url: Option<String>,
}

impl YtPlaylist {
    pub fn url(&self) -> String {
        format!("https://www.youtube.com/playlist?list={}", self.id)
    }
}

/// What the results page is narrowed to: its "Type" filter, as the `sp` parameter.
const VIDEOS: &str = "EgIQAQ==";
const CHANNELS: &str = "EgIQAg==";
const PLAYLISTS: &str = "EgIQAw==";

/// "Reject all" on the cookie page that YouTube shows in Europe instead of the results.
const CONSENT_REJECTED: &str = "SOCS=CAI";

#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    results_url: Url,
}

impl Client {
    pub fn new(http: reqwest::Client) -> Self {
        let url = Url::parse("https://www.youtube.com/results").expect("a valid URL");
        Self::with_results_url(http, url)
    }

    /// With another address of the results page, for tests.
    pub fn with_results_url(http: reqwest::Client, results_url: Url) -> Self {
        Self { http, results_url }
    }

    /// Videos matching `query`: the first page of results (about 20), best match first.
    pub async fn search_videos(&self, query: &str) -> Result<Vec<YtVideo>> {
        parse::results(&self.page(query, VIDEOS).await?, parse::video)
    }

    /// Channels matching `query` (first page).
    pub async fn search_channels(&self, query: &str) -> Result<Vec<YtChannel>> {
        parse::results(&self.page(query, CHANNELS).await?, parse::channel)
    }

    /// Playlists matching `query` (first page).
    pub async fn search_playlists(&self, query: &str) -> Result<Vec<YtPlaylist>> {
        parse::results(&self.page(query, PLAYLISTS).await?, parse::playlist)
    }

    async fn page(&self, query: &str, filter: &str) -> Result<Value> {
        let response = self
            .http
            .get(self.results_url.clone())
            // English, so that the counts can be parsed.
            .query(&[("search_query", query), ("sp", filter), ("hl", "en")])
            .header(ACCEPT_LANGUAGE, "en")
            .header(COOKIE, CONSENT_REJECTED)
            .timeout(Duration::from_secs(10))
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(Error::Status(response.status()));
        }
        parse::initial_data(&response.text().await?)
    }
}
