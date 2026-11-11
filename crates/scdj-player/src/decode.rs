//! Decoding with symphonia: AAC in (fragmented) MP4, and MP3.

use std::path::Path;
use std::time::Duration;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, Timestamp};
use tracing::warn;

use crate::error::{Error, Result};

/// Container format, used as a hint for probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// MP4, including fragmented MP4 (HLS with `init.mp4` + `.m4s` segments).
    Mp4,
    Mp3,
}

impl Container {
    /// The container of a local file, from its extension; `None` for formats this crate
    /// can't decode (FLAC, WAV, AIFF, ...).
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "m4a" | "mp4" | "m4b" => Some(Container::Mp4),
            "mp3" => Some(Container::Mp3),
            _ => None,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mp3 => "mp3",
        }
    }
}

/// Format of the decoded audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: usize,
}

/// Receives decoded audio.
pub trait Sink {
    /// Called once, before the first samples.
    fn start(&mut self, format: AudioFormat) -> Result<()>;
    /// Interleaved `f32` samples. Return `false` to stop decoding.
    fn write(&mut self, samples: &[f32]) -> bool;
    /// Called before [`start`](Self::start) when decoding began at a start offset: how
    /// much of the first decoded audio lies before it (a seek lands on a packet boundary).
    fn skip(&mut self, _by: Duration) {}
}

/// An opened source: its reader and the decoder for its audio track.
struct Opened {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<symphonia::core::units::TimeBase>,
    /// The track's length, if the container says.
    duration: Option<Duration>,
}

fn open<S: MediaSource + 'static>(source: S, container: Option<Container>) -> Result<Opened> {
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    if let Some(container) = container {
        hint.with_extension(container.extension());
    }
    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(map_error)?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Error::NoAudioTrack)?;
    let track_id = track.id;
    let time_base = track.time_base;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(Error::NoAudioTrack)?
        .clone();
    let duration = match (
        track.duration,
        time_base,
        track.num_frames,
        params.sample_rate,
    ) {
        (Some(duration), Some(tb), _, _) => tb.calc_duration(duration).map(time_to_duration),
        (_, _, Some(frames), Some(rate)) if rate > 0 => {
            Some(Duration::from_secs_f64(frames as f64 / f64::from(rate)))
        }
        _ => None,
    }
    .filter(|d| !d.is_zero());
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())?;
    Ok(Opened {
        format,
        decoder,
        track_id,
        time_base,
        duration,
    })
}

fn time_to_duration(time: Time) -> Duration {
    Duration::from_secs_f64(time.as_secs_f64().max(0.0))
}

/// Checks that `source` holds audio this crate can decode, without decoding it. Returns
/// its length if the container says.
pub fn probe<S: MediaSource + 'static>(
    source: S,
    container: Option<Container>,
) -> Result<Option<Duration>> {
    Ok(open(source, container)?.duration)
}

/// Decodes `source` to the end, feeding `sink`. Corrupt packets are skipped.
pub fn decode<S: MediaSource + 'static>(
    source: S,
    container: Option<Container>,
    sink: &mut impl Sink,
) -> Result<()> {
    decode_from(source, container, Duration::ZERO, sink)
}

/// Like [`decode`], starting at `start`: a seekable source is seeked with the container's
/// index (the sink is told how much audio before `start` it still gets, see
/// [`Sink::skip`]); a source that can't seek is decoded from the beginning and the sink
/// is told to skip all of `start`.
pub fn decode_from<S: MediaSource + 'static>(
    source: S,
    container: Option<Container>,
    start: Duration,
    sink: &mut impl Sink,
) -> Result<()> {
    let Opened {
        mut format,
        mut decoder,
        track_id,
        time_base,
        ..
    } = open(source, container)?;

    if !start.is_zero() {
        let seeked = time_base.and_then(|tb| {
            let time = Time::try_from_nanos_i128(start.as_nanos() as i128)?;
            let ts: Timestamp = tb.calc_timestamp(time)?;
            let to = format
                .seek(SeekMode::Accurate, SeekTo::Timestamp { ts, track_id })
                .ok()?;
            let required = tb.calc_time_saturating(to.required_ts).as_secs_f64();
            let actual = tb.calc_time_saturating(to.actual_ts).as_secs_f64();
            Some(Duration::from_secs_f64((required - actual).max(0.0)))
        });
        decoder.reset();
        sink.skip(seeked.unwrap_or(start));
    }

    let mut started = false;
    let mut samples: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // Some readers report the end of the stream as an unexpected EOF.
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(e) => return Err(map_error(e)),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buffer) => {
                if !started {
                    let spec = buffer.spec();
                    sink.start(AudioFormat {
                        sample_rate: spec.rate(),
                        channels: spec.channels().count(),
                    })?;
                    started = true;
                }
                buffer.copy_to_vec_interleaved(&mut samples);
                if !sink.write(&samples) {
                    return Err(Error::Stopped);
                }
            }
            Err(SymphoniaError::DecodeError(message)) => {
                warn!(message, "skipping a corrupt packet");
            }
            Err(e) => return Err(map_error(e)),
        }
    }
    if !started {
        return Err(Error::NoAudioTrack);
    }
    Ok(())
}

/// A cancelled buffer shows up as an interrupted read: that's a stop, not a failure.
fn map_error(error: SymphoniaError) -> Error {
    match error {
        SymphoniaError::IoError(e) if e.kind() == std::io::ErrorKind::Interrupted => Error::Stopped,
        other => Error::Decode(other),
    }
}
