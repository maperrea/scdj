//! Downloads a stream into a [`BufferWriter`] while it is being decoded.

use std::time::Duration;

use tracing::{debug, warn};
use url::Url;

use crate::buffer::BufferWriter;
use crate::error::{Error, Result};
use crate::hls::{MediaPlaylist, parse_media_playlist};

pub(crate) const MAX_ATTEMPTS: u32 = 4;

/// Fetches and parses an HLS media playlist.
pub async fn fetch_playlist(http: &reqwest::Client, url: &Url) -> Result<MediaPlaylist> {
    let body = fetch_bytes(http, url, "the playlist").await?;
    parse_media_playlist(url, &body)
}

/// Downloads the init segment and all media segments in order.
pub async fn download_hls(
    http: &reqwest::Client,
    playlist: &MediaPlaylist,
    writer: &BufferWriter,
) -> Result<()> {
    if let Some(init) = &playlist.init {
        let bytes = fetch_bytes(http, init, "the init segment").await?;
        writer.push(&bytes);
    }
    for (i, segment) in playlist.segments.iter().enumerate() {
        if writer.is_cancelled() {
            return Err(Error::Stopped);
        }
        // Whole segments are pushed at once, so a retried segment never leaves
        // half-written data in the buffer.
        let bytes = fetch_bytes(http, &segment.url, "a segment").await?;
        debug!(segment = i, bytes = bytes.len(), "segment downloaded");
        writer.push(&bytes);
    }
    Ok(())
}

/// Streams a single file into the buffer; resumes with a range request after errors.
pub async fn download_progressive(
    http: &reqwest::Client,
    url: &Url,
    writer: &BufferWriter,
) -> Result<()> {
    let mut attempt = 0;
    loop {
        let offset = writer.len();
        let mut request = http.get(url.clone());
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let result: Result<()> = async {
            let mut response = request.send().await?;
            let status = response.status();
            if !status.is_success() {
                return Err(Error::Status {
                    what: "the stream",
                    status: status.as_u16(),
                });
            }
            if offset > 0 && status != reqwest::StatusCode::PARTIAL_CONTENT {
                return Err(Error::Playlist("server cannot resume the download".into()));
            }
            while let Some(chunk) = response.chunk().await? {
                if writer.is_cancelled() {
                    return Err(Error::Stopped);
                }
                writer.push(&chunk);
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => return Ok(()),
            Err(e) if is_retryable(&e) && attempt + 1 < MAX_ATTEMPTS => {
                attempt += 1;
                warn!(error = %e, attempt, "stream download interrupted, resuming");
                tokio::time::sleep(backoff(attempt)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

pub(crate) async fn fetch_bytes(
    http: &reqwest::Client,
    url: &Url,
    what: &'static str,
) -> Result<Vec<u8>> {
    let mut attempt = 0;
    loop {
        let result: Result<Vec<u8>> = async {
            let response = http.get(url.clone()).send().await?;
            let status = response.status();
            if !status.is_success() {
                return Err(Error::Status {
                    what,
                    status: status.as_u16(),
                });
            }
            Ok(response.bytes().await?.to_vec())
        }
        .await;
        match result {
            Ok(bytes) => return Ok(bytes),
            Err(e) if is_retryable(&e) && attempt + 1 < MAX_ATTEMPTS => {
                attempt += 1;
                warn!(error = %e, what, attempt, "download failed, retrying");
                tokio::time::sleep(backoff(attempt)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

pub(crate) fn is_retryable(error: &Error) -> bool {
    match error {
        Error::Http(e) => !e.is_builder(),
        Error::Status { status, .. } => *status == 429 || *status >= 500,
        _ => false,
    }
}

pub(crate) fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(250 * 2u64.pow(attempt))
}

/// The CDN refuses an expired signed URL with one of these.
pub(crate) fn is_expired(error: &Error) -> bool {
    matches!(
        error,
        Error::Status {
            status: 401 | 403 | 410,
            ..
        }
    )
}
