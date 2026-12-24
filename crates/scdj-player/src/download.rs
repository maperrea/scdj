//! HTTP requests for stream data, with retries.

use std::time::Duration;

use scdj_soundcloud::hls::MediaPlaylist;
use tracing::warn;
use url::Url;

use crate::error::{Error, Result};

const MAX_ATTEMPTS: u32 = 4;

/// Fetches and parses an HLS media playlist.
pub(crate) async fn fetch_playlist(http: &reqwest::Client, url: &Url) -> Result<MediaPlaylist> {
    let body = fetch_bytes(http, url).await?;
    Ok(MediaPlaylist::parse(url, &body)?)
}

pub(crate) async fn fetch_bytes(http: &reqwest::Client, url: &Url) -> Result<Vec<u8>> {
    retrying(|| async {
        let response = http.get(url.clone()).send().await?;
        Ok(check_status(response)?.bytes().await?.to_vec())
    })
    .await
}

pub(crate) fn check_status(response: reqwest::Response) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else {
        Err(Error::Status(status.as_u16()))
    }
}

/// Repeats `op` with a growing delay while it fails for a passing reason.
pub(crate) async fn retrying<T, Fut>(mut op: impl FnMut() -> Fut) -> Result<T>
where
    Fut: Future<Output = Result<T>>,
{
    let mut attempt = 0;
    loop {
        match op().await {
            Err(e) if is_transient(&e) && attempt + 1 < MAX_ATTEMPTS => {
                attempt += 1;
                warn!(error = %e, attempt, "stream download failed, retrying");
                tokio::time::sleep(Duration::from_millis(250 * 2u64.pow(attempt))).await;
            }
            other => return other,
        }
    }
}

fn is_transient(error: &Error) -> bool {
    match error {
        Error::Http(e) => !e.is_builder(),
        Error::Status(status) => *status == 429 || *status >= 500,
        _ => false,
    }
}

/// The CDN refuses an expired signed URL with one of these.
pub(crate) fn is_expired(error: &Error) -> bool {
    matches!(error, Error::Status(401 | 403 | 410))
}
