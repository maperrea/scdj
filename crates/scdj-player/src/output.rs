//! Audio output through cpal (ALSA → PipeWire on Linux), fed through a lock-free ring buffer.
//!
//! The decoder thread converts samples to the device's channel layout and sample rate and
//! pushes them into the ring buffer; the audio callback only pops and converts the sample
//! format, so it never blocks or allocates.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tracing::{debug, info, warn};

use crate::decode::AudioFormat;
use crate::error::{Error, Result};
use crate::volume::{Volume, apply_gain};

/// Seconds of audio buffered between the decoder and the audio callback.
const BUFFER_SECONDS: f32 = 1.0;

/// How long a flush waits for the audio callback to acknowledge it (a stalled device
/// must not hang a seek).
const FLUSH_TIMEOUT: Duration = Duration::from_millis(500);

/// Where decoded audio goes. [`Output`] is the real device; tests use a recording fake.
pub trait AudioOutput: Send {
    /// The source format the output was opened for.
    fn source_format(&self) -> AudioFormat;
    /// Sample rate of the device (what the played-frames counter counts in).
    fn device_rate(&self) -> u32;
    /// Converts and queues interleaved source samples, waiting while the buffer is full.
    /// Fails with [`Error::Stopped`] if `stop` was set while waiting, and with another
    /// error if the output is broken (it is closed then).
    fn write(&mut self, samples: &[f32], stop: &AtomicBool) -> Result<()>;
    /// Drops everything queued and resets the played-frames counter to zero.
    fn flush(&mut self);
    /// Waits until everything queued has been played; fails like [`write`](Self::write).
    fn drain(&mut self, stop: &AtomicBool) -> Result<()>;
}

/// Opens the audio output for a source format. It gets the counter of played device
/// frames, and the pause flag: while that is set, the output plays silence and consumes
/// nothing.
pub type OutputFactory = Arc<
    dyn Fn(AudioFormat, Arc<AtomicU64>, Arc<AtomicBool>) -> Result<Box<dyn AudioOutput>>
        + Send
        + Sync,
>;

/// Plays on the system's default audio device. `volume` is shared with the application:
/// changes are heard immediately.
pub fn device_output(volume: Volume) -> OutputFactory {
    Arc::new(move |format, played, paused| {
        Ok(Box::new(Output::open(
            format,
            played,
            paused,
            volume.clone(),
        )?))
    })
}

struct Output {
    /// Dropping the sender lets the thread that owns the cpal stream (which is not
    /// `Send`) close it.
    keep: Option<mpsc::Sender<()>>,
    stream_thread: Option<JoinHandle<()>>,
    producer: HeapProd<f32>,
    flush_requested: Arc<AtomicBool>,
    /// The device is gone: the audio callback won't run any more.
    lost: Arc<AtomicBool>,
    played: Arc<AtomicU64>,
    device: AudioFormat,
    source: AudioFormat,
    resampler: Option<LinearResampler>,
    mapped: Vec<f32>,
    resampled: Vec<f32>,
}

impl Output {
    /// Opens the default output device, preferring a configuration that matches the source so no
    /// resampling is needed. `played` counts the device frames played; while `paused` is
    /// set, the device plays silence and nothing is consumed; `volume` scales the audio.
    fn open(
        source: AudioFormat,
        played: Arc<AtomicU64>,
        paused: Arc<AtomicBool>,
        volume: Volume,
    ) -> Result<Self> {
        played.store(0, Ordering::Relaxed);
        let flush_requested = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicBool::new(false));
        let counter = played.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        let stream_thread = {
            let state = CallbackState {
                played,
                paused,
                volume,
                flush: flush_requested.clone(),
                lost: lost.clone(),
            };
            std::thread::Builder::new()
                .name("scdj-output".into())
                .spawn(move || {
                    match open_stream(source, state) {
                        Ok((stream, device, producer)) => {
                            let _ = ready_tx.send(Ok((device, producer)));
                            // Wait for the output to be dropped.
                            let _ = keep_rx.recv();
                            drop(stream);
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                        }
                    }
                })
                .map_err(|e| Error::Output(format!("cannot start the output thread: {e}")))?
        };
        let (device_format, producer) = ready_rx
            .recv()
            .map_err(|_| Error::Output("the output thread stopped unexpectedly".into()))??;

