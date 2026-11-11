//! The original file an uploader made available for download on SoundCloud.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use scdj_soundcloud::{OriginalDownload, ScTrack, SoundCloudSource};

use crate::file::download_to_dir;
use crate::provider::{AudioProvider, Availability, FetchedAudio, Progress, Result};

/// Downloads the uploader's original file via `/tracks/{id}/download` (needs a
/// logged-in session). Only for tracks with downloads enabled.
pub struct SoundCloudDownloadProvider {
    client: Arc<dyn SoundCloudSource>,
    http: reqwest::Client,
}

impl SoundCloudDownloadProvider {
    pub fn new(client: Arc<dyn SoundCloudSource>, http: reqwest::Client) -> Self {
        Self { client, http }
    }
}

#[async_trait]
impl AudioProvider for SoundCloudDownloadProvider {
    fn id(&self) -> &'static str {
        "soundcloud-download"
    }

    fn availability(&self, track: &ScTrack) -> Availability {
        if track.download == OriginalDownload::NotEnabled {
            Availability::Unavailable("the uploader hasn't enabled downloads".into())
        } else if track.download == OriginalDownload::LimitReached {
            Availability::Unavailable("the uploader's download limit is used up".into())
        } else if !self.client.is_signed_in() {
            Availability::Unavailable(
                "downloading originals needs your SoundCloud account; log in first".into(),
            )
        } else {
            Availability::Available
        }
    }

    async fn fetch(
        &self,
        track: &ScTrack,
        dest_dir: &Path,
        progress: Progress<'_>,
    ) -> Result<FetchedAudio> {
        let url = self.client.download_url(track).await?;
        let fallback = format!("{} - {}", track.artist, track.title);
        let fetched = download_to_dir(&self.http, &url, dest_dir, &fallback, progress).await?;
        Ok(FetchedAudio {
            provider: self.id(),
            ..fetched
        })
    }
}
