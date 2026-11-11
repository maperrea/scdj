//! The machinery behind [`Playback`](crate::Playback): one [`Track`] per played stream,
//! and a *run* (buffer + download task + decoder thread) per start or seek.
//!
//! The track keeps what survives a seek: the audio output, the downloaded HLS segments,
//! the progressive download, and the stream URL (with its renewal).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use tokio::sync::OnceCell;
use tracing::{debug, warn};
use url::Url;

use crate::buffer::{BufferCancel, BufferReader, BufferWriter, stream_buffer};
use crate::decode::{AudioFormat, Container, Sink, decode_from};
use crate::download::{
    MAX_ATTEMPTS, backoff, fetch_bytes, fetch_playlist, is_expired, is_retryable,
};
use crate::error::{Error, Result};
use crate::hls::MediaPlaylist;
use crate::output::AudioOutput;
use crate::player::{OutputFactory, StreamKind, StreamRefresher, StreamSource};

/// A signed URL this close to its expiry is renewed before it is used.
const EXPIRY_MARGIN: Duration = Duration::from_secs(10);
/// Bits per second assumed for progressive streams that don't say.
const DEFAULT_BITRATE: u32 = 128_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Default)]
pub(crate) struct Status {
    /// Frames the device played since the last flush.
    pub played_frames: Arc<AtomicU64>,
    pub paused: Arc<AtomicBool>,
    pub device_rate: AtomicU32,
    /// Known for HLS (sum of segment durations) and for sources that give it; otherwise
    /// estimated for progressive streams (size / bitrate); 0 = unknown.
    pub duration_ms: AtomicU64,
    pub finished: AtomicBool,
    pub error: Mutex<Option<String>>,
    /// Where the audio that `played_frames` counts from starts (the last seek target).
    pub seek_base_us: AtomicU64,
    /// A seek is in progress: the position is the seek target.
    pub seeking: AtomicBool,
}

impl Status {
    pub fn set_error(&self, error: &Error) {
        lock(&self.error).get_or_insert_with(|| error.to_string());
    }

    /// Like [`set_error`](Self::set_error), unless `superseded` (checked under the error
    /// lock, so it can't land after a seek cleared the error).
    fn set_error_unless(&self, error: &Error, superseded: impl FnOnce() -> bool) {
        let mut slot = lock(&self.error);
        if !superseded() {
            slot.get_or_insert_with(|| error.to_string());
        }
    }
}

/// Ends a download: completes or fails its buffer. Its error is only reported while the
/// download is still wanted (a seek or stop cancels the buffer; the error of an aborted
/// download must not show up in the run that replaced it).
fn finish_download(status: &Status, result: Result<()>, writer: &BufferWriter) {
    match result {
        Ok(()) => writer.finish(),
        Err(Error::Stopped) => {}
        Err(e) => {
            status.set_error_unless(&e, || writer.is_cancelled());
            writer.fail(e.to_string());
        }
    }
}

struct UrlState {
    url: Url,
    expires_at: Option<SystemTime>,
    /// Incremented by every renewal, so concurrent requests renew only once.
    generation: u64,
}

struct HlsState {
    playlist: MediaPlaylist,
    /// Filled once; concurrent callers wait for the one fetching, and one whose fetch is
    /// cancelled lets another take over.
    init: Arc<OnceCell<Arc<Vec<u8>>>>,
    /// Downloaded segments, kept for the whole track so seeking back needs no download.
    segments: Vec<Arc<OnceCell<Arc<Vec<u8>>>>>,
}

/// The track-level progressive download: bytes from `base` onwards.
struct ProgressiveBuffer {
    /// Never read from; the runs read through forks of it.
    reader: BufferReader,
    writer: BufferWriter,
    base: u64,
    task: tokio::task::JoinHandle<()>,
}

