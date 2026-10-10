//! Audio output through cpal (ALSA → PipeWire on Linux), fed through a lock-free ring buffer.
//!
//! The decoder thread converts samples to the device's channel layout and sample rate and
//! pushes them into the ring buffer; the audio callback only pops and converts the sample
//! format, so it never blocks or allocates.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tracing::{debug, info, warn};

use crate::decode::AudioFormat;
use crate::error::{Error, Result};

/// Seconds of audio buffered between the decoder and the audio callback.
const BUFFER_SECONDS: f32 = 1.0;

pub struct Output {
    _stream: cpal::Stream,
    producer: HeapProd<f32>,
    pub device: AudioFormat,
    source: AudioFormat,
    resampler: Option<LinearResampler>,
    mapped: Vec<f32>,
    resampled: Vec<f32>,
}

impl Output {
    /// Opens the default output device, preferring a configuration that matches the
    /// source so no resampling is needed. `played` counts the device frames played;
    /// while `paused` is set, the device plays silence and nothing is consumed.
    pub fn open(
        source: AudioFormat,
        played: Arc<AtomicU64>,
        paused: Arc<AtomicBool>,
    ) -> Result<Self> {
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
            SampleFormat::F32 => build::<f32>(&device, stream_config, consumer, played, paused),
            SampleFormat::I16 => build::<i16>(&device, stream_config, consumer, played, paused),
            SampleFormat::I32 => build::<i32>(&device, stream_config, consumer, played, paused),
            SampleFormat::U16 => build::<u16>(&device, stream_config, consumer, played, paused),
            other => Err(Error::Output(format!("unsupported sample format {other}"))),
        }?;
        stream
            .play()
            .map_err(|e| Error::Output(format!("cannot start playback: {e}")))?;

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
            _stream: stream,
            producer,
            device: device_format,
            source,
            resampler,
            mapped: Vec::new(),
            resampled: Vec::new(),
        })
    }

    /// Converts and queues interleaved source samples, waiting while the buffer is full.
    /// Returns `false` if `stop` was set while waiting.
    pub fn write(&mut self, samples: &[f32], stop: &AtomicBool) -> bool {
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
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            let pushed = self.producer.push_slice(rest);
            rest = &rest[pushed..];
            if !rest.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        true
    }

    /// Waits until everything queued has been played (or `stop` is set).
    pub fn drain(&self, stop: &AtomicBool) {
        while self.producer.occupied_len() > 0 && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Let the device play out its own buffer.
        std::thread::sleep(Duration::from_millis(100));
    }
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

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut consumer: HeapCons<f32>,
    played: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    // Preallocated so the callback never allocates (cpal buffers are small).
    let mut scratch = vec![0.0f32; 1 << 16];
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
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
                for (dst, src) in out.iter_mut().zip(&scratch[..got]) {
                    *dst = T::from_sample(*src);
                }
                // Underrun: play silence.
                for dst in &mut out[got..] {
                    *dst = T::from_sample(0.0f32);
                }
                played.fetch_add((got / channels) as u64, Ordering::Relaxed);
            },
            |e| warn!(error = %e, "audio output error"),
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
        map_channels(&[0.1, 0.2], 2, 2, &mut out);
        assert_eq!(out, [0.1, 0.2]);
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
