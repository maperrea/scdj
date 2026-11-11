//! SoundCloud's own (non-DRM) streams, saved as local files.
//!
//! Used when the uploader didn't enable downloads. The result is lossy (AAC or MP3 at
//! SoundCloud's stream bitrate). Encrypted (DRM) streams are never touched: the source
//! never offers them ([`SoundCloudSource::stream`]), and an HLS playlist that declares
//! any encryption is refused here as well.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use m3u8_rs::{KeyMethod, Playlist};
use scdj_soundcloud::{
    Playability, ScTrack, SoundCloudSource, StreamCodec, StreamInfo, StreamProtocol,
};
use tracing::{debug, warn};
use url::Url;

use crate::file::{AudioFileFormat, download_named, sanitize_filename, save_bytes};
use crate::provider::{AudioProvider, Availability, Error, FetchedAudio, Progress, Result};
use crate::remux;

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

    /// One GET with retries on transient failures. `progress` gets the bytes received so
    /// far in the current attempt (it starts over from 0 when a request is retried).
    /// `rate_wait_left` is what the track may still wait out rate limits for.
    async fn get(
        &self,
        url: &Url,
        progress: &(dyn Fn(u64) + Send + Sync),
        rate_wait_left: &mut Duration,
    ) -> Result<Vec<u8>> {
        let mut attempt = 0;
        loop {
            let result: Result<Vec<u8>> = async {
                let mut response = self.http.get(url.clone()).send().await?;
                let status = response.status();
                if status.as_u16() == 429 {
                    return Err(Error::RateLimited(crate::file::retry_after(&response)));
                }
                if !status.is_success() {
                    return Err(Error::Status(status.as_u16()));
                }
                let mut body = Vec::with_capacity(response.content_length().unwrap_or(0) as usize);
                while let Some(chunk) = response.chunk().await? {
                    body.extend_from_slice(&chunk);
                    progress(body.len() as u64);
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

    /// Downloads the init segment (if any) and all segments of an HLS stream into one
    /// buffer. When the signed URLs expire (HTTP 403), the stream is resolved once more
    /// and the download continues with the new URLs, provided the new stream is the
    /// same kind (codec, protocol, preset) so the parts still fit together.
    async fn hls_bytes(
        &self,
        track: &ScTrack,
        info: &StreamInfo,
        progress: Progress<'_>,
    ) -> Result<(Vec<u8>, bool)> {
        let mut rate_wait_left = RATE_LIMIT_BUDGET;
        let mut plan = self.hls_plan(&info.url, &mut rate_wait_left).await?;
        let has_init = plan.init.is_some();
        // Duration times the stream's bitrate: close to the final size, so the buffer
        // isn't grown by repeated doubling.
        let kbps = f64::from(info.bitrate.unwrap_or(160));
        let estimate = (plan.seconds * kbps * 125.0).min(1.0e9) as usize;
        let mut out = Vec::with_capacity(estimate);
        let mut refreshed = false;
        let mut urls: Vec<Url> = plan.init.iter().cloned().collect();
        urls.extend(plan.segments.iter().cloned());
        let mut i = 0;
        while i < urls.len() {
            let bytes_so_far = out.len() as u64;
            let got = self
                .get(
                    &urls[i],
                    &|n| progress(bytes_so_far + n, None),
                    &mut rate_wait_left,
                )
                .await;
            match got {
                Ok(bytes) => {
                    out.extend_from_slice(&bytes);
                    progress(out.len() as u64, None);
                    i += 1;
                }
                Err(Error::Status(403)) if !refreshed => {
                    refreshed = true;
                    debug!("stream URLs expired, resolving the stream again");
                    let fresh = self.client.stream(track).await?;
                    if fresh.codec != info.codec
                        || fresh.protocol != info.protocol
                        || fresh.preset != info.preset
                        || fresh.snipped
                    {
                        return Err(Error::Format(
                            "the stream changed while it was downloaded".into(),
                        ));
                    }
                    plan = self.hls_plan(&fresh.url, &mut rate_wait_left).await?;
                    let mut fresh_urls: Vec<Url> = plan.init.iter().cloned().collect();
                    fresh_urls.extend(plan.segments.iter().cloned());
                    if fresh_urls.len() != urls.len() || plan.init.is_some() != has_init {
                        return Err(Error::Format(
                            "the stream changed while it was downloaded".into(),
                        ));
                    }
                    urls = fresh_urls;
                }
                Err(e) => return Err(e),
            }
        }
        Ok((out, has_init))
    }

    async fn hls_plan(&self, playlist_url: &str, rate_wait_left: &mut Duration) -> Result<HlsPlan> {
        let base = Url::parse(playlist_url)
            .map_err(|e| Error::Format(format!("invalid stream URL: {e}")))?;
        let text = self.get(&base, &|_| {}, rate_wait_left).await?;
        parse_hls(&base, &text)
    }
}

#[async_trait]
impl AudioProvider for SoundCloudStreamProvider {
    fn id(&self) -> &'static str {
        "soundcloud-stream"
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
        let stem = file_stem(track);
        let (codec, mp3_format) = match info.codec {
            StreamCodec::Aac => ("AAC", None),
            StreamCodec::Mp3 => ("MP3", Some(AudioFileFormat::Mp3)),
        };

        let fetched = match (info.codec, info.protocol) {
            (StreamCodec::Mp3, StreamProtocol::Progressive) => {
                let format = mp3_format.expect("MP3");
                let file_name = named(&stem, format);
                download_named(&self.http, &info.url, dest_dir, progress, |_, _| {
                    (file_name, format)
                })
                .await?
            }
            (_, StreamProtocol::Hls) => {
                let (bytes, has_init) = self.hls_bytes(track, &info, progress).await?;
                let codec = info.codec;
                save_blocking(dest_dir, stem, move || match codec {
                    StreamCodec::Aac if has_init => {
                        Ok((remux::remux_fragmented(&bytes)?, AudioFileFormat::M4a))
                    }
                    StreamCodec::Aac => {
                        Err(Error::Format("AAC stream without an init segment".into()))
                    }
                    StreamCodec::Mp3 => Ok((bytes, AudioFileFormat::Mp3)),
                })
                .await?
            }
            (StreamCodec::Aac, StreamProtocol::Progressive) => {
                let url = Url::parse(&info.url)
                    .map_err(|e| Error::Format(format!("invalid stream URL: {e}")))?;
                let mut rate_wait_left = RATE_LIMIT_BUDGET;
                let bytes = self
                    .get(&url, &|n| progress(n, None), &mut rate_wait_left)
                    .await?;
                debug!(bytes = bytes.len(), "progressive AAC downloaded");
                save_blocking(dest_dir, stem, move || {
                    if remux::is_fragmented(&bytes) {
                        Ok((remux::remux_fragmented(&bytes)?, AudioFileFormat::M4a))
                    } else if remux::is_plain_mp4(&bytes) {
                        Ok((bytes, AudioFileFormat::M4a))
                    } else if is_adts(&bytes) {
                        Ok((bytes, AudioFileFormat::Aac))
                    } else {
                        Err(Error::Format(
                            "the AAC stream is neither MP4 nor ADTS".into(),
                        ))
                    }
                })
                .await?
            }
        };
        Ok(FetchedAudio {
            provider: self.id(),
            lossless: Some(false),
            bitrate_kbps: info.bitrate,
            codec: Some(codec),
            ..fetched
        })
    }
}

/// `Artist - Title`, or whichever of the two exists, or `soundcloud-<id>`: never empty.
fn file_stem(track: &ScTrack) -> String {
    let parts: Vec<&str> = [track.artist.trim(), track.title.trim()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        format!("soundcloud-{}", track.id)
    } else {
        parts.join(" - ")
    }
}

fn named(stem: &str, format: AudioFileFormat) -> String {
    let ext = format.extension().expect("known format");
    sanitize_filename(&format!("{stem}.{ext}"))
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

/// Converts the downloaded bytes (remux, check), hashes them and writes the file, all
/// off the async runtime. If the caller drops the wait meanwhile (a cancel), the file is
/// removed again.
async fn save_blocking(
    dest_dir: &Path,
    stem: String,
    convert: impl FnOnce() -> Result<(Vec<u8>, AudioFileFormat)> + Send + 'static,
) -> Result<FetchedAudio> {
    let dest_dir = dest_dir.to_path_buf();
    let (done, received) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let saved = (|| {
            let (data, format) = convert()?;
            let content_hash = blake3::hash(&data).to_hex().to_string();
            let path = save_bytes(&dest_dir, &named(&stem, format), &data)?;
            Ok(FetchedAudio {
                path,
                size: data.len() as u64,
                content_hash,
                format,
                original_name: None,
                provider: "",
                lossless: format.is_lossless(),
                bitrate_kbps: None,
                codec: None,
            })
        })();
        // Nobody waiting any more: the message is dropped, and with it the file.
        let _ = done.send(Placed(Some(saved)));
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

struct HlsPlan {
    init: Option<Url>,
    segments: Vec<Url>,
    /// Total playing time in seconds.
    seconds: f64,
}

fn drm() -> Error {
    Error::Unavailable("the stream is encrypted (DRM-protected)".into())
}

/// Whether a `#EXT-X-KEY` / `#EXT-X-SESSION-KEY` line declares anything but
/// `METHOD=NONE`. A line that can't be understood counts as encrypted.
fn key_line_encrypts(line: &str) -> bool {
    let Some((_, attrs)) = line.split_once(':') else {
        return true;
    };
    // Attribute list: commas separate, except inside quotes.
    let mut method = None;
    let mut start = 0;
    let mut quoted = false;
    let bytes = attrs.as_bytes();
    for i in 0..=bytes.len() {
        if i < bytes.len() && bytes[i] == b'"' {
            quoted = !quoted;
        }
        if i == bytes.len() || (bytes[i] == b',' && !quoted) {
            if let Some(value) = attrs[start..i].trim().strip_prefix("METHOD=") {
                method = Some(value);
            }
            start = i + 1;
        }
    }
    method != Some("NONE")
}

/// An unparsed tag that mentions a key counts as encrypting, unless it is a plain
/// `METHOD=NONE` (the parser leaves those unparsed too).
fn unknown_key_encrypts(tag: &m3u8_rs::ExtTag) -> bool {
    tag.tag.to_ascii_uppercase().contains("KEY")
        && key_line_encrypts(&format!(
            "#EXT-{}:{}",
            tag.tag,
            tag.rest.as_deref().unwrap_or("")
        ))
}

/// Parses a media playlist; relative URIs resolve against `base`. Fails closed on
/// encryption: any key declaration other than `METHOD=NONE`, also one the parser doesn't
/// understand, refuses the playlist. Byte-range playlists are not supported.
fn parse_hls(base: &Url, text: &[u8]) -> Result<HlsPlan> {
    // The parser drops key tags it can't read, so the raw lines are checked as well.
    for line in String::from_utf8_lossy(text).lines() {
        let line = line.trim();
        if (line.starts_with("#EXT-X-KEY") || line.starts_with("#EXT-X-SESSION-KEY"))
            && key_line_encrypts(line)
        {
            return Err(drm());
        }
        if line.starts_with("#EXT-X-BYTERANGE") {
            return Err(Error::Format(
                "byte-range playlists are not supported".into(),
            ));
        }
    }
    let playlist = match m3u8_rs::parse_playlist_res(text) {
        Ok(Playlist::MediaPlaylist(playlist)) => playlist,
        Ok(Playlist::MasterPlaylist(_)) => {
            return Err(Error::Format("got a master playlist".into()));
        }
        Err(e) => return Err(Error::Format(format!("cannot parse the playlist: {e}"))),
    };
    let resolve = |uri: &str| {
        base.join(uri)
            .map_err(|e| Error::Format(format!("invalid segment URI: {e}")))
    };
    let mut init = None;
    let mut segments = Vec::new();
    let mut seconds = 0.0;
    if playlist.unknown_tags.iter().any(unknown_key_encrypts) {
        return Err(drm());
    }
    for segment in &playlist.segments {
        if let Some(key) = &segment.key
            && key.method != KeyMethod::None
        {
            return Err(drm());
        }
        if segment.unknown_tags.iter().any(unknown_key_encrypts) {
            return Err(drm());
        }
        if segment.byte_range.is_some() {
            return Err(Error::Format(
                "byte-range playlists are not supported".into(),
            ));
        }
        seconds += f64::from(segment.duration);
        if let Some(map) = &segment.map {
            if map.byte_range.is_some() {
                return Err(Error::Format(
                    "byte-range playlists are not supported".into(),
                ));
            }
            if init.is_some() {
                return Err(Error::Format("several init segments".into()));
            }
            init = Some(resolve(&map.uri)?);
        }
        segments.push(resolve(&segment.uri)?);
    }
    if segments.is_empty() {
        return Err(Error::Format("the playlist has no segments".into()));
    }
    Ok(HlsPlan {
        init,
        segments,
        seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fetched(path: std::path::PathBuf) -> FetchedAudio {
        FetchedAudio {
            path,
            size: 1,
            content_hash: String::new(),
            format: AudioFileFormat::M4a,
            original_name: None,
            provider: "",
            lossless: None,
            bitrate_kbps: None,
            codec: None,
        }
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
