//! Plays a stream: download (async task) → in-memory buffer → decoder thread → audio output.
//! Seeking starts a new run (see [`crate::engine`]) at the target.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use url::Url;

use crate::decode::{AudioFormat, Container};
use crate::engine::{Run, Track};
use crate::error::{Error, Result};
use crate::output::{AudioOutput, Output};
use crate::volume::Volume;

/// How the audio is delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    /// An HLS media playlist (`.m3u8`).
    Hls,
    /// A single file, downloaded progressively.
    Progressive,
    /// A local file (see [`play_file`]).
    File,
}

/// What to play.
#[derive(Debug, Clone)]
pub struct StreamSource {
    pub url: Url,
    pub kind: StreamKind,
    pub container: Container,
    /// Bits per second; maps a time to a byte offset in progressive streams
    /// (default 128 kbps).
    pub bitrate: Option<u32>,
    /// The track's length, if known (from its metadata): preferred over the estimate from
    /// the size and bitrate of a progressive stream.
    pub duration: Option<Duration>,
    /// When the URL stops working, if known: it is renewed shortly before.
    pub expires_at: Option<SystemTime>,
    /// Gets a new URL when the CDN refuses the current one as expired.
    pub refresh: Option<StreamRefresher>,
}

impl StreamSource {
    pub fn new(url: Url, kind: StreamKind, container: Container) -> Self {
        Self {
            url,
            kind,
            container,
            bitrate: None,
            duration: None,
            expires_at: None,
            refresh: None,
        }
    }
}

/// A renewed stream URL.
#[derive(Debug, Clone)]
pub struct FreshStream {
    pub url: Url,
    pub expires_at: Option<SystemTime>,
    /// What the new URL serves; a renewal that differs from the original stream (another
    /// protocol or codec) is refused, as the downloaded data can't be mixed with it.
    pub kind: StreamKind,
    pub container: Container,
}

pub type RefreshFuture = Pin<Box<dyn Future<Output = Result<FreshStream, String>> + Send>>;

/// Resolves a new stream URL for the same track (the signed ones expire after about two
/// hours). The error is shown to the user, so it must not contain URLs with tokens.
#[derive(Clone)]
pub struct StreamRefresher(Arc<dyn Fn() -> RefreshFuture + Send + Sync>);

impl StreamRefresher {
    pub fn new<F, Fut>(refresh: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<FreshStream, String>> + Send + 'static,
    {
        Self(Arc::new(move || Box::pin(refresh())))
    }

    pub(crate) fn call(&self) -> RefreshFuture {
        (self.0)()
    }
}

impl std::fmt::Debug for StreamRefresher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StreamRefresher")
    }
}

/// Opens the audio output for a source format; gets the counter of played frames and
/// the pause flag the output has to honour (see [`Output::open`]).
pub type OutputFactory = Arc<
    dyn Fn(AudioFormat, Arc<AtomicU64>, Arc<AtomicBool>) -> Result<Box<dyn AudioOutput>>
        + Send
        + Sync,
>;

/// How a playback is set up.
#[derive(Debug, Clone, Default)]
pub struct PlayOptions {
    /// Shared with the application: changes are heard immediately.
    pub volume: Volume,
}

/// What the seeks asked for. Seeks are applied one at a time, always to the latest target.
#[derive(Default)]
struct SeekRequests {
    /// Number of the latest request, and its target.
    seq: u64,
    target: Duration,
    /// Number of the latest request that was applied (it covers all before it).
    applied: u64,
}

