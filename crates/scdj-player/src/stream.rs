//! The network side of a played stream: its URL (with the renewal), the downloaded HLS
//! parts, and the progressive download. All of it survives a seek.

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use scdj_soundcloud::hls::MediaPlaylist;
use scdj_soundcloud::{StreamInfo, StreamProtocol};
use tokio::runtime::Handle;
use tokio::sync::OnceCell;
use tokio::task::JoinHandle;
use tracing::{debug, warn};
use url::Url;

use crate::buffer::Buffer;
use crate::download::{check_status, fetch_bytes, fetch_playlist, is_expired, retrying};
use crate::engine::Status;
use crate::error::{Error, Result};
use crate::lock;

/// A signed URL this close to its expiry is renewed before it is used.
const EXPIRY_MARGIN: Duration = Duration::from_secs(10);
/// Kbps assumed for streams that don't say.
const DEFAULT_BITRATE: u32 = 128;
/// A progressive download starts at least this many bytes before the end: the demuxer
/// needs at least two whole MP3 frames (up to about 1 kB each) to recognize the format.
const MIN_TAIL: u64 = 4096;

/// What to play.
pub struct StreamSource {
    pub info: StreamInfo,
    /// The track's length, if known (from its metadata): preferred over the estimate from
    /// the size and bitrate of a progressive stream.
    pub duration: Option<Duration>,
    /// Gets a new URL when the current one expired.
    pub refresh: Option<StreamRefresher>,
}

type RefreshFuture = Pin<Box<dyn Future<Output = Result<StreamInfo, String>> + Send>>;

/// Resolves the stream of the same track again. The error is shown to the user, so it
/// must not contain URLs with tokens.
pub struct StreamRefresher(Box<dyn Fn() -> RefreshFuture + Send + Sync>);

impl StreamRefresher {
    pub fn new<F, Fut>(refresh: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<StreamInfo, String>> + Send + 'static,
    {
        Self(Box::new(move || Box::pin(refresh())))
    }
}

struct UrlState {
    url: Url,
    expires_at: Option<SystemTime>,
    /// Incremented by every renewal, so concurrent requests renew only once.
    generation: u64,
}

struct Hls {
    playlist: MediaPlaylist,
    /// Where the parts (the init segment, if any, then the segments) are now.
    urls: Mutex<Vec<Url>>,
    /// The downloaded parts, kept for the whole track so seeking back needs no download.
    /// Concurrent callers wait for the one fetching, and one whose fetch is cancelled
    /// lets another take over.
    parts: Vec<OnceCell<Vec<u8>>>,
}

impl Hls {
    fn new(playlist: MediaPlaylist) -> Self {
        let urls = playlist.urls();
        Self {
            parts: urls.iter().map(|_| OnceCell::new()).collect(),
            urls: Mutex::new(urls),
            playlist,
        }
    }

    /// The number of parts before the first media segment.
    fn init_parts(&self) -> usize {
        usize::from(self.playlist.init.is_some())
    }
}

/// A download filling a buffer; dropping it ends the download.
pub(crate) struct Download {
    buffer: Buffer,
    task: JoinHandle<()>,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.task.abort();
        self.buffer.cancel();
    }
}

/// Completes or fails the buffer of a download that ended. Its error is only reported
/// while the download is still wanted (the error of an aborted one must not show up in
/// the run that replaced it).
fn finish_download(status: &Status, result: Result<()>, buffer: &Buffer) {
    match result {
        Ok(()) => buffer.finish(),
        Err(e) => {
            status.set_error_unless(&e, || buffer.is_cancelled());
            buffer.fail(e.to_string());
        }
    }
}

/// The bytes a run decodes.
pub(crate) struct Feed {
    pub buffer: Buffer,
    pub offset: usize,
    /// The download that belongs to the run alone (HLS).
    pub download: Option<Download>,
}

