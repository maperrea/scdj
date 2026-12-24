//! Plays a stream: download (async task) → in-memory buffer → decoder thread → audio output.
//! Seeking starts a new run (see [`crate::engine`]) at the target.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;

use crate::decode::{Container, probe};
use crate::engine::{Run, Track};
use crate::error::{Error, Result};
use crate::lock;
use crate::output::OutputFactory;
use crate::stream::StreamSource;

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
    runtime: Handle,
    /// The current run; `None` before the start, once stopped, or if a seek could
    /// not start a new one.
    run: Mutex<Option<Run>>,
    seeks: Mutex<SeekRequests>,
    /// Held while a seek is applied, so seeks never overlap.
    seek_lock: Mutex<()>,
    stopped: AtomicBool,
}

/// Starts playing `source` from the beginning on `output` (see
/// [`device_output`](crate::device_output)). Must be called inside a Tokio runtime (the
/// downloads run as tasks on it).
pub fn play(
    http: reqwest::Client,
    source: StreamSource,
    output: OutputFactory,
) -> Result<Playback> {
    Playback::new(Track::stream(http, source, output)?)?.started()
}

/// Starts playing a local file from the beginning. The file is seekable (the container's
/// index is used). Fails at once with [`Error::Unsupported`] for a format this crate
/// can't decode (anything but AAC in MP4/M4A and MP3), and with another error if the file
/// can't be opened or holds no playable audio, so callers can fall back to streaming.
/// Must be called inside a Tokio runtime.
pub fn play_file(path: &Path, output: OutputFactory) -> Result<Playback> {
    let container = Container::from_path(path).ok_or_else(|| {
        Error::Unsupported(format!(
            "cannot play .{} files",
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("unknown")
        ))
    })?;
    let file = std::fs::File::open(path).map_err(Error::File)?;
    let duration = probe(file, container)?;
    Playback::new(Track::file(path.into(), container, duration, output))?.started()
}

/// How many segments [`prepare`] downloads ahead (SoundCloud's are about 10 s each).
const PRELOAD_SEGMENTS: usize = 2;

/// A track made ready to play instantly: see [`prepare`]. Dropping it cancels the
/// preparation.
pub struct Prepared(Playback);

impl Prepared {
    /// Starts playing from the beginning. What the preparation downloaded is not
    /// downloaded again; a segment still being downloaded by it is waited for, not
    /// fetched twice. If the preparation failed, this plays like [`play`].
    pub fn play(self) -> Result<Playback> {
        self.0.started()
    }
}

/// Like [`play`], but only gets ready in the background: for HLS the playlist, the init
/// segment and the first segments are downloaded, a progressive stream is only kept.
/// Opens no audio output and decodes nothing.
pub fn prepare(
    http: reqwest::Client,
    source: StreamSource,
    output: OutputFactory,
) -> Result<Prepared> {
    let playback = Playback::new(Track::stream(http, source, output)?)?;
    playback.track.prefetch(&playback.runtime, PRELOAD_SEGMENTS);
    Ok(Prepared(playback))
}

impl Playback {
    fn new(track: Track) -> Result<Self> {
        let runtime = Handle::try_current()
            .map_err(|_| Error::Output("playing needs a Tokio runtime".into()))?;
        Ok(Self {
            track: Arc::new(track),
            runtime,
            run: Mutex::default(),
            seeks: Mutex::default(),
            seek_lock: Mutex::default(),
            stopped: AtomicBool::new(false),
        })
    }

    fn started(self) -> Result<Self> {
        let run = self.track.start_run(&self.runtime, Duration::ZERO)?;
        *lock(&self.run) = Some(run);
        Ok(self)
    }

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

    /// Total length: what an HLS playlist or a file says, else the one given in the
    /// source, else an estimate from the size and bitrate (progressive).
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
        if let Some(run) = old {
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
            Ok(run) => {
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
        if let Some(run) = run {
            run.shutdown();
        }
        self.track.shutdown();
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stop();
    }
}