        let resampler = (device_format.sample_rate != source.sample_rate).then(|| {
            info!(
                from = source.sample_rate,
                to = device_format.sample_rate,
                "resampling"
            );
            LinearResampler::new(
                source.sample_rate,
                device_format.sample_rate,
                device_format.channels,
            )
        });
        Ok(Self {
            keep: Some(keep_tx),
            stream_thread: Some(stream_thread),
            producer,
            flush_requested,
            lost,
            played: counter,
            device: device_format,
            source,
            resampler,
            mapped: Vec::new(),
            resampled: Vec::new(),
        })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        drop(self.keep.take());
        if let Some(thread) = self.stream_thread.take() {
            let _ = thread.join();
        }
    }
}

impl AudioOutput for Output {
    fn source_format(&self) -> AudioFormat {
        self.source
    }

    fn device_rate(&self) -> u32 {
        self.device.sample_rate
    }

    fn write(&mut self, samples: &[f32], stop: &AtomicBool) -> Result<()> {
        map_channels(
            samples,
            self.source.channels,
            self.device.channels,
            &mut self.mapped,
        );
        let data = match &mut self.resampler {
            Some(resampler) => {
                self.resampled.clear();
                resampler.process(&self.mapped, &mut self.resampled);
                &self.resampled
            }
            None => &self.mapped,
        };
        let mut rest: &[f32] = data;
        while !rest.is_empty() {
            check(stop, &self.lost)?;
            let pushed = self.producer.push_slice(rest);
            rest = &rest[pushed..];
            if !rest.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }

    fn flush(&mut self) {
        if let Some(resampler) = &mut self.resampler {
            resampler.reset();
        }
        // Only the consumer side can empty the ring, so the callback does it.
        self.flush_requested.store(true, Ordering::Release);
        if !await_flush(&self.flush_requested, &self.played, FLUSH_TIMEOUT) {
            warn!("the audio device did not acknowledge a flush");
        }
    }

    fn drain(&mut self, stop: &AtomicBool) -> Result<()> {
        while self.producer.occupied_len() > 0 {
            check(stop, &self.lost)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        // Let the device play out its own buffer.
        std::thread::sleep(Duration::from_millis(100));
        Ok(())
    }
}

/// Ends the wait for a callback that isn't wanted any more or won't come.
fn check(stop: &AtomicBool, lost: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(Error::Stopped)
    } else if lost.load(Ordering::Relaxed) {
        Err(Error::Output("the audio device was lost".into()))
    } else {
        Ok(())
    }
}

/// Waits until the audio callback has taken the flush request. On a timeout the request
/// is withdrawn (a late callback must not clear audio queued after the seek, or reset the
/// counter under it) and the played-frames counter is reset from here instead; returns
/// false then.
fn await_flush(requested: &AtomicBool, played: &AtomicU64, timeout: Duration) -> bool {
    let started = Instant::now();
    while requested.load(Ordering::Acquire) {
        if started.elapsed() > timeout {
            // Fails if the callback took the request in the meantime.
            if requested
                .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                played.store(0, Ordering::Relaxed);
                return false;
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    true
}

/// Opens the device and starts the stream; runs on the thread that keeps the stream alive.
fn open_stream(
    source: AudioFormat,
    state: CallbackState,
) -> Result<(cpal::Stream, AudioFormat, HeapProd<f32>)> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| Error::Output("no audio output device found".into()))?;
    let config = choose_config(&device, source)?;
    let sample_format = config.sample_format();
    let stream_config: StreamConfig = config.config();
    let device_format = AudioFormat {
        sample_rate: stream_config.sample_rate,
        channels: usize::from(stream_config.channels),
    };
    info!(?source, device = ?device_format, ?sample_format, "opening audio output");

    let capacity =
        (device_format.sample_rate as f32 * BUFFER_SECONDS) as usize * device_format.channels;
    let (producer, consumer) = HeapRb::<f32>::new(capacity.max(4096)).split();

    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(&device, stream_config, consumer, state),
        SampleFormat::I16 => build::<i16>(&device, stream_config, consumer, state),
        SampleFormat::I32 => build::<i32>(&device, stream_config, consumer, state),
        SampleFormat::U16 => build::<u16>(&device, stream_config, consumer, state),
        other => Err(Error::Output(format!("unsupported sample format {other}"))),
    }?;
    stream
        .play()
        .map_err(|e| Error::Output(format!("cannot start playback: {e}")))?;
    Ok((stream, device_format, producer))
}