pub(crate) struct Stream {
    http: reqwest::Client,
    /// The stream as first resolved (its current URL is in `url`).
    info: StreamInfo,
    refresher: Option<StreamRefresher>,
    known_duration: Option<Duration>,
    status: Arc<Status>,
    url: Mutex<UrlState>,
    renew_lock: tokio::sync::Mutex<()>,
    hls: OnceCell<Hls>,
    prefetch: Mutex<Option<JoinHandle<()>>>,
    /// The progressive download and the byte offset it started at; the runs share it.
    progressive: Mutex<Option<(u64, Download)>>,
    /// Size of the progressive file; 0 = unknown.
    total_bytes: AtomicU64,
}

fn parse_url(url: &str) -> Result<Url> {
    Url::parse(url).map_err(|_| Error::Unsupported("invalid stream URL".into()))
}

impl Stream {
    pub fn new(http: reqwest::Client, source: StreamSource, status: Arc<Status>) -> Result<Self> {
        let known_duration = source.duration.filter(|d| !d.is_zero());
        if let Some(duration) = known_duration {
            status.set_duration(duration);
        }
        Ok(Self {
            http,
            url: Mutex::new(UrlState {
                url: parse_url(&source.info.url)?,
                expires_at: source.info.expiry(),
                generation: 0,
            }),
            info: source.info,
            refresher: source.refresh,
            known_duration,
            status,
            renew_lock: tokio::sync::Mutex::new(()),
            hls: OnceCell::new(),
            prefetch: Mutex::new(None),
            progressive: Mutex::new(None),
            total_bytes: AtomicU64::new(0),
        })
    }

    /// Ends the downloads that outlive a run.
    pub fn shutdown(&self) {
        self.stop_prefetch();
        lock(&self.progressive).take();
    }

    fn stop_prefetch(&self) {
        if let Some(task) = lock(&self.prefetch).take() {
            task.abort();
        }
    }

    /// The data from `target` on. `skip` gets how many microseconds of it lie before the
    /// target, before any data arrives. Does no network I/O on the calling thread.
    pub fn start(
        self: &Arc<Self>,
        runtime: &Handle,
        target: Duration,
        skip: &Arc<AtomicU64>,
    ) -> Feed {
        // A seek goes elsewhere: the prefetch of the start would only compete for the
        // network (what it cached stays).
        if !target.is_zero() {
            self.stop_prefetch();
        }
        match self.info.protocol {
            StreamProtocol::Hls => {
                let buffer = Buffer::default();
                let (stream, skip) = (self.clone(), skip.clone());
                let download = self.download(runtime, &buffer, {
                    let buffer = buffer.clone();
                    async move { stream.download_hls(&buffer, target, &skip).await }
                });
                Feed {
                    buffer,
                    offset: 0,
                    download: Some(download),
                }
            }
            StreamProtocol::Progressive => self.start_progressive(runtime, target),
        }
    }

    fn download(
        &self,
        runtime: &Handle,
        buffer: &Buffer,
        download: impl Future<Output = Result<()>> + Send + 'static,
    ) -> Download {
        let (status, target) = (self.status.clone(), buffer.clone());
        Download {
            buffer: buffer.clone(),
            task: runtime.spawn(async move {
                finish_download(&status, download.await, &target);
            }),
        }
    }

    // ---- Stream URL ----

    fn current_url(&self) -> Url {
        lock(&self.url).url.clone()
    }

    /// Runs `op` (which reads the current URL itself). Renews an expired URL first, and
    /// once more if the server refuses the request as expired; if the retry fails too,
    /// its error is returned.
    async fn refreshing<T, Fut>(&self, mut op: impl FnMut() -> Fut) -> Result<T>
    where
        Fut: Future<Output = Result<T>>,
    {
        let Some(refresher) = &self.refresher else {
            return op().await;
        };
        let (expired, generation) = {
            let state = lock(&self.url);
            let expired = state
                .expires_at
                .is_some_and(|t| t <= SystemTime::now() + EXPIRY_MARGIN);
            (expired, state.generation)
        };
        if expired {
            self.renew(refresher, generation).await?;
        }
        // The generation is read before the URL, so a renewal in between is noticed.
        let generation = lock(&self.url).generation;
        match op().await {
            Err(e) if is_expired(&e) => {
                warn!(error = %e, "the stream URL expired, renewing it");
                self.renew(refresher, generation).await?;
                op().await
            }
            other => other,
        }
    }

