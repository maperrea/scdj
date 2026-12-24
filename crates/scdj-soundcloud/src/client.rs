//! HTTP client for SoundCloud's public web API (`api-v2.soundcloud.com`): the `client_id`,
//! the session token, throttling, retries, and pagination. The endpoints are in `api_v2.rs`,
//! which implements [`SoundCloudSource`] for [`Client`].

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, AUTHORIZATION, RETRY_AFTER};
use serde::de::DeserializeOwned;
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, info, warn};
use url::Url;

use crate::client_id;
use crate::error::{Error, Result};
use crate::models::Page;
use crate::rate_limit::{RateLimit, TokenBucket};
use crate::source::{ScUser, SoundCloudSource};

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0";

/// Pagination gives up after this many consecutive empty pages.
const MAX_EMPTY_PAGES_IN_A_ROW: u32 = 10;

/// An HTTP client for SoundCloud's file servers (streams, downloads, artwork), which see
/// the same browser as the API does.
pub fn http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        // A redirect would pass a signed URL on as the Referer.
        .referer(false)
        .build()
}

/// Has no `Debug` on purpose, so the session token can't end up in logs.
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
    shared: Arc<Shared>,
}

/// What the clients of different sessions have in common (see [`Client::with_session`]).
struct Shared {
    client_id: RwLock<Option<String>>,
    rate_limiter: Option<Mutex<TokenBucket>>,
    dump_counter: AtomicU32,
}

/// The parts of an API response that decide what happens next.
struct Reply {
    status: StatusCode,
    bot_protection: bool,
    retry_after: Option<Duration>,
    body: String,
}

