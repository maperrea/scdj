//! SoundCloud's own (non-DRM) streams, saved as local files.
//!
//! Used when the uploader didn't enable downloads. The result is lossy (AAC or MP3 at
//! SoundCloud's stream bitrate). Encrypted (DRM) streams are never touched: the source
//! never offers them ([`SoundCloudSource::stream`]), and HLS playlists or MP4s that declare
//! any encryption are refused as well.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use scdj_soundcloud::hls::{HlsError, MediaPlaylist};
use scdj_soundcloud::{
    Playability, ScTrack, SoundCloudSource, StreamCodec, StreamInfo, StreamProtocol,
};
use tracing::{debug, warn};
use url::Url;

use crate::file::{AudioFileFormat, file_stem, retry_after, sanitize_filename, save_bytes};
use crate::provider::{AudioProvider, Availability, Error, FetchedAudio, Progress, Result};
use crate::remux;

/// The [`AudioProvider::id`] of [`SoundCloudStreamProvider`].
pub const STREAM_PROVIDER: &str = "soundcloud-stream";

const MAX_ATTEMPTS: u32 = 4;
/// How long one track may wait out rate limits in total (all its requests together)
/// before the error goes to the caller, whose download queue pauses for as long as needed.
const RATE_LIMIT_BUDGET: Duration = Duration::from_secs(30);

/// Saves the best plain stream of a track: AAC (HLS or progressive, remuxed into a
/// normal `.m4a`) or MP3.
pub struct SoundCloudStreamProvider {
    client: Arc<dyn SoundCloudSource>,
    http: reqwest::Client,
    retry_base: Duration,
}

impl SoundCloudStreamProvider {
    pub fn new(client: Arc<dyn SoundCloudSource>, http: reqwest::Client) -> Self {
        Self {
            client,
            http,
            retry_base: Duration::from_millis(250),
        }
    }

    /// The delay before the first retry of a failed request (doubles each time).
    pub fn with_retry_delay(mut self, base: Duration) -> Self {
        self.retry_base = base;
        self
    }

    /// One GET with retries on transient failures. `progress` starts over from 0
    /// when a request is retried.
    /// `rate_wait_left` is what the track may still wait out rate limits for.
    async fn get(
        &self,
        url: &Url,
        progress: Progress<'_>,
        rate_wait_left: &mut Duration,
    ) -> Result<Vec<u8>> {
        let mut attempt = 0;
        loop {
            let result: Result<Vec<u8>> = async {
                let mut response = self.http.get(url.clone()).send().await?;
                let status = response.status();
                if status.as_u16() == 429 {
                    return Err(Error::RateLimited(retry_after(&response)));
                }
                if !status.is_success() {
                    return Err(Error::Status(status.as_u16()));
                }
                let total = response.content_length();
                let mut body = Vec::with_capacity(total.unwrap_or(0) as usize);
                while let Some(chunk) = response.chunk().await? {
                    body.extend_from_slice(&chunk);
                    progress(body.len() as u64, total);
                }
                Ok(body)
            }
            .await;
            match result {
                Err(e) if is_transient(&e) && attempt + 1 < MAX_ATTEMPTS => {
                    attempt += 1;
                    // The server's wish is a lower bound: `Retry-After: 0` still backs off.
                    let backoff = self.retry_base * 2u32.pow(attempt);
                    let delay = e.retry_after().map_or(backoff, |after| after.max(backoff));
                    if matches!(e, Error::RateLimited(_)) {
                        if delay > *rate_wait_left {
                            return Err(e);
                        }
                        *rate_wait_left -= delay;
                    }
                    warn!(error = %e, attempt, "stream download failed, retrying");
                    tokio::time::sleep(delay).await;
                }
                other => return other,
            }
        }
    }

