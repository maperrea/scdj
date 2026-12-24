//! The machinery behind [`Playback`](crate::Playback): one [`Track`] per playback, and a
//! *run* (a decoder thread, for HLS with its own download) per start or seek.
//!
//! The track keeps what survives a seek: the audio output and the [`Stream`]'s data.

use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use symphonia::core::io::MediaSource;
use tokio::runtime::Handle;

use crate::buffer::Buffer;
use crate::decode::{AudioFormat, Container, Sink, decode};
use crate::error::{Error, Result};
use crate::lock;
use crate::output::{AudioOutput, OutputFactory};
use crate::stream::{Download, Stream, StreamSource};

#[derive(Default)]
pub(crate) struct Status {
    /// Frames the device played since the last flush.
    pub played_frames: Arc<AtomicU64>,
    pub paused: Arc<AtomicBool>,
    pub device_rate: AtomicU32,
    /// 0 = unknown.
    pub duration_ms: AtomicU64,
    pub finished: AtomicBool,
    pub error: Mutex<Option<String>>,
    /// Where the audio that `played_frames` counts from starts (the last seek target).
    pub seek_base_us: AtomicU64,
    /// A seek is in progress: the position is the seek target.
    pub seeking: AtomicBool,
}

impl Status {
    pub fn set_duration(&self, duration: Duration) {
        self.duration_ms
            .store(duration.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn set_error(&self, error: &Error) {
        self.set_error_unless(error, || false);
    }

    /// Keeps the first error, unless `superseded` (checked under the error lock, so it
    /// can't land after a seek cleared the error).
    pub fn set_error_unless(&self, error: &Error, superseded: impl FnOnce() -> bool) {
        let mut slot = lock(&self.error);
        if !superseded() {
            slot.get_or_insert_with(|| error.to_string());
        }
    }
}

enum Media {
    File(PathBuf),
    Stream(Arc<Stream>),
}

pub(crate) struct Track {
    media: Media,
    container: Container,
    pub status: Arc<Status>,
    output: Mutex<Option<Box<dyn AudioOutput>>>,
    open_output: OutputFactory,
}

/// One start or seek: what has to be stopped when the next one comes.
pub(crate) struct Run {
    stop: Arc<AtomicBool>,
    /// What the decoder may be waiting for; files have none.
    buffer: Option<Buffer>,
    download: Option<Download>,
    decoder: JoinHandle<()>,
}

impl Run {
    /// Stops the run and waits for its decoder thread.
    pub fn shutdown(self) {
        self.stop.store(true, Ordering::Relaxed);
        drop(self.download);
        if let Some(buffer) = &self.buffer {
            buffer.wake();
        }
        let _ = self.decoder.join();
    }
}

impl Track {
    pub fn stream(
        http: reqwest::Client,
        source: StreamSource,
        open_output: OutputFactory,
    ) -> Result<Self> {
        let status = Arc::new(Status::default());
        Ok(Self {
            container: source.info.codec.into(),
            media: Media::Stream(Arc::new(Stream::new(http, source, status.clone())?)),
            status,
            output: Mutex::new(None),
            open_output,
        })
    }

    /// A track that plays a local file; `duration` is what the container says.
    pub fn file(
        path: PathBuf,
        container: Container,
        duration: Option<Duration>,
        open_output: OutputFactory,
    ) -> Self {
        let status = Status::default();
        status.set_duration(duration.unwrap_or_default());
        Self {
            media: Media::File(path),
            container,
            status: Arc::new(status),
            output: Mutex::new(None),
            open_output,
        }
    }

    /// Downloads the first `segments` segments of an HLS stream ahead.
    pub fn prefetch(&self, runtime: &Handle, segments: usize) {
        if let Media::Stream(stream) = &self.media {
            stream.prefetch(runtime, segments);
        }
    }

    /// Ends the downloads and closes the audio output (the device is released, whatever
    /// was queued is dropped).
    pub fn shutdown(&self) {
        if let Media::Stream(stream) = &self.media {
            stream.shutdown();
        }
        *lock(&self.output) = None;
        self.status.finished.store(true, Ordering::Relaxed);
    }

    /// Starts decoding at `target`. Does no network I/O on the calling thread.
    pub fn start_run(self: &Arc<Self>, runtime: &Handle, target: Duration) -> Result<Run> {
        let skip = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        match &self.media {
            Media::File(path) => {
                let file = File::open(path).map_err(Error::File)?;
                Ok(Run {
                    decoder: self.spawn_decoder(file, target, skip, stop.clone())?,
                    stop,
                    buffer: None,
                    download: None,
                })
            }
            Media::Stream(stream) => {
                let feed = stream.start(runtime, target, &skip);
                let reader = feed.buffer.reader(feed.offset, stop.clone());
                Ok(Run {
                    decoder: self.spawn_decoder(reader, Duration::ZERO, skip, stop.clone())?,
                    stop,
                    buffer: Some(feed.buffer),
                    download: feed.download,
                })
            }
        }
    }

    /// Decodes `source` on its own thread, from `start` on (only files start anywhere
    /// but the beginning; streams are positioned by what is downloaded).
    fn spawn_decoder<S: MediaSource + 'static>(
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
                let result = decode(source, track.container, start, &mut sink)
                    .and_then(|()| track.with_output(|output| output.drain(&stop)));
                if stop.load(Ordering::Relaxed) {
                    // Stopped or replaced by a seek: whatever the decoder ran into is moot.
                    return;
                }
                if let Err(e) = result {
                    track.status.set_error(&e);
                }
                track.status.finished.store(true, Ordering::Relaxed);
            })
            .map_err(|e| Error::Output(format!("cannot start the decoder thread: {e}")))
    }

    /// Runs `op` on the open output. A broken output is closed, so that the next run
    /// opens a new one.
    fn with_output(&self, op: impl FnOnce(&mut Box<dyn AudioOutput>) -> Result<()>) -> Result<()> {
        let mut slot = lock(&self.output);
        let result = slot.as_mut().map_or(Ok(()), op);
        if matches!(result, Err(Error::Output(_))) {
            *slot = None;
        }
        result
    }

    /// Empties the audio output (what was queued before a seek must not be heard).
    pub fn flush_output(&self) {
        if let Some(output) = lock(&self.output).as_mut() {
            output.flush();
        }
    }

    /// Opens the output for `format`, or reuses the open one if it matches.
    fn ensure_output(&self, format: AudioFormat) -> Result<()> {
        let mut slot = lock(&self.output);
        if slot
            .as_ref()
            .is_some_and(|output| output.source_format() == format)
        {
            return Ok(());
        }
        // Release the old device first.
        *slot = None;
        let output = (self.open_output)(
            format,
            self.status.played_frames.clone(),
            self.status.paused.clone(),
        )?;
        self.status
            .device_rate
            .store(output.device_rate(), Ordering::Relaxed);
        *slot = Some(output);
        Ok(())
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

    fn write(&mut self, samples: &[f32]) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Error::Stopped);
        }
        let frames = (samples.len() / self.channels) as u64;
        let dropped = frames.min(self.skip_frames);
        self.skip_frames -= dropped;
        let samples = &samples[dropped as usize * self.channels..];
        if samples.is_empty() {
            return Ok(());
        }
        self.track
            .with_output(|output| output.write(samples, &self.stop))
    }
}