    /// Asks for a new URL, unless somebody renewed it since `seen` (only one renewal is
    /// in flight per track). For HLS the new playlist replaces the segment URLs.
    async fn renew(&self, refresher: &StreamRefresher, seen: u64) -> Result<()> {
        let _guard = self.renew_lock.lock().await;
        if lock(&self.url).generation != seen {
            return Ok(());
        }
        let changed = || Error::Refresh("the stream changed".into());
        let fresh = (refresher.0)().await.map_err(Error::Refresh)?;
        if !self.info.same_stream(&fresh) {
            return Err(changed());
        }
        let url = parse_url(&fresh.url)?;
        // The new URL is only taken over once its playlist fits the downloaded segments.
        if let Some(hls) = self.hls.get() {
            let playlist = fetch_playlist(&self.http, &url).await?;
            if !hls.playlist.same_parts(&playlist) {
                return Err(changed());
            }
            *lock(&hls.urls) = playlist.urls();
        }
        let mut state = lock(&self.url);
        state.url = url;
        // A fresh URL that already looks expired (a skewed clock) is not trusted to say
        // so: the server's refusal renews it, instead of renewing on every request.
        state.expires_at = fresh
            .expiry()
            .filter(|&t| t > SystemTime::now() + EXPIRY_MARGIN);
        state.generation += 1;
        Ok(())
    }

    // ---- HLS ----

    async fn hls(&self) -> Result<&Hls> {
        self.hls
            .get_or_try_init(|| async {
                let playlist = self
                    .refreshing(|| async { fetch_playlist(&self.http, &self.current_url()).await })
                    .await?;
                self.status
                    .set_duration(Duration::from_secs_f64(playlist.duration()));
                debug!(segments = playlist.segments.len(), "playlist loaded");
                Ok(Hls::new(playlist))
            })
            .await
    }