fn choose_config(
    device: &cpal::Device,
    source: AudioFormat,
) -> Result<cpal::SupportedStreamConfig> {
    let supports = |range: &cpal::SupportedStreamConfigRange| {
        usize::from(range.channels()) == source.channels
            && range.min_sample_rate() <= source.sample_rate
            && source.sample_rate <= range.max_sample_rate()
    };
    match device.supported_output_configs() {
        Ok(ranges) => {
            let mut ranges: Vec<_> = ranges.filter(supports).collect();
            // Prefer f32, then any format.
            ranges.sort_by_key(|r| r.sample_format() != SampleFormat::F32);
            if let Some(range) = ranges.into_iter().next() {
                return Ok(range.with_sample_rate(source.sample_rate));
            }
            debug!("no output configuration matches the source, using the default one");
        }
        Err(e) => warn!(error = %e, "cannot list output configurations"),
    }
    device
        .default_output_config()
        .map_err(|e| Error::Output(format!("no usable output configuration: {e}")))
}

/// What the audio callbacks share with the [`Output`].
struct CallbackState {
    played: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    volume: Volume,
    flush: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut consumer: HeapCons<f32>,
    state: CallbackState,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let CallbackState {
        played,
        paused,
        volume,
        flush,
        lost,
    } = state;
    let channels = usize::from(config.channels);
    // Preallocated so the callback never allocates (cpal buffers are small).
    let mut scratch = vec![0.0f32; 1 << 16];
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                // Checked first, so a seek also flushes while paused.
                if flush.load(Ordering::Acquire) {
                    consumer.clear();
                    played.store(0, Ordering::Relaxed);
                    flush.store(false, Ordering::Release);
                }
                if paused.load(Ordering::Relaxed) {
                    for dst in out.iter_mut() {
                        *dst = T::from_sample(0.0f32);
                    }
                    return;
                }
                if scratch.len() < out.len() {
                    scratch.resize(out.len(), 0.0);
                }
                let got = consumer.pop_slice(&mut scratch[..out.len()]);
                apply_gain(&mut scratch[..got], volume.gain());
                for (dst, src) in out.iter_mut().zip(&scratch[..got]) {
                    *dst = T::from_sample(*src);
                }
                // Underrun: play silence.
                for dst in &mut out[got..] {
                    *dst = T::from_sample(0.0f32);
                }
                played.fetch_add((got / channels) as u64, Ordering::Relaxed);
            },
            move |e| {
                warn!(error = %e, "audio output error");
                if matches!(
                    e.kind(),
                    ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated
                ) {
                    lost.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .map_err(|e| Error::Output(format!("cannot open the audio stream: {e}")))
}

/// Converts interleaved audio between channel counts: mono is duplicated, extra source
/// channels beyond stereo are dropped, and stereo is averaged for a mono device.
pub(crate) fn map_channels(input: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    out.clear();
    if from == to {
        out.extend_from_slice(input);
        return;
    }
    let frames = input.len() / from.max(1);
    out.reserve(frames * to);
    for frame in input.chunks_exact(from) {
        match (from, to) {
            (_, 1) => out.push(frame.iter().take(2).sum::<f32>() / from.min(2) as f32),
            (1, _) => out.extend(std::iter::repeat_n(frame[0], to)),
            _ => {
                out.extend_from_slice(&frame[..2.min(from)]);
                out.extend(std::iter::repeat_n(0.0, to.saturating_sub(2)));
            }
        }
    }
}

/// Streaming linear-interpolation resampler. Good enough for previewing; a
/// higher-quality resampler can replace it later.
pub(crate) struct LinearResampler {
    /// Source frames per output frame.
    step: f64,
    /// Position of the next output frame, in source frames relative to `prev`.
    pos: f64,
    prev: Vec<f32>,
    has_prev: bool,
    channels: usize,
}

impl LinearResampler {
    pub(crate) fn new(from_rate: u32, to_rate: u32, channels: usize) -> Self {
        Self {
            step: f64::from(from_rate) / f64::from(to_rate),
            pos: 0.0,
            prev: vec![0.0; channels],
            has_prev: false,
            channels,
        }
    }

    /// Forgets the previous chunk (after a seek the audio is not continuous).
    pub(crate) fn reset(&mut self) {
        self.pos = 0.0;
        self.has_prev = false;
    }

    pub(crate) fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let ch = self.channels;
        let frames = input.len() / ch;
        if frames == 0 {
            return;
        }
        let offset = usize::from(self.has_prev);
        let total = frames + offset;
        let frame = |i: usize, c: usize| -> f32 {
            if self.has_prev && i == 0 {
                self.prev[c]
            } else {
                input[(i - offset) * ch + c]
            }
        };
        let mut pos = self.pos;
        while pos + 1.0 < total as f64 {
            let i = pos as usize;
            let frac = (pos - i as f64) as f32;
            for c in 0..ch {
                out.push(frame(i, c) * (1.0 - frac) + frame(i + 1, c) * frac);
            }
            pos += self.step;
        }
        self.prev
            .copy_from_slice(&input[(frames - 1) * ch..frames * ch]);
        self.pos = pos - (total - 1) as f64;
        self.has_prev = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_channels() {
        let mut out = Vec::new();
        map_channels(&[0.5, -0.5], 1, 2, &mut out);
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5]);
        map_channels(&[0.2, 0.4, 0.6, 0.8], 2, 1, &mut out);
        assert!((out[0] - 0.3).abs() < 1e-6 && (out[1] - 0.7).abs() < 1e-6);
        map_channels(&[0.1, 0.2], 2, 4, &mut out);
        assert_eq!(out, [0.1, 0.2, 0.0, 0.0]);
    }

    #[test]
    fn a_lost_device_ends_the_wait_and_a_stop_comes_first() {
        let (stop, lost) = (AtomicBool::new(false), AtomicBool::new(false));
        assert!(check(&stop, &lost).is_ok());
        lost.store(true, Ordering::Relaxed);
        assert!(matches!(check(&stop, &lost), Err(Error::Output(_))));
        stop.store(true, Ordering::Relaxed);
        assert!(matches!(check(&stop, &lost), Err(Error::Stopped)));
    }

    #[test]
    fn a_flush_timeout_withdraws_the_request_and_resets_the_counter() {
        let requested = AtomicBool::new(true);
        let played = AtomicU64::new(1234);
        assert!(!await_flush(&requested, &played, Duration::from_millis(20)));
        assert!(!requested.load(Ordering::Relaxed));
        assert_eq!(played.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn an_acknowledged_flush_leaves_the_counter_alone() {
        let requested = Arc::new(AtomicBool::new(true));
        let played = AtomicU64::new(7);
        let callback = {
            let requested = requested.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(10));
                requested.store(false, Ordering::Release);
            })
        };
        assert!(await_flush(&requested, &played, Duration::from_secs(5)));
        assert_eq!(played.load(Ordering::Relaxed), 7);
        callback.join().unwrap();
    }

    #[test]
    fn resampler_keeps_duration_across_chunks() {
        // 1 s at 44.1 kHz in uneven chunks → about 1 s at 48 kHz.
        let mut resampler = LinearResampler::new(44_100, 48_000, 1);
        let input: Vec<f32> = (0..44_100).map(|i| (i as f32 / 100.0).sin()).collect();
        let mut out = Vec::new();
        for chunk in input.chunks(1_000) {
            resampler.process(chunk, &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() <= 2, "{}", out.len());
    }

    #[test]
    fn resampler_interpolates_a_ramp() {
        // A linear ramp stays a linear ramp.
        let mut resampler = LinearResampler::new(1, 2, 1);
        let mut out = Vec::new();
        resampler.process(&[0.0, 1.0], &mut out);
        resampler.process(&[2.0, 3.0], &mut out);
        assert_eq!(out, [0.0, 0.5, 1.0, 1.5, 2.0, 2.5]);
    }
}