pub(crate) struct Track {
    http: reqwest::Client,
    kind: StreamKind,
    container: Container,
    /// Bits per second.
    bitrate: u32,
    refresher: Option<StreamRefresher>,
    /// The file of a [`StreamKind::File`] track.
    file: Option<PathBuf>,
    url: Mutex<UrlState>,
    renew_lock: tokio::sync::Mutex<()>,
    hls: Mutex<Option<HlsState>>,
    load_lock: tokio::sync::Mutex<()>,
    /// The prefetch of a prepared track, stopped with the downloads.
    prefetch: Mutex<Option<tokio::task::JoinHandle<()>>>,
    progressive: Mutex<Option<ProgressiveBuffer>>,
    /// The track's length from its metadata, if known.
    known_duration: Option<Duration>,
    /// Size of the progressive file; 0 = unknown.
    total_bytes: AtomicU64,
    pub status: Arc<Status>,
    pub output: Mutex<Option<Box<dyn AudioOutput>>>,
    open_output: Mutex<OutputFactory>,
}

/// One start or seek: what has to be stopped when the next one comes.
pub(crate) struct Run {
    stop: Arc<AtomicBool>,
    /// Wakes up the decoder blocked on a stream's buffer; files have none.
    cancel: Option<BufferCancel>,
    download: Option<tokio::task::JoinHandle<()>>,
    decoder: Option<JoinHandle<()>>,
}

impl Run {
    /// Stops the run and waits for its decoder thread.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if let Some(download) = self.download.take() {
            download.abort();
        }
        if let Some(decoder) = self.decoder.take() {
            let _ = decoder.join();
        }
    }
}

impl Track {
    pub fn new(http: reqwest::Client, source: StreamSource, open_output: OutputFactory) -> Self {
        let known_duration = source.duration.filter(|d| !d.is_zero());
        let status = Status::default();
        if let Some(duration) = known_duration {
            status
                .duration_ms
                .store(duration.as_millis() as u64, Ordering::Relaxed);
        }
        Self {
            http,
            kind: source.kind,
            container: source.container,
            bitrate: source.bitrate.filter(|&b| b > 0).unwrap_or(DEFAULT_BITRATE),
            refresher: source.refresh,
            file: None,
            url: Mutex::new(UrlState {
                url: source.url,
                expires_at: source.expires_at,
                generation: 0,
            }),
            renew_lock: tokio::sync::Mutex::new(()),
            hls: Mutex::new(None),
            load_lock: tokio::sync::Mutex::new(()),
            prefetch: Mutex::new(None),
            progressive: Mutex::new(None),
            known_duration,
            total_bytes: AtomicU64::new(0),
            status: Arc::new(status),
            output: Mutex::new(None),
            open_output: Mutex::new(open_output),
        }
    }

    /// A track that plays a local file; `duration` is what the container says.
    pub fn new_file(
        path: PathBuf,
        container: Container,
        duration: Option<Duration>,
        open_output: OutputFactory,
    ) -> Self {
        // The URL is never used for files.
        let url = Url::parse("file:///").expect("a valid URL");
        let source = StreamSource {
            duration,
            ..StreamSource::new(url, StreamKind::File, container)
        };
        Self {
            file: Some(path),
            ..Self::new(reqwest::Client::new(), source, open_output)
        }
    }

    pub fn set_output_factory(&self, open_output: OutputFactory) {
        *lock(&self.open_output) = open_output;
    }

    /// Stops the track-level progressive download.
    pub fn shutdown_downloads(&self) {
        if let Some(task) = lock(&self.prefetch).take() {
            task.abort();
        }
        if let Some(buffer) = lock(&self.progressive).take() {
            buffer.task.abort();
            buffer.reader.canceller().cancel();
        }
    }