/// A running playback. Dropping it stops playback. Every method takes `&self`, so it can
/// be shared (a seek then doesn't block pausing or reading the position).
pub struct Playback {
    track: Arc<Track>,
    runtime: tokio::runtime::Handle,
    /// The current run; `None` once stopped, or if a seek could not start a new one.
    run: Mutex<Option<Run>>,
    seeks: Mutex<SeekRequests>,
    /// Held while a seek is applied, so seeks never overlap.
    seek_lock: Mutex<()>,
    stopped: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Starts playing `source` from the beginning on the default audio device at full
/// volume. Must be called inside a Tokio runtime (the downloads run as tasks on it).
pub fn play(http: reqwest::Client, source: StreamSource) -> Result<Playback> {
    play_opts(http, source, PlayOptions::default())
}

/// Like [`play`], with a volume.
pub fn play_opts(
    http: reqwest::Client,
    source: StreamSource,
    options: PlayOptions,
) -> Result<Playback> {
    let volume = options.volume;
    play_with(
        http,
        source,
        Arc::new(move |format, played, paused| {
            Ok(
                Box::new(Output::open(format, played, paused, volume.clone())?)
                    as Box<dyn AudioOutput>,
            )
        }),
    )
}

/// Like [`play`], with another way to open the output (for tests without a device).
pub fn play_with(
    http: reqwest::Client,
    source: StreamSource,
    open_output: OutputFactory,
) -> Result<Playback> {
    let runtime = current_runtime("play")?;
    let track = Arc::new(Track::new(http, source, open_output));
    start_playback(track, runtime)
}

/// Starts playing a local file from the beginning on the default audio device (see
/// [`play_opts`]). The file is seekable (the container's index is used). Fails at once
/// with [`Error::Unsupported`] for a format this crate can't decode (anything but AAC in
/// MP4/M4A and MP3), and with another error if the file can't be opened or holds no
/// playable audio, so callers can fall back to streaming. Must be called inside a Tokio
/// runtime.
pub fn play_file(path: &Path, options: PlayOptions) -> Result<Playback> {
    let volume = options.volume;
    play_file_with(
        path,
        Arc::new(move |format, played, paused| {
            Ok(
                Box::new(Output::open(format, played, paused, volume.clone())?)
                    as Box<dyn AudioOutput>,
            )
        }),
    )
}

/// Like [`play_file`], with another way to open the output (for tests without a device).
pub fn play_file_with(path: &Path, open_output: OutputFactory) -> Result<Playback> {
    let runtime = current_runtime("play_file")?;
    let container = Container::from_path(path).ok_or_else(|| {
        Error::Unsupported(format!(
            "cannot play .{} files",
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("unknown")
        ))
    })?;
    let file = std::fs::File::open(path).map_err(Error::File)?;
    let duration = crate::decode::probe(file, Some(container))?;
    let track = Arc::new(Track::new_file(
        path.to_path_buf(),
        container,
        duration,
        open_output,
    ));
    start_playback(track, runtime)
}

/// How many segments [`prepare`] downloads ahead (SoundCloud's are about 10 s each).
const PRELOAD_SEGMENTS: usize = 2;

/// A track made ready to play instantly: see [`prepare`]. Dropping it cancels the
/// preparation.
pub struct Prepared {
    track: Option<Arc<Track>>,
    runtime: tokio::runtime::Handle,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(track) = &self.track {
            track.shutdown_downloads();
        }
    }
}

/// Prepares `source` for [`play_prepared`] in the background: for HLS the playlist, the
/// init segment and the first segments are downloaded into the track's cache; a
/// progressive stream is only kept (nothing is downloaded, as the file has to be
/// fetched as a whole anyway). Opens no audio output and decodes nothing. Must be
/// called inside a Tokio runtime.
pub fn prepare(http: reqwest::Client, source: StreamSource) -> Result<Prepared> {
    let runtime = current_runtime("prepare")?;
    // The output is only needed once playing; see `play_prepared_with`.
    let no_output: OutputFactory =
        Arc::new(|_, _, _| Err(Error::Output("the track is not playing yet".into())));
    let track = Arc::new(Track::new(http, source, no_output));
    track.prefetch(&runtime, PRELOAD_SEGMENTS);
    Ok(Prepared {
        track: Some(track),
        runtime,
    })
}

/// Starts playing a prepared track from the beginning (see [`play_opts`]). What the
/// preparation downloaded is not downloaded again; a segment still being downloaded by
/// it is waited for, not fetched twice. If the preparation failed, this plays like
/// [`play_opts`].
pub fn play_prepared(prepared: Prepared, options: PlayOptions) -> Result<Playback> {
    let volume = options.volume;
    play_prepared_with(
        prepared,
        Arc::new(move |format, played, paused| {
            Ok(
                Box::new(Output::open(format, played, paused, volume.clone())?)
                    as Box<dyn AudioOutput>,
            )
        }),
    )
}

/// Like [`play_prepared`], with another way to open the output (for tests).
pub fn play_prepared_with(mut prepared: Prepared, open_output: OutputFactory) -> Result<Playback> {
    let track = prepared
        .track
        .take()
        .expect("a prepared track is played once");
    track.set_output_factory(open_output);
    start_playback(track, prepared.runtime.clone())
}

fn current_runtime(what: &str) -> Result<tokio::runtime::Handle> {
    tokio::runtime::Handle::try_current()
        .map_err(|_| Error::Output(format!("{what}() must be called inside a Tokio runtime")))
}