impl Client {
    pub fn new(config: Config) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(config.user_agent.clone())
            .referer(false)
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
        let shared = Shared {
            client_id: RwLock::new(config.client_id.clone()),
            rate_limiter: config
                .rate_limit
                .map(|limit| Mutex::new(TokenBucket::new(limit, Instant::now()))),
            dump_counter: AtomicU32::new(0),
        };
        Ok(Self {
            http,
            config,
            shared: Arc::new(shared),
        })
    }

    /// A client for another session (or none) that shares this one's `client_id` and rate
    /// limit. It doesn't save raw responses.
    pub fn with_session(&self, oauth_token: Option<String>) -> Self {
        Self {
            http: self.http.clone(),
            config: Config {
                oauth_token,
                raw_dump_dir: None,
                ..self.config.clone()
            },
            shared: self.shared.clone(),
        }
    }

    /// Whose session `oauth_token` is; `None` if SoundCloud doesn't accept it (expired,
    /// logged out). An error says nothing about the session.
    pub async fn account_of(&self, oauth_token: &str) -> Result<Option<ScUser>> {
        match self.with_session(Some(oauth_token.into())).me().await {
            Ok(user) => Ok(Some(user)),
            Err(e) if e.is_auth() => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub(crate) fn has_token(&self) -> bool {
        self.config.oauth_token.is_some()
    }

    pub(crate) fn web_base(&self) -> &Url {
        &self.config.web_base
    }

    /// The `client_id` in use, if one is known yet (e.g. to cache it).
    pub async fn current_client_id(&self) -> Option<String> {
        self.shared.client_id.read().await.clone()
    }

    /// The `client_id` in use, discovering one if none is known yet.
    pub async fn client_id(&self) -> Result<String> {
        match self.current_client_id().await {
            Some(id) => Ok(id),
            None => self.replace_client_id(None).await,
        }
    }

    /// Discards the current `client_id` and discovers a fresh one.
    pub async fn refresh_client_id(&self) -> Result<String> {
        let current = self.current_client_id().await;
        self.replace_client_id(current.as_deref()).await
    }

    /// Discovers a `client_id` to use instead of `old`, unless another request already did.
    async fn replace_client_id(&self, old: Option<&str>) -> Result<String> {
        let mut slot = self.shared.client_id.write().await;
        if let Some(id) = slot.as_deref()
            && Some(id) != old
        {
            return Ok(id.to_string());
        }
        let id = self.discover_client_id().await?;
        *slot = Some(id.clone());
        Ok(id)
    }

    async fn discover_client_id(&self) -> Result<String> {
        let home = self
            .fetch_text(self.config.web_base.clone())
            .await
            .map_err(|e| match e {
                Error::Status { status, .. } => Error::ClientIdLookup { status },
                e => e,
            })?;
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

    pub(crate) fn api_url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url> {
        let mut url = self.config.api_base.join(path)?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    /// Follows `next_href` until it runs out or `max` items are collected. Fewer than `max`
    /// means that's all there is: callers take what's missing for removed.
    pub(crate) async fn paginate<T: DeserializeOwned>(
        &self,
        first: Url,
        max: Option<usize>,
    ) -> Result<Vec<T>> {
        let url = shown_url(&first);
        match self.paginate_with(first, max, None, |_| false).await? {
            (items, true) => Ok(items),
            (_, false) => Err(Error::EndlessPages { url }),
        }
    }

    /// Like [`Self::paginate`], but also stops after `max_pages` pages, and at the first
    /// item `stop` returns true for (which is left out).
    ///
    /// SoundCloud filters unavailable items (deleted or private tracks) out of each page
    /// after paging, so a page can be short or even empty while more pages follow. A long
    /// run of empty pages ends it, as a guard against endless cursors; the second value is
    /// false then.
    pub(crate) async fn paginate_with<T: DeserializeOwned>(
        &self,
        first: Url,
        max: Option<usize>,
        max_pages: Option<u32>,
        stop: impl Fn(&T) -> bool,
    ) -> Result<(Vec<T>, bool)> {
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
            } else {
                empty_pages = 0;
            }
            for item in page.collection {
                if stop(&item) {
                    return Ok((items, true));
                }
                items.push(item);
            }
            if let Some(max) = max
                && items.len() >= max
            {
                items.truncate(max);
                break;
            }
            next = page.next_href.as_deref().map(Url::parse).transpose()?;
            if next.is_some() && empty_pages >= MAX_EMPTY_PAGES_IN_A_ROW {
                warn!("{empty_pages} empty pages in a row, stopping pagination");
                return Ok((items, false));
            }
        }
        Ok((items, true))
    }

    /// GET an API URL as JSON: adds `client_id` (and the session token), throttles,
    /// re-discovers the `client_id` once on 401/403, and retries network errors, 429 and
    /// 5xx with backoff.
    pub(crate) async fn get_json<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        self.get_json_with(url, &[StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN])
            .await
    }

    /// Like [`Self::get_json`], for endpoints where not all of 401 and 403 can mean a
    /// rotated `client_id`: only the statuses in `rediscover_on` are taken for that.
    pub(crate) async fn get_json_with<T: DeserializeOwned>(
        &self,
        url: Url,
        rediscover_on: &[StatusCode],
    ) -> Result<T> {
        let shown = shown_url(&url);
        let mut attempt = 0;
        let mut rediscovered = false;
        loop {
            self.throttle().await;
            let client_id = self.client_id().await?;
            debug!(url = %shown, "GET");
            let (error, retry_after) = match self.send(&url, &client_id).await {
                Ok(reply) if reply.status.is_success() => {
                    self.dump_raw(&url, &reply.body)?;
                    return serde_json::from_str(&reply.body)
                        .map_err(|source| Error::Json { url: shown, source });
                }
                // Not about the client_id: don't rotate it.
                Ok(reply) if reply.bot_protection => {
                    return Err(Error::BotProtection { url: shown });
                }
                Ok(reply) => {
                    let status = reply.status;
                    let error = Error::Status {
                        url: shown.clone(),
                        status,
                    };
                    if rediscover_on.contains(&status) && !rediscovered {
                        rediscovered = true;
                        // Either the client_id rotated or the session token is invalid;
                        // a new client_id fixes the first case.
                        info!(url = %shown, %status, "request rejected, checking the client_id");
                        if self.replace_client_id(Some(&client_id)).await? != client_id {
                            continue;
                        }
                    }
                    if status != StatusCode::TOO_MANY_REQUESTS && !status.is_server_error() {
                        return Err(error);
                    }
                    (error, reply.retry_after)
                }
                Err(source) => {
                    let retry = !source.is_builder();
                    let error = Error::Http {
                        url: shown.clone(),
                        source: source.without_url(),
                    };
                    if !retry {
                        return Err(error);
                    }
                    (error, None)
                }
            };
            if attempt >= self.config.max_retries {
                return Err(error);
            }
            attempt += 1;
            let delay = self.backoff(attempt, retry_after);
            warn!(%error, ?delay, "request failed, retrying");
            tokio::time::sleep(delay).await;
        }
    }

    /// Sends one API request and reads the whole response.
    async fn send(&self, url: &Url, client_id: &str) -> reqwest::Result<Reply> {
        let mut request = self
            .http
            .get(with_client_id(url, client_id))
            .header(ACCEPT, "application/json");
        // Some URLs come from responses (`next_href`, streams): the token goes to the API only.
        if let Some(token) = &self.config.oauth_token
            && url.origin() == self.config.api_base.origin()
        {
            request = request.header(AUTHORIZATION, format!("OAuth {token}"));
        }
        let response = request.send().await?;
        let status = response.status();
        let headers = response.headers();
        Ok(Reply {
            status,
            bot_protection: status == StatusCode::FORBIDDEN && headers.contains_key("x-datadome"),
            retry_after: headers
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .map(Duration::from_secs),
            body: response.text().await?,
        })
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
        let Some(limiter) = &self.shared.rate_limiter else {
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
        let n = self.shared.dump_counter.fetch_add(1, Ordering::Relaxed);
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
const SECRET_PARAMS: &[&str] = &["track_authorization", "secret_token", "playlistSecretToken"];

/// `url` for logs and error messages, with the values of [`SECRET_PARAMS`] and the secret
/// of a private link (also one to `/resolve`) hidden.
fn shown_url(url: &Url) -> String {
    if !url
        .query_pairs()
        .any(|(k, _)| k == "url" || SECRET_PARAMS.contains(&k.as_ref()))
    {
        return url.to_string();
    }
    let mut shown = url.clone();
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| {
            let v = if SECRET_PARAMS.contains(&k.as_ref()) {
                "…".into()
            } else if k == "url" {
                shown_link(&v)
            } else {
                v.into_owned()
            };
            (k.into_owned(), v)
        })
        .collect();
    shown.query_pairs_mut().clear().extend_pairs(pairs);
    shown.as_str().replace("%E2%80%A6", "…")
}

/// A page's link for logs and error messages: a private one ends in a secret (`/s-XXXX`).
pub(crate) fn shown_link(link: &str) -> String {
    let (path, query) = link.split_at(link.find(['?', '#']).unwrap_or(link.len()));
    match path.trim_end_matches('/').rsplit_once('/') {
        Some((start, last)) if last.starts_with("s-") => format!("{start}/s-…{query}"),
        _ => link.to_string(),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_urls_hide_access_tokens() {
        let url = Url::parse(
            "https://api-v2.soundcloud.com/media/x/stream/hls?track_authorization=eyJabc&secret_token=s-123&playlistSecretToken=s-456&limit=5",
        )
        .unwrap();
        let shown = shown_url(&url);
        assert!(
            !shown.contains("eyJabc") && !shown.contains("s-"),
            "{shown}"
        );
        assert!(shown.contains("limit=5"));
        let link = "https://soundcloud.com/user/track/s-AbC123";
        assert_eq!(shown_link(link), "https://soundcloud.com/user/track/s-…");
        assert_eq!(
            shown_link(&format!("{link}/?si=1")),
            "https://soundcloud.com/user/track/s-…?si=1"
        );
        let resolve =
            Url::parse_with_params("https://api-v2.soundcloud.com/resolve", [("url", link)])
                .unwrap();
        let shown = shown_url(&resolve);
        assert!(
            shown.contains("s-…") && !shown.contains("AbC123"),
            "{shown}"
        );
        let plain = Url::parse("https://api-v2.soundcloud.com/tracks?ids=1,2").unwrap();
        assert_eq!(shown_url(&plain), plain.to_string());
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