    /// Starts decoding at `target`. Does no network I/O on the calling thread.
    pub fn start_run(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        target: Duration,
    ) -> Result<Run> {
        // A seek goes elsewhere: the prefetch of the start would only compete for the
        // network (what it cached stays).
        if !target.is_zero()
            && let Some(task) = lock(&self.prefetch).take()
        {
            task.abort();
        }
        let skip = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        if self.kind == StreamKind::File {
            let path = self.file.as_ref().expect("a file track has a path");
            let file = std::fs::File::open(path).map_err(Error::File)?;
            let decoder = self.spawn_decoder(file, target, skip, stop.clone())?;
            return Ok(Run {
                stop,
                cancel: None,
                download: None,
                decoder: Some(decoder),
            });
        }
        let (writer, reader) = match self.kind {
            StreamKind::Hls => {
                let (writer, reader) = stream_buffer();
                // Unseekable, so decoding starts with the first downloaded data (see
                // `BufferReader::with_seekable`).
                (Some(writer), reader.with_seekable(false))
            }
            StreamKind::Progressive => (None, self.progressive_reader(runtime, target)),
            StreamKind::File => unreachable!("handled above"),
        };
        let cancel = Some(reader.canceller());
        let decoder = self.spawn_decoder(reader, Duration::ZERO, skip.clone(), stop.clone())?;
        let download = writer.map(|writer| {
            let track = self.clone();
            runtime.spawn(async move {
                let result = track.download_hls(&writer, target, &skip).await;
                finish_download(&track.status, result, &writer);
            })
        });
        Ok(Run {
            stop,
            cancel,
            download,
            decoder: Some(decoder),
        })
    }