    async fn part<'a>(&self, hls: &'a Hls, index: usize) -> Result<&'a [u8]> {
        let bytes = hls.parts[index]
            .get_or_try_init(|| {
                self.refreshing(move || async move {
                    let url = lock(&hls.urls)[index].clone();
                    fetch_bytes(&self.http, &url).await
                })
            })
            .await?;
        Ok(bytes)
    }

    /// Downloads the playlist, the init segment and the first `segments` segments into
    /// the cache. Errors only end the prefetch: a run fetches (and reports) what it
    /// needs itself. A progressive stream has to be fetched as a whole, so nothing is
    /// downloaded ahead.
    pub fn prefetch(self: &Arc<Self>, runtime: &Handle, segments: usize) {
        if self.info.protocol != StreamProtocol::Hls {
            return;
        }
        let stream = self.clone();
        let task = runtime.spawn(async move {
            let result: Result<()> = async {
                let hls = stream.hls().await?;
                for index in 0..(hls.init_parts() + segments).min(hls.parts.len()) {
                    stream.part(hls, index).await?;
                }
                Ok(())
            }
            .await;
            if let Err(e) = result {
                debug!(error = %e, "prefetch failed");
            }
        });
        *lock(&self.prefetch) = Some(task);
    }

    /// Feeds the init segment and the segments from the one containing `target` onwards.
    /// Cached segments go in without waiting for the network.
    async fn download_hls(
        &self,
        buffer: &Buffer,
        target: Duration,
        skip: &AtomicU64,
    ) -> Result<()> {
        let hls = self.hls().await?;
        let (segment, start) = hls.playlist.segment_at(target.as_secs_f64());
        let skip_secs = (target.as_secs_f64() - start).max(0.0);
        skip.store((skip_secs * 1e6) as u64, Ordering::Relaxed);
        let init = hls.init_parts();
        for index in (0..init).chain(init + segment..hls.parts.len()) {
            // Whole parts are pushed at once, so a retried one never leaves half-written
            // data in the buffer.
            buffer.push(self.part(hls, index).await?);
        }
        Ok(())
    }

    // ---- Progressive ----

    /// The data from the byte offset of `target` on: from the current download if that
    /// already has the offset, otherwise from a new download that starts there.
    fn start_progressive(self: &Arc<Self>, runtime: &Handle, target: Duration) -> Feed {
        let position = progressive_offset(
            target,
            self.total_bytes.load(Ordering::Relaxed),
            self.known_duration,
            self.bitrate(),
        );
        let mut slot = lock(&self.progressive);
        if let Some((base, download)) = slot.as_ref()
            && !download.buffer.is_failed()
            && let Some(offset) = position.checked_sub(*base)
            && (offset == 0 || offset < download.buffer.len() as u64)
        {
            return Feed {
                buffer: download.buffer.clone(),
                offset: offset as usize,
                download: None,
            };
        }
        // Ends the old download first.
        slot.take();
        let buffer = Buffer::default();
        let stream = self.clone();
        let download =
            self.download(runtime, &buffer, {
                let buffer = buffer.clone();
                async move {
                    retrying(|| stream.refreshing(|| stream.fetch_rest(&buffer, position))).await
                }
            });
        *slot = Some((position, download));
        Feed {
            buffer,
            offset: 0,
            download: None,
        }
    }

    /// Bits per second.
    fn bitrate(&self) -> u64 {
        let kbps = self.info.bitrate.filter(|&b| b > 0);
        u64::from(kbps.unwrap_or(DEFAULT_BITRATE)) * 1000
    }

    /// One request for everything after what the buffer, which starts at byte `base`,
    /// holds. A server that answers a range request with the whole file (200) is an
    /// error: skipping bytes would download the part we are seeking past.
    async fn fetch_rest(&self, buffer: &Buffer, base: u64) -> Result<()> {
        let offset = base + buffer.len() as u64;
        let mut request = self.http.get(self.current_url());
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let mut response = check_status(request.send().await?)?;
        if offset > 0 && response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(Error::NoRange);
        }
        if let Some(length) = response.content_length() {
            let total = offset + length;
            self.total_bytes.store(total, Ordering::Relaxed);
            // The metadata's duration, if there is one, is better than this estimate.
            if self.known_duration.is_none() {
                self.status
                    .set_duration(Duration::from_millis(total * 8 * 1000 / self.bitrate()));
            }
        }
        while let Some(chunk) = response.chunk().await? {
            buffer.push(&chunk);
        }
        Ok(())
    }
}

