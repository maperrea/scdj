use std::path::{Path, PathBuf};

use async_trait::async_trait;
use scdj_soundcloud::ScTrack;

use crate::file::AudioFileFormat;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    SoundCloud(#[from] scdj_soundcloud::Error),

    #[error("download failed: {0}")]
    Http(reqwest::Error),

    #[error("the download server returned HTTP {0}")]
    Status(u16),

    #[error("SoundCloud is rate limiting requests (too many requests)")]
    RateLimited(Option<std::time::Duration>),

    #[error("could not write the file: {0}")]
    Io(#[from] std::io::Error),

    #[error("not available: {0}")]
    Unavailable(String),

    #[error("unusable audio data: {0}")]
    Format(String),
}

impl From<reqwest::Error> for Error {
    /// Without the URL: it is a signed CDN URL that anyone could use.
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.without_url())
    }
}

impl Error {
    /// SoundCloud (or its file server) is refusing requests for now: HTTP 429 or its bot
    /// protection.
    pub fn is_rate_limited(&self) -> bool {
        match self {
            Self::RateLimited(_) | Self::Status(429) => true,
            Self::SoundCloud(scdj_soundcloud::Error::Status { status, .. }) => {
                status.as_u16() == 429
            }
            Self::SoundCloud(scdj_soundcloud::Error::BotProtection { .. }) => true,
            _ => false,
        }
    }

    /// How long the server asked to wait (`Retry-After`), if it did.
    pub fn retry_after(&self) -> Option<std::time::Duration> {
        match self {
            Self::RateLimited(after) => *after,
            _ => None,
        }
    }
}

/// Whether a provider can deliver audio for a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    /// With a human-readable reason.
    Unavailable(String),
}

/// A downloaded audio file.
#[derive(Debug, Clone)]
pub struct FetchedAudio {
    pub path: PathBuf,
    pub size: u64,
    /// BLAKE3 hash of the file contents, hex-encoded (keys analysis results, PLAN.md §3).
    pub content_hash: String,
    pub format: AudioFileFormat,
    /// [`AudioProvider::id`] of the provider that delivered the file.
    pub provider: &'static str,
    /// `Some(false)` for lossy files, `Some(true)` for lossless ones, `None` if unknown.
    pub lossless: Option<bool>,
    /// Bitrate of a lossy stream in kbps, if known (streams only).
    pub bitrate_kbps: Option<u32>,
    /// Audio codec, if known (`"AAC"`, `"MP3"`; streams only).
    pub codec: Option<&'static str>,
}

impl FetchedAudio {
    /// With the quality as far as the format alone tells it.
    pub(crate) fn new(
        provider: &'static str,
        path: PathBuf,
        size: u64,
        content_hash: String,
        format: AudioFileFormat,
    ) -> Self {
        Self {
            path,
            size,
            content_hash,
            format,
            provider,
            lossless: format.is_lossless(),
            bitrate_kbps: None,
            codec: None,
        }
    }
}

/// Download progress: bytes so far and, if known, the total.
pub type Progress<'a> = &'a (dyn Fn(u64, Option<u64>) + Send + Sync);

/// A source of audio files for SoundCloud tracks (PLAN.md §0).
#[async_trait]
pub trait AudioProvider: Send + Sync {
    /// Stable identifier, e.g. `soundcloud-download`.
    fn id(&self) -> &'static str;

    /// Whether this provider can deliver the track, judged from the data already
    /// known (no network requests).
    fn availability(&self, track: &ScTrack) -> Availability;

    /// Downloads the track's audio into `dest_dir` and returns the new file.
    /// Existing files are never overwritten.
    async fn fetch(
        &self,
        track: &ScTrack,
        dest_dir: &Path,
        progress: Progress<'_>,
    ) -> Result<FetchedAudio>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn request_errors_do_not_show_the_signed_url() {
        let error = reqwest::get("http://127.0.0.1:1/f.wav?Signature=SECRET")
            .await
            .unwrap_err();
        assert!(!Error::from(error).to_string().contains("SECRET"));
    }

    #[test]
    fn detects_rate_limits() {
        assert!(Error::Status(429).is_rate_limited());
        let after = std::time::Duration::from_secs(90);
        assert!(Error::RateLimited(Some(after)).is_rate_limited());
        assert_eq!(Error::RateLimited(Some(after)).retry_after(), Some(after));
        assert_eq!(Error::RateLimited(None).retry_after(), None);
        let bot = scdj_soundcloud::Error::BotProtection {
            url: "https://x".into(),
        };
        assert!(Error::SoundCloud(bot).is_rate_limited());
        assert!(!Error::Status(503).is_rate_limited());
        let sc = scdj_soundcloud::Error::Status {
            url: "https://x".into(),
            status: reqwest::StatusCode::TOO_MANY_REQUESTS,
        };
        assert!(Error::SoundCloud(sc).is_rate_limited());
        assert!(!Error::Unavailable("x".into()).is_rate_limited());
    }
}