    /// Decodes `source` on its own thread, from `start` on (only files start anywhere
    /// but the beginning; streams are positioned by what is downloaded).
    fn spawn_decoder<S: symphonia::core::io::MediaSource + 'static>(
        self: &Arc<Self>,
        source: S,
        start: Duration,
        skip: Arc<AtomicU64>,
        stop: Arc<AtomicBool>,
    ) -> Result<JoinHandle<()>> {
        let track = self.clone();
        std::thread::Builder::new()
            .name("scdj-decoder".into())
            .spawn(move || {
                let mut sink = RunSink {
                    track: track.clone(),
                    skip_micros: skip,
                    skip_frames: 0,
                    channels: 1,
                    stop: stop.clone(),
                };
                let result = decode_from(source, Some(track.container), start, &mut sink);
                if stop.load(Ordering::Relaxed) {
                    // Stopped or replaced by a seek: whatever the decoder ran into is moot.
                    return;
                }
                match result {
                    Ok(()) => {
                        if let Some(output) = lock(&track.output).as_mut() {
                            output.drain(&stop);
                        }
                    }
                    Err(Error::Stopped) => {}
                    Err(e) => track.status.set_error(&e),
                }
                track.status.finished.store(true, Ordering::Relaxed);
            })
            .map_err(|e| Error::Output(format!("cannot start the decoder thread: {e}")))
    }

    // ---- Stream URL ----

    fn generation(&self) -> u64 {
        lock(&self.url).generation
    }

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
        if self.refresher.is_some() {
            let (expired, generation) = {
                let state = lock(&self.url);
                let expired = state
                    .expires_at
                    .is_some_and(|t| t <= SystemTime::now() + EXPIRY_MARGIN);
                (expired, state.generation)
            };
            if expired {
                self.renew(generation).await?;
            }
        }
        // The generation is read before the URL, so a renewal in between is noticed.
        let generation = self.generation();
        match op().await {
            Err(e) if is_expired(&e) && self.refresher.is_some() => {
                warn!(error = %e, "the stream URL expired, renewing it");
                self.renew(generation).await?;
                op().await
            }
            other => other,
        }
    }

    /// Asks for a new URL, unless somebody renewed it since `seen` (only one renewal is
    /// in flight per track). For HLS the new playlist replaces the segment URLs.
    async fn renew(&self, seen: u64) -> Result<()> {
        let Some(refresher) = &self.refresher else {
            return Ok(());
        };
        let _guard = self.renew_lock.lock().await;
        if self.generation() != seen {
            return Ok(());
        }
        let fresh = refresher.call().await.map_err(Error::Refresh)?;
        if fresh.kind != self.kind || fresh.container != self.container {
            return Err(Error::Refresh(
                "the renewed stream is a different kind of stream".into(),
            ));
        }
        // The new URL is only taken over once its playlist fits the downloaded segments.
        if self.kind == StreamKind::Hls && lock(&self.hls).is_some() {
            let playlist = fetch_playlist(&self.http, &fresh.url).await?;
            self.replace_playlist(playlist)?;
        }
        let mut state = lock(&self.url);
        state.url = fresh.url;
        // A fresh URL that already looks expired (a skewed clock) is not trusted to say
        // so: the server's refusal renews it, instead of renewing on every request.
        state.expires_at = fresh
            .expires_at
            .filter(|&t| t > SystemTime::now() + EXPIRY_MARGIN);
        state.generation += 1;
        Ok(())
    }

    /// Takes over the URLs of a renewed playlist. The downloaded segments stay valid only
    /// if it describes the same segments.
    fn replace_playlist(&self, new: MediaPlaylist) -> Result<()> {
        let mut hls = lock(&self.hls);
        let Some(state) = hls.as_mut() else {
            return Ok(());
        };
        let old = &state.playlist;
        let same = new.init.is_some() == old.init.is_some()
            && new.segments.len() == old.segments.len()
            && new
                .segments
                .iter()
                .zip(&old.segments)
                .all(|(a, b)| (a.duration - b.duration).abs() < 0.01);
        if !same {
            return Err(Error::Playlist(
                "the stream changed when its URL was renewed".into(),
            ));
        }
        state.playlist = new;
        Ok(())
    }

    // ---- HLS ----

    async fn load_playlist(&self) -> Result<()> {
        let _guard = self.load_lock.lock().await;
        if lock(&self.hls).is_some() {
            return Ok(());
        }
        let playlist = self
            .refreshing(|| async { fetch_playlist(&self.http, &self.current_url()).await })
            .await?;
        let ms = (playlist.duration() * 1000.0) as u64;
        self.status.duration_ms.store(ms, Ordering::Relaxed);
        debug!(segments = playlist.segments.len(), "playlist loaded");
        *lock(&self.hls) = Some(HlsState {
            segments: (0..playlist.segments.len())
                .map(|_| Arc::default())
                .collect(),
            init: Arc::default(),
            playlist,
        });
        Ok(())
    }

    async fn init_segment(&self) -> Result<Option<Arc<Vec<u8>>>> {
        let cell = {
            let hls = lock(&self.hls);
            let state = hls.as_ref().expect("the playlist is loaded");
            if state.playlist.init.is_none() {
                return Ok(None);
            }
            state.init.clone()
        };
        let bytes = cell
            .get_or_try_init(|| async {
                let bytes = self
                    .refreshing(|| async {
                        let url = lock(&self.hls)
                            .as_ref()
                            .and_then(|s| s.playlist.init.clone())
                            .expect("the playlist has an init segment");
                        fetch_bytes(&self.http, &url, "the init segment").await
                    })
                    .await?;
                Ok::<_, Error>(Arc::new(bytes))
            })
            .await?;
        Ok(Some(bytes.clone()))
    }

    async fn segment(&self, index: usize) -> Result<Arc<Vec<u8>>> {
        let cell = lock(&self.hls)
            .as_ref()
            .expect("the playlist is loaded")
            .segments[index]
            .clone();
        let bytes = cell
            .get_or_try_init(|| async {
                let bytes = self
                    .refreshing(|| async {
                        let url = lock(&self.hls)
                            .as_ref()
                            .map(|s| s.playlist.segments[index].url.clone())
                            .expect("the playlist is loaded");
                        fetch_bytes(&self.http, &url, "a segment").await
                    })
                    .await?;
                debug!(segment = index, bytes = bytes.len(), "segment downloaded");
                Ok::<_, Error>(Arc::new(bytes))
            })
            .await?;
        Ok(bytes.clone())
    }

    /// Downloads the playlist, the init segment and the first `segments` segments into
    /// the cache, without decoding or opening the output. Errors only end the prefetch:
    /// a run fetches (and reports) what it needs itself.
    pub fn prefetch(self: &Arc<Self>, runtime: &tokio::runtime::Handle, segments: usize) {
        if self.kind != StreamKind::Hls {
            return;
        }
        let track = self.clone();
        let task = runtime.spawn(async move {
            let result: Result<()> = async {
                track.load_playlist().await?;
                track.init_segment().await?;
                let count = lock(&track.hls)
                    .as_ref()
                    .map_or(0, |s| s.playlist.segments.len());
                for index in 0..segments.min(count) {
                    track.segment(index).await?;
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
        writer: &BufferWriter,
        target: Duration,
        skip: &AtomicU64,
    ) -> Result<()> {
        self.load_playlist().await?;
        let (first, start, count) = {
            let hls = lock(&self.hls);
            let state = hls.as_ref().expect("the playlist is loaded");
            let target = target.as_secs_f64();
            let (first, start) = state.playlist.segment_at(target);
            (first, start, state.playlist.segments.len())
        };
        // Before the first push, so the decoder sees it when it starts.
        let skip_secs = (target.as_secs_f64() - start).max(0.0);
        skip.store((skip_secs * 1e6) as u64, Ordering::Relaxed);
        if let Some(init) = self.init_segment().await? {
            writer.push(&init);
        }
        for index in first..count {
            if writer.is_cancelled() {
                return Err(Error::Stopped);
            }
            // Whole segments are pushed at once, so a retried segment never leaves
            // half-written data in the buffer.
            writer.push(&self.segment(index).await?);
        }
        Ok(())
    }

    // ---- Progressive ----

    /// A reader that starts at the byte offset of `target`: over the track-level download
    /// if that already has the offset, otherwise over a new download from there.
    fn progressive_reader(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        target: Duration,
    ) -> BufferReader {
        let total = self.total_bytes.load(Ordering::Relaxed);
        let offset = progressive_offset(target, total, self.known_duration, self.bitrate);
        let mut slot = lock(&self.progressive);
        if let Some(buffer) = slot.as_ref()
            && !buffer.writer.is_failed()
            && offset >= buffer.base
            && (offset == buffer.base || offset - buffer.base < buffer.writer.len() as u64)
        {
            return buffer.reader.fork_at(offset - buffer.base);
        }
        if let Some(old) = slot.take() {
            old.task.abort();
            old.reader.canceller().cancel();
        }
        let (writer, reader) = stream_buffer();
        let reader = reader.with_seekable(false);
        let fork = reader.fork_at(0);
        let task = {
            let track = self.clone();
            let writer = writer.clone();
            runtime.spawn(async move {
                let result = track.download_progressive(&writer, offset).await;
                finish_download(&track.status, result, &writer);
            })
        };
        *slot = Some(ProgressiveBuffer {
            reader,
            writer,
            base: offset,
            task,
        });
        fork
    }

    /// Streams the file from byte `base` into the buffer; resumes with a range request
    /// after errors.
    async fn download_progressive(&self, writer: &BufferWriter, base: u64) -> Result<()> {
        let mut attempt = 0;
        loop {
            let result = self.refreshing(|| self.stream_range(writer, base)).await;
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

    /// One request for everything after what the buffer holds. A server that answers a
    /// range request with the whole file (200) is an error: skipping bytes would
    /// download the part we are seeking past.
    async fn stream_range(&self, writer: &BufferWriter, base: u64) -> Result<()> {
        let offset = base + writer.len() as u64;
        let mut request = self.http.get(self.current_url());
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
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
        if let Some(length) = response.content_length() {
            let total = offset + length;
            self.total_bytes.store(total, Ordering::Relaxed);
            // The metadata's duration, if there is one, is better than this estimate.
            if self.known_duration.is_none() {
                let ms = total * 8 * 1000 / u64::from(self.bitrate);
                self.status.duration_ms.store(ms, Ordering::Relaxed);
            }
        }
        while let Some(chunk) = response.chunk().await? {
            if writer.is_cancelled() {
                return Err(Error::Stopped);
            }
            writer.push(&chunk);
        }
        Ok(())
    }

    // ---- Seeking ----

    /// Empties the audio output (what was queued before a seek must not be heard).
    pub fn flush_output(&self) {
        if let Some(output) = lock(&self.output).as_mut() {
            output.flush();
        }
    }

    /// Closes the audio output (the device is released, whatever was queued is dropped).
    pub fn close_output(&self) {
        *lock(&self.output) = None;
    }

    /// Opens the output for `format`, or reuses the open one if it matches.
    fn ensure_output(&self, format: AudioFormat) -> Result<u32> {
        let mut slot = lock(&self.output);
        if !slot
            .as_ref()
            .is_some_and(|output| output.source_format() == format)
        {
            // Release the old device first.
            *slot = None;
            let open = lock(&self.open_output).clone();
            *slot = Some(open(
                format,
                self.status.played_frames.clone(),
                self.status.paused.clone(),
            )?);
        }
        let rate = slot.as_ref().map_or(0, |output| output.device_rate());
        self.status.device_rate.store(rate, Ordering::Relaxed);
        Ok(rate)
    }
}

/// Byte offset of `target` in a progressive file of `total` bytes (0 = unknown): the
/// share of the known duration if both are known, else from the bitrate. Never past the
/// last byte when the size is known.
fn progressive_offset(
    target: Duration,
    total: u64,
    duration: Option<Duration>,
    bitrate: u32,
) -> u64 {
    let offset = match duration {
        Some(duration) if total > 0 => {
            let share = (target.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0);
            (total as f64 * share) as u64
        }
        _ => (target.as_secs_f64() * f64::from(bitrate) / 8.0) as u64,
    };
    if total > 0 {
        offset.min(total - 1)
    } else {
        offset
    }
}

/// Plays one run's decoded audio on the track's output, dropping the part before the
/// seek target.
struct RunSink {
    track: Arc<Track>,
    /// How much of the decoded audio to drop, set by the download before it pushes data.
    skip_micros: Arc<AtomicU64>,
    skip_frames: u64,
    channels: usize,
    stop: Arc<AtomicBool>,
}

impl Sink for RunSink {
    fn skip(&mut self, by: Duration) {
        self.skip_micros
            .store(by.as_micros() as u64, Ordering::Relaxed);
    }

    fn start(&mut self, format: AudioFormat) -> Result<()> {
        self.track.ensure_output(format)?;
        self.channels = format.channels.max(1);
        let micros = self.skip_micros.load(Ordering::Relaxed);
        self.skip_frames = micros * u64::from(format.sample_rate) / 1_000_000;
        Ok(())
    }

    fn write(&mut self, mut samples: &[f32]) -> bool {
        if self.skip_frames > 0 {
            let frames = (samples.len() / self.channels) as u64;
            let dropped = frames.min(self.skip_frames);
            self.skip_frames -= dropped;
            samples = &samples[dropped as usize * self.channels..];
            if samples.is_empty() {
                return !self.stop.load(Ordering::Relaxed);
            }
        }
        match lock(&self.track.output).as_mut() {
            Some(output) => output.write(samples, &self.stop),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn progressive_offsets_prefer_the_known_duration() {
        // 1_000_000 bytes over 10 s (800 kbps), while the bitrate guess says 128 kbps.
        let known = Some(ms(10_000));
        assert_eq!(
            progressive_offset(ms(5_000), 1_000_000, known, 128_000),
            500_000
        );
        // Without a duration, or without the size, the bitrate decides.
        assert_eq!(
            progressive_offset(ms(5_000), 1_000_000, None, 128_000),
            80_000
        );
        assert_eq!(progressive_offset(ms(5_000), 0, known, 128_000), 80_000);
        // Past the end: the last byte.
        assert_eq!(
            progressive_offset(ms(60_000), 1_000_000, known, 128_000),
            999_999
        );
    }

    fn source(url: &str, kind: StreamKind, refresher: Option<StreamRefresher>) -> StreamSource {
        let mut source = StreamSource::new(Url::parse(url).unwrap(), kind, Container::Mp4);
        source.refresh = refresher;
        source
    }

    fn track(source: StreamSource) -> Track {
        let open: OutputFactory = Arc::new(|_, _, _| Err(Error::Output("no device".into())));
        Track::new(reqwest::Client::new(), source, open)
    }

    fn fresh(url: &str, kind: StreamKind, expires_at: Option<SystemTime>) -> StreamRefresher {
        let url = Url::parse(url).unwrap();
        StreamRefresher::new(move || {
            let url = url.clone();
            async move {
                Ok(crate::player::FreshStream {
                    url,
                    expires_at,
                    kind,
                    container: Container::Mp4,
                })
            }
        })
    }

    #[tokio::test]
    async fn a_renewal_of_another_kind_is_refused() {
        let refresher = fresh("http://example.test/b.mp3", StreamKind::Progressive, None);
        let track = track(source(
            "http://example.test/a.m3u8",
            StreamKind::Hls,
            Some(refresher),
        ));
        let error = track.renew(0).await.unwrap_err();
        assert!(matches!(error, Error::Refresh(_)), "{error}");
        assert_eq!(track.generation(), 0);
        assert_eq!(track.current_url().path(), "/a.m3u8");
    }

    #[tokio::test]
    async fn a_renewed_url_that_looks_expired_is_not_trusted() {
        let past = SystemTime::now() - Duration::from_secs(60);
        let refresher = fresh(
            "http://example.test/b.mp3",
            StreamKind::Progressive,
            Some(past),
        );
        let mut src = source(
            "http://example.test/a.mp3",
            StreamKind::Progressive,
            Some(refresher),
        );
        src.expires_at = Some(past);
        let track = track(src);
        track.renew(0).await.unwrap();
        assert_eq!(track.generation(), 1);
        assert_eq!(track.current_url().path(), "/b.mp3");
        assert!(lock(&track.url).expires_at.is_none());
    }

    #[tokio::test]
    async fn a_playlist_that_does_not_fit_leaves_the_url_alone() {
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let playlist = |segments: usize| {
            let mut text = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:1\n");
            for i in 0..segments {
                text.push_str(&format!("#EXTINF:1.0,\ns{i}.mp3\n"));
            }
            text.push_str("#EXT-X-ENDLIST\n");
            text
        };
        for (name, segments) in [("a", 3), ("b", 2)] {
            Mock::given(path(format!("/{name}.m3u8")))
                .respond_with(ResponseTemplate::new(200).set_body_string(playlist(segments)))
                .mount(&server)
                .await;
        }
        let refresher = fresh(&format!("{}/b.m3u8", server.uri()), StreamKind::Hls, None);
        let track = track(source(
            &format!("{}/a.m3u8", server.uri()),
            StreamKind::Hls,
            Some(refresher),
        ));
        track.load_playlist().await.unwrap();
        let error = track.renew(0).await.unwrap_err();
        assert!(matches!(error, Error::Playlist(_)), "{error}");
        assert_eq!(track.generation(), 0);
        assert_eq!(track.current_url().path(), "/a.m3u8");
    }

    #[test]
    fn an_aborted_download_reports_no_error() {
        let status = Status::default();
        let (writer, reader) = stream_buffer();
        // A seek or stop cancels the buffer before it clears the error.
        reader.canceller().cancel();
        finish_download(&status, Err(Error::Refresh("late".into())), &writer);
        assert!(lock(&status.error).is_none());
        assert!(writer.is_failed());

        let (writer, _reader) = stream_buffer();
        finish_download(&status, Err(Error::Refresh("real".into())), &writer);
        assert!(lock(&status.error).is_some());
    }
}