/// Byte offset of `target` in a progressive file of `total` bytes (0 = unknown): the
/// share of the known duration if both are known, else from the bitrate (bits per
/// second). Keeps [`MIN_TAIL`] when the size is known.
fn progressive_offset(
    target: Duration,
    total: u64,
    duration: Option<Duration>,
    bitrate: u64,
) -> u64 {
    let offset = match duration {
        Some(duration) if total > 0 => {
            let share = (target.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0);
            (total as f64 * share) as u64
        }
        _ => (target.as_secs_f64() * bitrate as f64 / 8.0) as u64,
    };
    if total > 0 {
        offset.min(total.saturating_sub(MIN_TAIL))
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use scdj_soundcloud::StreamCodec;

    use super::*;

    #[test]
    fn progressive_offsets_prefer_the_known_duration() {
        // 1_000_000 bytes over 10 s (800 kbps), while the bitrate guess says 128 kbps.
        let known = Some(Duration::from_secs(10));
        for (seconds, total, duration, expected) in [
            (5, 1_000_000, known, 500_000),
            // Without a duration, or without the size, the bitrate decides.
            (5, 1_000_000, None, 80_000),
            (5, 0, known, 80_000),
            (60, 1_000_000, known, 1_000_000 - MIN_TAIL),
            (60, 100, known, 0),
        ] {
            let target = Duration::from_secs(seconds);
            assert_eq!(
                progressive_offset(target, total, duration, 128_000),
                expected
            );
        }
    }

    fn info(url: &str, protocol: StreamProtocol) -> StreamInfo {
        StreamInfo {
            url: url.into(),
            protocol,
            codec: StreamCodec::Mp3,
            preset: "mp3".into(),
            bitrate: None,
            snipped: false,
            expires_at: None,
        }
    }

    /// Renews a stream once; returns it with the result.
    async fn renewed(old: StreamInfo, fresh: StreamInfo) -> (Stream, Result<()>) {
        let source = StreamSource {
            info: old,
            duration: None,
            refresh: None,
        };
        let stream = Stream::new(reqwest::Client::new(), source, Arc::default()).unwrap();
        if stream.info.protocol == StreamProtocol::Hls {
            stream.hls().await.unwrap();
        }
        let refresher = StreamRefresher::new(move || std::future::ready(Ok(fresh.clone())));
        let result = stream.renew(&refresher, 0).await;
        (stream, result)
    }

    #[tokio::test]
    async fn a_renewal_with_another_stream_is_refused() {
        let old = info("http://example.test/a.mp3", StreamProtocol::Progressive);
        let new = info("http://example.test/b.mp3", StreamProtocol::Progressive);
        let mut protocol = new.clone();
        protocol.protocol = StreamProtocol::Hls;
        let mut codec = new.clone();
        codec.codec = StreamCodec::Aac;
        let mut preset = new.clone();
        preset.preset = "mp3_other".into();
        let mut preview = new;
        preview.snipped = true;
        for other in [protocol, codec, preset, preview] {
            let (stream, result) = renewed(old.clone(), other.clone()).await;
            assert!(matches!(result, Err(Error::Refresh(_))), "{other:?}");
            assert_eq!(stream.current_url().path(), "/a.mp3");
        }
    }

    #[tokio::test]
    async fn a_renewed_url_that_looks_expired_is_not_trusted() {
        let old = info("http://example.test/a.mp3", StreamProtocol::Progressive);
        let mut fresh = info("http://example.test/b.mp3", StreamProtocol::Progressive);
        fresh.expires_at = Some(1);
        let (stream, result) = renewed(old, fresh).await;
        result.unwrap();
        assert_eq!(stream.current_url().path(), "/b.mp3");
        assert!(lock(&stream.url).expires_at.is_none());
    }

    #[tokio::test]
    async fn a_playlist_that_does_not_fit_leaves_the_url_alone() {
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for (name, segments) in [("a", 3), ("b", 2)] {
            let mut text = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:1\n");
            text.push_str(&"#EXTINF:1.0,\ns.mp3\n".repeat(segments));
            text.push_str("#EXT-X-ENDLIST\n");
            Mock::given(path(format!("/{name}.m3u8")))
                .respond_with(ResponseTemplate::new(200).set_body_string(text))
                .mount(&server)
                .await;
        }
        let at = |name| {
            info(
                &format!("{}/{name}.m3u8", server.uri()),
                StreamProtocol::Hls,
            )
        };
        let (stream, result) = renewed(at("a"), at("b")).await;
        assert!(matches!(result, Err(Error::Refresh(_))));
        assert_eq!(stream.current_url().path(), "/a.m3u8");
    }

    #[test]
    fn an_aborted_download_reports_no_error() {
        let status = Status::default();
        let buffer = Buffer::default();
        // A seek or stop cancels the buffer before it clears the error.
        buffer.cancel();
        finish_download(&status, Err(Error::Refresh("late".into())), &buffer);
        assert!(lock(&status.error).is_none());

        finish_download(
            &status,
            Err(Error::Refresh("real".into())),
            &Buffer::default(),
        );
        assert!(lock(&status.error).is_some());
    }
}