fn start_playback(track: Arc<Track>, runtime: tokio::runtime::Handle) -> Result<Playback> {
    let run = track.start_run(&runtime, Duration::ZERO)?;
    Ok(Playback {
        track,
        runtime,
        run: Mutex::new(Some(run)),
        seeks: Mutex::default(),
        seek_lock: Mutex::new(()),
        stopped: AtomicBool::new(false),
    })
}

impl Playback {
    fn status(&self) -> &crate::engine::Status {
        &self.track.status
    }

    /// Where playback is: the last seek target plus what the device played since.
    pub fn position(&self) -> Duration {
        let status = self.status();
        let base = || Duration::from_micros(status.seek_base_us.load(Ordering::Acquire));
        let rate = status.device_rate.load(Ordering::Relaxed);
        if rate == 0 || status.seeking.load(Ordering::Acquire) {
            return base();
        }
        let frames = status.played_frames.load(Ordering::Relaxed);
        let base_now = base();
        // A seek that began while reading: base and frames may not belong together.
        if status.seeking.load(Ordering::Acquire) {
            return base();
        }
        base_now + Duration::from_secs_f64(frames as f64 / f64::from(rate))
    }

    /// Total length: the one given in the source if any, else what the stream tells
    /// (HLS), or an estimate from the size and bitrate (progressive).
    pub fn duration(&self) -> Option<Duration> {
        match self.status().duration_ms.load(Ordering::Relaxed) {
            0 => None,
            ms => Some(Duration::from_millis(ms)),
        }
    }

    /// True when playback ended: played to the end, failed, or stopped.
    pub fn is_finished(&self) -> bool {
        self.status().finished.load(Ordering::Relaxed)
    }

    /// Pauses playback; the download continues in the background.
    pub fn pause(&self) {
        self.status().paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.status().paused.store(false, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.status().paused.load(Ordering::Relaxed)
    }

    /// Why playback failed, if it did.
    pub fn error(&self) -> Option<String> {
        lock(&self.status().error).clone()
    }

    /// Jumps to `target` (clamped to the length when that is known), also after the
    /// end. Stops what is running, empties the output and starts again at the target;
    /// no network I/O happens on the calling thread. Stays paused if paused.
    ///
    /// Concurrent seeks are applied one after the other, and only the latest target
    /// counts: a seek that was overtaken returns without doing anything. A stopped
    /// playback ignores seeks.
    pub fn seek(&self, target: Duration) -> Result<()> {
        let status = self.status();
        let target = match self.duration() {
            Some(duration) => target.min(duration.saturating_sub(Duration::from_millis(1))),
            None => target,
        };
        let seq = {
            let mut seeks = lock(&self.seeks);
            seeks.seq += 1;
            seeks.target = target;
            // `seeking` first: a reader that sees the new base also sees `seeking`.
            status.seeking.store(true, Ordering::Release);
            status
                .seek_base_us
                .store(target.as_micros() as u64, Ordering::Release);
            seeks.seq
        };
        let _serial = lock(&self.seek_lock);
        let (target, seq) = {
            let seeks = lock(&self.seeks);
            if seeks.applied >= seq {
                return Ok(());
            }
            (seeks.target, seeks.seq)
        };
        if self.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        // The old decoder is gone before the flush, so it can't queue stale audio.
        let old = lock(&self.run).take();
        if let Some(mut run) = old {
            run.shutdown();
        }
        self.track.flush_output();
        status.finished.store(false, Ordering::Relaxed);
        lock(&status.error).take();
        let result = self.track.start_run(&self.runtime, target);
        {
            let mut seeks = lock(&self.seeks);
            seeks.applied = seq;
            // Not while a newer request is waiting: its target is the position.
            if seeks.seq == seq {
                status.seeking.store(false, Ordering::Release);
            }
        }
        match result {
            Ok(mut run) => {
                let mut slot = lock(&self.run);
                if self.stopped.load(Ordering::Acquire) {
                    // Stopped while seeking: don't leave a run behind.
                    drop(slot);
                    run.shutdown();
                    self.teardown();
                } else {
                    *slot = Some(run);
                }
                Ok(())
            }
            Err(e) => {
                status.set_error(&e);
                status.finished.store(true, Ordering::Relaxed);
                Err(e)
            }
        }
    }

    /// Stops playback and waits for the decoder to shut down. The playback can't be
    /// used afterwards (seeks do nothing).
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.teardown();
    }

    /// Stops the run and the downloads and closes the audio output, so the device is
    /// released and nothing queued plays over the next track.
    fn teardown(&self) {
        let run = lock(&self.run).take();
        if let Some(mut run) = run {
            run.shutdown();
        }
        self.track.shutdown_downloads();
        self.track.close_output();
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.teardown();
    }
}
