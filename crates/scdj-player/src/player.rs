//! Plays a stream: download (async task) → in-memory buffer → decoder thread → audio output.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use tracing::debug;
use url::Url;

use crate::buffer::{BufferCancel, stream_buffer};
use crate::decode::{AudioFormat, Container, Sink, decode};
use crate::download::{download_hls, download_progressive, fetch_playlist};
use crate::error::{Error, Result};
use crate::output::Output;

/// How the audio is delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    /// An HLS media playlist (`.m3u8`).
    Hls,
    /// A single file, downloaded progressively.
    Progressive,
}

/// What to play.
#[derive(Debug, Clone)]
pub struct StreamSource {
    pub url: Url,
    pub kind: StreamKind,
    pub container: Container,
}

#[derive(Default)]
struct Status {
    /// Frames played by the device.
    played_frames: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    device_rate: AtomicU32,
    /// Known for HLS (sum of segment durations); 0 = unknown.
    duration_ms: AtomicU64,
    finished: AtomicBool,
    error: Mutex<Option<String>>,
}

impl Status {
    fn set_error(&self, error: &Error) {
        let mut slot = self.error.lock().unwrap_or_else(|p| p.into_inner());
        slot.get_or_insert_with(|| error.to_string());
    }
}

/// A running playback. Dropping it stops playback.
pub struct Playback {
    status: Arc<Status>,
    stop: Arc<AtomicBool>,
    cancel: BufferCancel,
    download: tokio::task::JoinHandle<()>,
    decoder: Option<JoinHandle<()>>,
}

/// Starts playing `source` from the beginning. Must be called inside a Tokio runtime
/// (the download runs as a task on it).
pub fn play(http: reqwest::Client, source: StreamSource) -> Result<Playback> {
    let runtime = tokio::runtime::Handle::try_current()
        .map_err(|_| Error::Output("play() must be called inside a Tokio runtime".into()))?;
    let (writer, reader) = stream_buffer();
    // Unseekable, so decoding starts with the first downloaded data (see `with_seekable`).
    let reader = reader.with_seekable(false);
    let cancel = reader.canceller();
    let status = Arc::new(Status::default());
    let stop = Arc::new(AtomicBool::new(false));

    let download = {
        let status = status.clone();
        let source = source.clone();
        runtime.spawn(async move {
            let result = match source.kind {
                StreamKind::Hls => match fetch_playlist(&http, &source.url).await {
                    Ok(playlist) => {
                        let ms = (playlist.duration() * 1000.0) as u64;
                        status.duration_ms.store(ms, Ordering::Relaxed);
                        debug!(segments = playlist.segments.len(), "playlist loaded");
                        download_hls(&http, &playlist, &writer).await
                    }
                    Err(e) => Err(e),
                },
                StreamKind::Progressive => download_progressive(&http, &source.url, &writer).await,
            };
            match result {
                Ok(()) => writer.finish(),
                Err(Error::Stopped) => {}
                Err(e) => {
                    status.set_error(&e);
                    writer.fail(e.to_string());
                }
            }
        })
    };

    let decoder = {
        let status = status.clone();
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("scdj-decoder".into())
            .spawn(move || {
                let mut sink = OutputSink {
                    output: None,
                    status: status.clone(),
                    stop: stop.clone(),
                };
                match decode(reader, Some(source.container), &mut sink) {
                    Ok(()) => {
                        if let Some(output) = &sink.output {
                            output.drain(&stop);
                        }
                    }
                    Err(Error::Stopped) => {}
                    Err(e) => status.set_error(&e),
                }
                status.finished.store(true, Ordering::Relaxed);
            })
            .map_err(|e| Error::Output(format!("cannot start the decoder thread: {e}")))?
    };

    Ok(Playback {
        status,
        stop,
        cancel,
        download,
        decoder: Some(decoder),
    })
}

impl Playback {
    /// How much has been played so far.
    pub fn position(&self) -> Duration {
        let rate = self.status.device_rate.load(Ordering::Relaxed);
        if rate == 0 {
            return Duration::ZERO;
        }
        let frames = self.status.played_frames.load(Ordering::Relaxed);
        Duration::from_secs_f64(frames as f64 / f64::from(rate))
    }

    /// Total length, when the stream tells (HLS).
    pub fn duration(&self) -> Option<Duration> {
        match self.status.duration_ms.load(Ordering::Relaxed) {
            0 => None,
            ms => Some(Duration::from_millis(ms)),
        }
    }

    /// True when playback ended: played to the end, failed, or stopped.
    pub fn is_finished(&self) -> bool {
        self.status.finished.load(Ordering::Relaxed)
    }

    /// Pauses playback; the download continues in the background.
    pub fn pause(&self) {
        self.status.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.status.paused.store(false, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.status.paused.load(Ordering::Relaxed)
    }

    /// Why playback failed, if it did.
    pub fn error(&self) -> Option<String> {
        self.status
            .error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Stops playback and waits for the decoder to shut down.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.cancel.cancel();
        self.download.abort();
        if let Some(decoder) = self.decoder.take() {
            let _ = decoder.join();
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct OutputSink {
    output: Option<Output>,
    status: Arc<Status>,
    stop: Arc<AtomicBool>,
}

impl Sink for OutputSink {
    fn start(&mut self, format: AudioFormat) -> Result<()> {
        let output = Output::open(
            format,
            self.status.played_frames.clone(),
            self.status.paused.clone(),
        )?;
        self.status
            .device_rate
            .store(output.device.sample_rate, Ordering::Relaxed);
        self.output = Some(output);
        Ok(())
    }

    fn write(&mut self, samples: &[f32]) -> bool {
        match &mut self.output {
            Some(output) => output.write(samples, &self.stop),
            None => false,
        }
    }
}
