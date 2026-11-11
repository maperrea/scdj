use std::path::{Path, PathBuf};

use async_trait::async_trait;
use scdj_soundcloud::ScTrack;
use serde::Serialize;

use crate::file::AudioFileFormat;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    SoundCloud(#[from] scdj_soundcloud::Error),

    #[error("download failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("the download server returned HTTP {0}")]
    Status(u16),

    #[error("could not write the file: {0}")]
    Io(#[from] std::io::Error),

    #[error("not available: {0}")]
    Unavailable(String),

    #[error("unusable audio data: {0}")]
    Format(String),
}

/// Whether a provider can deliver audio for a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    /// With a human-readable reason.
    Unavailable(String),
}

/// A downloaded audio file.
#[derive(Debug, Clone, Serialize)]
pub struct FetchedAudio {
    pub path: PathBuf,
    pub size: u64,
    /// BLAKE3 hash of the file contents, hex-encoded (keys analysis results, PLAN.md §3).
    pub content_hash: String,
    pub format: AudioFileFormat,
    /// File name as offered by the source, before sanitizing.
    pub original_name: Option<String>,
    /// [`AudioProvider::id`] of the provider that delivered the file.
    pub provider: &'static str,
    /// `Some(false)` for lossy files, `Some(true)` for lossless ones, `None` if unknown.
    pub lossless: Option<bool>,
    /// Bitrate of a lossy stream in kbps, if known (streams only).
    pub bitrate_kbps: Option<u32>,
    /// Audio codec, if known (`"AAC"`, `"MP3"`; streams only).
    pub codec: Option<&'static str>,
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
