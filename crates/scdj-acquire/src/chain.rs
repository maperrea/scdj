//! An ordered list of providers: the first one that works wins.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use scdj_soundcloud::{ScTrack, SoundCloudSource};
use tracing::{debug, warn};

use crate::provider::{AudioProvider, Availability, Error, FetchedAudio, Progress, Result};
use crate::soundcloud::SoundCloudDownloadProvider;
use crate::stream::SoundCloudStreamProvider;

/// Tries its providers in order and falls through to the next one when a provider is
/// unavailable for the track or the source refuses it (HTTP 401/403/404/410); other
/// failures (network trouble, disk errors, server errors, an expired SoundCloud session)
/// are returned at once, since a lossy copy shouldn't silently replace an original that
/// can be had later.
/// The last error is returned if all providers decline.
pub struct ProviderChain {
    providers: Vec<Arc<dyn AudioProvider>>,
}

impl ProviderChain {
    pub fn new(providers: Vec<Arc<dyn AudioProvider>>) -> Self {
        Self { providers }
    }

    /// The original file when the uploader allows downloads, else SoundCloud's own
    /// (lossy, non-DRM) stream.
    pub fn soundcloud(client: Arc<dyn SoundCloudSource>, http: reqwest::Client) -> Self {
        Self::new(vec![
            Arc::new(SoundCloudDownloadProvider::new(
                client.clone(),
                http.clone(),
            )),
            Arc::new(SoundCloudStreamProvider::new(client, http)),
        ])
    }
}

/// Whether the next provider may be tried after this error.
fn falls_through(error: &Error) -> bool {
    use scdj_soundcloud::Error as SoundCloud;
    match error {
        Error::Unavailable(_) | Error::Status(401 | 403 | 404 | 410) => true,
        Error::SoundCloud(SoundCloud::NotDownloadable { .. }) => true,
        Error::SoundCloud(SoundCloud::Status { status, .. }) => {
            matches!(status.as_u16(), 401 | 403 | 404 | 410)
        }
        _ => false,
    }
}

#[async_trait]
impl AudioProvider for ProviderChain {
    fn id(&self) -> &'static str {
        "chain"
    }

    fn availability(&self, track: &ScTrack) -> Availability {
        let mut reasons = Vec::new();
        for provider in &self.providers {
            match provider.availability(track) {
                Availability::Available => return Availability::Available,
                Availability::Unavailable(reason) => reasons.push(reason),
            }
        }
        Availability::Unavailable(if reasons.is_empty() {
            "no source of audio".into()
        } else {
            reasons.join("; ")
        })
    }

    async fn fetch(
        &self,
        track: &ScTrack,
        dest_dir: &Path,
        progress: Progress<'_>,
    ) -> Result<FetchedAudio> {
        let mut last_error = None;
        for provider in &self.providers {
            if let Availability::Unavailable(reason) = provider.availability(track) {
                debug!(provider = provider.id(), reason, "provider skipped");
                last_error.get_or_insert(Error::Unavailable(reason));
                continue;
            }
            match provider.fetch(track, dest_dir, progress).await {
                Ok(fetched) => return Ok(fetched),
                Err(e) if falls_through(&e) => {
                    warn!(provider = provider.id(), error = %e, "provider failed, trying the next");
                    last_error = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last_error.unwrap_or_else(|| Error::Unavailable("no source of audio".into())))
    }
}