    /// Downloads all parts of an HLS stream into one buffer. When the signed URLs expire
    /// (HTTP 403), the stream is resolved once more and the download continues with the
    /// new URLs, provided they serve the same stream, so the parts still fit together.
    async fn hls_bytes(
        &self,
        track: &ScTrack,
        info: &StreamInfo,
        progress: Progress<'_>,
        rate_wait_left: &mut Duration,
    ) -> Result<Vec<u8>> {
        let playlist = self.playlist(&info.url, rate_wait_left).await?;
        // Duration times the stream's bitrate: close to the final size, so the buffer
        // isn't grown by repeated doubling.
        let kbps = f64::from(info.bitrate.unwrap_or(160));
        let estimate = (playlist.duration() * kbps * 125.0).min(1.0e9) as usize;
        let mut out = Vec::with_capacity(estimate);
        let mut urls = playlist.urls();
        let mut refreshed = false;
        let mut i = 0;
        while i < urls.len() {
            let so_far = out.len() as u64;
            let part_progress = |n: u64, _: Option<u64>| progress(so_far + n, None);
            match self.get(&urls[i], &part_progress, rate_wait_left).await {
                Ok(bytes) => {
                    out.extend_from_slice(&bytes);
                    i += 1;
                }
                Err(Error::Status(403)) if !refreshed => {
                    refreshed = true;
                    debug!("stream URLs expired, resolving the stream again");
                    let changed = || Error::Format("the stream changed meanwhile".into());
                    let fresh = self.client.stream(track).await?;
                    if !info.same_stream(&fresh) {
                        return Err(changed());
                    }
                    let renewed = self.playlist(&fresh.url, rate_wait_left).await?;
                    if !playlist.same_parts(&renewed) {
                        return Err(changed());
                    }
                    urls = renewed.urls();
                }
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    async fn playlist(&self, url: &str, rate_wait_left: &mut Duration) -> Result<MediaPlaylist> {
        let url = parse_url(url)?;
        let text = self.get(&url, &|_, _| {}, rate_wait_left).await?;
        MediaPlaylist::parse(&url, &text).map_err(|e| match e {
            HlsError::Encrypted => Error::Unavailable(e.to_string()),
            HlsError::Invalid(_) => Error::Format(e.to_string()),
        })
    }
}

fn parse_url(url: &str) -> Result<Url> {
    Url::parse(url).map_err(|e| Error::Format(format!("invalid stream URL: {e}")))
}

#[async_trait]
impl AudioProvider for SoundCloudStreamProvider {
    fn id(&self) -> &'static str {
        STREAM_PROVIDER
    }

    fn availability(&self, track: &ScTrack) -> Availability {
        match track.playability {
            Playability::Drm => {
                Availability::Unavailable("only DRM-protected streams are offered".into())
            }
            Playability::Blocked => Availability::Unavailable("the track isn't playable".into()),
            Playability::Preview => {
                Availability::Unavailable("only a 30-second preview is offered".into())
            }
            Playability::Full | Playability::Unknown => Availability::Available,
        }
    }

    async fn fetch(
        &self,
        track: &ScTrack,
        dest_dir: &Path,
        progress: Progress<'_>,
    ) -> Result<FetchedAudio> {
        if let Availability::Unavailable(reason) = self.availability(track) {
            return Err(Error::Unavailable(reason));
        }
        let info = self.client.stream(track).await?;
        if info.snipped {
            return Err(Error::Unavailable(
                "only a 30-second preview is offered".into(),
            ));
        }
        let mut rate_wait_left = RATE_LIMIT_BUDGET;
        let bytes = match info.protocol {
            StreamProtocol::Hls => {
                self.hls_bytes(track, &info, progress, &mut rate_wait_left)
                    .await?
            }
            StreamProtocol::Progressive => {
                self.get(&parse_url(&info.url)?, progress, &mut rate_wait_left)
                    .await?
            }
        };
        let fetched = save_blocking(
            STREAM_PROVIDER,
            dest_dir,
            file_stem(track),
            info.codec,
            bytes,
        )
        .await?;
        Ok(FetchedAudio {
            lossless: Some(false),
            bitrate_kbps: info.bitrate,
            codec: Some(match info.codec {
                StreamCodec::Aac => "AAC",
                StreamCodec::Mp3 => "MP3",
            }),
            ..fetched
        })
    }
}

/// What to save for downloaded stream data. AAC is checked, and remuxed if fragmented.
fn convert(codec: StreamCodec, bytes: Vec<u8>) -> Result<(Vec<u8>, AudioFileFormat)> {
    if codec == StreamCodec::Mp3 {
        Ok((bytes, AudioFileFormat::Mp3))
    } else if remux::is_fragmented(&bytes) {
        Ok((remux::remux_fragmented(&bytes)?, AudioFileFormat::M4a))
    } else if remux::is_plain_mp4(&bytes) {
        remux::reject_encrypted(&bytes)?;
        Ok((bytes, AudioFileFormat::M4a))
    } else if is_adts(&bytes) {
        Ok((bytes, AudioFileFormat::Aac))
    } else {
        Err(Error::Format(
            "the AAC stream is neither MP4 nor ADTS".into(),
        ))
    }
}

/// Raw ADTS AAC starts with a 12-bit sync word (layer bits 00).
fn is_adts(data: &[u8]) -> bool {
    data.len() > 7 && data[0] == 0xFF && data[1] & 0xF6 == 0xF0
}

/// A saved file on its way to the caller: removed again if the caller is gone before it
/// takes it (a cancelled download), so no file is left that nothing links to.
struct Placed(Option<Result<FetchedAudio>>);

impl Placed {
    fn take(mut self) -> Result<FetchedAudio> {
        self.0.take().expect("taken once")
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        if let Some(Ok(fetched)) = &self.0 {
            let _ = std::fs::remove_file(&fetched.path);
        }
    }
}

/// Converts the downloaded bytes, hashes them and writes the file, all off the async
/// runtime. If the caller drops the wait meanwhile (a cancel), the file is removed again.
pub(crate) async fn save_blocking(
    provider: &'static str,
    dest_dir: &Path,
    stem: String,
    codec: StreamCodec,
    bytes: Vec<u8>,
) -> Result<FetchedAudio> {
    let dest_dir = dest_dir.to_path_buf();
    let (done, received) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let save = || {
            let (data, format) = convert(codec, bytes)?;
            let hash = blake3::hash(&data).to_hex().to_string();
            let ext = format.extension().expect("a known format");
            let name = sanitize_filename(&format!("{stem}.{ext}"));
            let path = save_bytes(&dest_dir, &name, &data)?;
            Ok(FetchedAudio::new(
                provider,
                path,
                data.len() as u64,
                hash,
                format,
            ))
        };
        // Nobody waiting any more: the message is dropped, and with it the file.
        let _ = done.send(Placed(Some(save())));
    });
    received
        .await
        .map_err(|e| Error::Io(std::io::Error::other(e)))?
        .take()
}

fn is_transient(error: &Error) -> bool {
    match error {
        Error::Http(_) => true,
        Error::Status(status) => *status >= 500,
        // A long wait is left to the caller's download queue.
        Error::RateLimited(after) => after.is_none_or(|d| d <= Duration::from_secs(30)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fetched(path: std::path::PathBuf) -> FetchedAudio {
        FetchedAudio::new("", path, 1, String::new(), AudioFileFormat::M4a)
    }

    #[test]
    fn a_placed_file_nobody_took_is_removed_and_a_taken_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (gone, kept) = (dir.path().join("a.m4a"), dir.path().join("b.m4a"));
        std::fs::write(&gone, b"x").unwrap();
        std::fs::write(&kept, b"x").unwrap();
        drop(Placed(Some(Ok(fetched(gone.clone())))));
        let taken = Placed(Some(Ok(fetched(kept.clone())))).take();
        assert!(taken.is_ok());
        assert!(!gone.exists());
        assert!(kept.exists());
    }
}
